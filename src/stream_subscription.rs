//! Subscriptions to a named stream or materialized view.
//!
//! The core delivers data batches and checkpoint barriers. The frame methods return both; the batch
//! methods and iteration skip barriers.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use arrow_schema::SchemaRef;
use laminar_db::api::ApiError;
use laminar_db::subscription::{PortalFrame, SubscriptionPortal};
use pyo3::exceptions::{PyRuntimeError, PyStopAsyncIteration};
use pyo3::prelude::*;
use pyo3_async_runtimes::tokio::future_into_py;

use crate::async_support::block_on;
use crate::connection::PyConnection;
use crate::conversion::schema_to_pyarrow;
use crate::error::IntoPyResult;
use crate::query::QueryResult;
use crate::reader::Reader;

/// A data or durable-progress frame from a named stream subscription.
#[pyclass(name = "SubscriptionFrame", frozen, get_all)]
pub struct SubscriptionFrame {
    /// `"batch"` for rows or `"barrier"` for durable progress.
    kind: &'static str,
    /// Delivery sequence within this subscription.
    sequence: u64,
    /// Rows of a batch frame.
    batch: Option<QueryResult>,
    /// Checkpoint epoch of a barrier frame.
    epoch: Option<u64>,
    /// Checkpoint identifier of a barrier frame.
    checkpoint_id: Option<u64>,
    /// Last sequence a barrier frame's checkpoint covers.
    through_sequence: Option<u64>,
}

#[pymethods]
impl SubscriptionFrame {
    #[getter]
    fn is_batch(&self) -> bool {
        self.batch.is_some()
    }

    #[getter]
    fn is_barrier(&self) -> bool {
        self.batch.is_none()
    }

    fn __repr__(&self) -> String {
        match &self.batch {
            Some(batch) => format!(
                "SubscriptionFrame(kind='batch', sequence={}, rows={})",
                self.sequence,
                batch.num_rows()
            ),
            None => format!(
                "SubscriptionFrame(kind='barrier', sequence={}, epoch={}, checkpoint_id={}, through_sequence={})",
                self.sequence,
                self.epoch.unwrap_or_default(),
                self.checkpoint_id.unwrap_or_default(),
                self.through_sequence.unwrap_or_default()
            ),
        }
    }
}

impl SubscriptionFrame {
    pub fn from_core(frame: PortalFrame) -> PyResult<Self> {
        match frame {
            PortalFrame::Batch {
                batch,
                sequence,
                lease,
            } => Ok(Self {
                kind: "batch",
                sequence,
                batch: Some(QueryResult::from_subscription_batch(batch, lease)),
                epoch: None,
                checkpoint_id: None,
                through_sequence: None,
            }),
            PortalFrame::Barrier {
                sequence,
                epoch,
                checkpoint_id,
                through_sequence,
            } => Ok(Self {
                kind: "barrier",
                sequence,
                batch: None,
                epoch: Some(epoch),
                checkpoint_id: Some(checkpoint_id),
                through_sequence: Some(through_sequence),
            }),
            PortalFrame::Lagged(skipped) => Err(ApiError::subscription(format!(
                "subscription fell behind by {skipped} entries"
            )))
            .into_pyresult(),
            PortalFrame::Error { message } => Err(ApiError::subscription(message)).into_pyresult(),
        }
    }
}

/// A subscription's reader and the schema of its rows.
pub struct StreamReader {
    frames: Reader<SubscriptionPortal>,
    schema: SchemaRef,
    /// Dropping the last reference to a connection stops the pipeline that feeds this reader.
    _connection: Py<PyConnection>,
}

impl StreamReader {
    pub fn new(portal: SubscriptionPortal, connection: Py<PyConnection>) -> Self {
        Self {
            schema: portal.schema(),
            frames: Reader::new(portal),
            _connection: connection,
        }
    }

    pub async fn next_batch(&self) -> PyResult<Option<QueryResult>> {
        while let Some(frame) = self.frames.next().await? {
            if frame.batch.is_some() {
                return Ok(frame.batch);
            }
        }
        Ok(None)
    }

    pub fn is_active(&self) -> bool {
        self.frames.is_active()
    }

    pub fn cancel(&self) {
        self.frames.cancel();
    }

    fn try_next_batch(&self) -> PyResult<Option<QueryResult>> {
        while let Some(frame) = self.frames.try_next()? {
            if frame.batch.is_some() {
                return Ok(frame.batch);
            }
        }
        Ok(None)
    }

    fn schema(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        if self.frames.is_cancelled() {
            return Err(PyRuntimeError::new_err("subscription has been cancelled"));
        }
        schema_to_pyarrow(py, &self.schema)
    }

    fn state(&self) -> &'static str {
        if self.frames.is_cancelled() {
            "cancelled"
        } else if self.is_active() {
            "active"
        } else {
            "finished"
        }
    }
}

async fn within<T>(
    timeout_ms: u64,
    read: impl Future<Output = PyResult<Option<T>>>,
) -> PyResult<Option<T>> {
    tokio::time::timeout(Duration::from_millis(timeout_ms), read)
        .await
        .unwrap_or_else(|_| Err(ApiError::subscription_timeout()).into_pyresult())
}

/// A synchronous subscription to a named stream or materialized view.
#[pyclass(name = "StreamSubscription", frozen)]
pub struct StreamSubscription {
    reader: StreamReader,
}

#[pymethods]
impl StreamSubscription {
    #[getter]
    fn is_active(&self) -> bool {
        self.reader.is_active()
    }

    #[getter]
    fn schema(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.reader.schema(py)
    }

    /// Blocking wait for the next data or checkpoint frame.
    fn next_frame(&self, py: Python<'_>) -> PyResult<Option<SubscriptionFrame>> {
        block_on(py, self.reader.frames.next())
    }

    /// Wait for a frame for at most `timeout_ms` milliseconds.
    fn next_frame_timeout(
        &self,
        py: Python<'_>,
        timeout_ms: u64,
    ) -> PyResult<Option<SubscriptionFrame>> {
        block_on(py, within(timeout_ms, self.reader.frames.next()))
    }

    /// Non-blocking poll for the next data or checkpoint frame.
    fn try_next_frame(&self, py: Python<'_>) -> PyResult<Option<SubscriptionFrame>> {
        py.detach(|| self.reader.frames.try_next())
    }

    /// Blocking wait for the next data batch, skipping barrier frames.
    fn next(&self, py: Python<'_>) -> PyResult<Option<QueryResult>> {
        block_on(py, self.reader.next_batch())
    }

    /// Wait for a data batch for at most `timeout_ms` milliseconds, skipping barrier frames.
    fn next_timeout(&self, py: Python<'_>, timeout_ms: u64) -> PyResult<Option<QueryResult>> {
        block_on(py, within(timeout_ms, self.reader.next_batch()))
    }

    /// Non-blocking poll for the next data batch, skipping barrier frames.
    fn try_next(&self, py: Python<'_>) -> PyResult<Option<QueryResult>> {
        py.detach(|| self.reader.try_next_batch())
    }

    fn cancel(&self) {
        self.reader.cancel();
    }

    fn __repr__(&self) -> String {
        format!("StreamSubscription({})", self.reader.state())
    }

    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&self, py: Python<'_>) -> PyResult<Option<QueryResult>> {
        self.next(py)
    }

    fn __enter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __exit__(
        &self,
        _exc_type: &Bound<'_, PyAny>,
        _exc_val: &Bound<'_, PyAny>,
        _exc_tb: &Bound<'_, PyAny>,
    ) -> bool {
        self.cancel();
        false
    }
}

impl StreamSubscription {
    pub fn new(reader: StreamReader) -> Self {
        Self { reader }
    }
}

/// An asynchronous subscription to a named stream or materialized view.
#[pyclass(name = "AsyncStreamSubscription", frozen)]
pub struct AsyncStreamSubscription {
    reader: Arc<StreamReader>,
}

#[pymethods]
impl AsyncStreamSubscription {
    #[getter]
    fn is_active(&self) -> bool {
        self.reader.is_active()
    }

    #[getter]
    fn schema(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.reader.schema(py)
    }

    /// Await the next data or checkpoint frame.
    fn next_frame<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let reader = Arc::clone(&self.reader);
        future_into_py(py, async move { reader.frames.next().await })
    }

    /// Non-blocking poll for the next data or checkpoint frame.
    fn try_next_frame(&self, py: Python<'_>) -> PyResult<Option<SubscriptionFrame>> {
        py.detach(|| self.reader.frames.try_next())
    }

    /// Blocking wait for the next data batch, skipping barrier frames.
    fn next(&self, py: Python<'_>) -> PyResult<Option<QueryResult>> {
        block_on(py, self.reader.next_batch())
    }

    /// Blocking wait for a data batch for at most `timeout_ms` milliseconds.
    fn next_timeout(&self, py: Python<'_>, timeout_ms: u64) -> PyResult<Option<QueryResult>> {
        block_on(py, within(timeout_ms, self.reader.next_batch()))
    }

    /// Non-blocking poll for the next data batch, skipping barrier frames.
    fn try_next(&self, py: Python<'_>) -> PyResult<Option<QueryResult>> {
        py.detach(|| self.reader.try_next_batch())
    }

    fn cancel(&self) {
        self.reader.cancel();
    }

    fn __repr__(&self) -> String {
        format!("AsyncStreamSubscription({})", self.reader.state())
    }

    fn __aiter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __anext__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let reader = Arc::clone(&self.reader);
        future_into_py(py, async move {
            reader
                .next_batch()
                .await?
                .ok_or_else(|| PyStopAsyncIteration::new_err(()))
        })
    }

    fn __enter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __exit__(
        &self,
        _exc_type: &Bound<'_, PyAny>,
        _exc_val: &Bound<'_, PyAny>,
        _exc_tb: &Bound<'_, PyAny>,
    ) -> bool {
        self.cancel();
        false
    }

    fn __aenter__(slf: Py<Self>, py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        future_into_py(py, async move { Ok(slf) })
    }

    fn __aexit__<'py>(
        &self,
        py: Python<'py>,
        _exc_type: &Bound<'py, PyAny>,
        _exc_val: &Bound<'py, PyAny>,
        _exc_tb: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.cancel();
        future_into_py(py, async { Ok(false) })
    }
}

impl AsyncStreamSubscription {
    pub fn new(reader: StreamReader) -> Self {
        Self {
            reader: Arc::new(reader),
        }
    }
}
