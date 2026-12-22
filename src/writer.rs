//! `Writer` pushes batches to one source.

use std::sync::Arc;

use arrow_array::RecordBatch;
use laminar_db::{DbError, UntypedSourceHandle};
use parking_lot::Mutex;
use pyo3::prelude::*;

use crate::connection::PyConnection;
use crate::conversion;
use crate::error::{IntoPyResult, writer_closed};

/// A writer for a source. Each insert reaches the source at once.
///
///     with conn.writer("sensors") as writer:
///         writer.insert({"ts": 1, "value": 42.0})
#[pyclass(name = "Writer", frozen)]
pub struct Writer {
    /// `None` once the writer is closed.
    source: Mutex<Option<Arc<UntypedSourceHandle>>>,
    /// Dropping the last reference to a connection stops the pipeline that reads the source.
    _connection: Py<PyConnection>,
}

#[pymethods]
impl Writer {
    /// Push data to the source.
    fn insert(&self, py: Python<'_>, data: &Bound<'_, PyAny>) -> PyResult<()> {
        let source = self.source()?;
        let batches = conversion::python_to_batches(py, data)?;
        py.detach(|| push_batches(&source, batches))?;
        Ok(())
    }

    /// Kept for compatibility: inserts are not buffered, so this only checks that the writer is
    /// open. Returns 0.
    fn flush(&self) -> PyResult<u64> {
        self.source().map(|_| 0)
    }

    /// Close the writer. Safe to call more than once.
    fn close(&self) {
        self.source.lock().take();
    }

    /// Name of the source.
    #[getter]
    fn name(&self) -> PyResult<String> {
        Ok(self.source()?.name().to_owned())
    }

    /// Schema of the source as a PyArrow Schema.
    #[getter]
    fn schema(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        conversion::schema_to_pyarrow(py, self.source()?.schema())
    }

    /// Declare that no event at or before `timestamp` will follow.
    fn watermark(&self, timestamp: i64) -> PyResult<()> {
        self.source()?.watermark(timestamp);
        Ok(())
    }

    #[getter]
    fn current_watermark(&self) -> PyResult<i64> {
        Ok(self.source()?.current_watermark())
    }

    /// Batches waiting in the source's queue.
    #[getter]
    fn pending(&self) -> PyResult<usize> {
        Ok(self.source()?.pending())
    }

    /// Capacity of the source's queue.
    #[getter]
    fn capacity(&self) -> PyResult<usize> {
        Ok(self.source()?.capacity())
    }

    /// Whether the source's queue is over 80% full. An insert into a full queue fails.
    #[getter]
    fn is_backpressured(&self) -> PyResult<bool> {
        Ok(self.source()?.is_backpressured())
    }

    fn __repr__(&self) -> String {
        match self.source() {
            Ok(source) => format!("Writer(source='{}', open)", source.name()),
            Err(_) => "Writer(closed)".to_owned(),
        }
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
        self.close();
        false
    }
}

impl Writer {
    pub fn new(source: UntypedSourceHandle, connection: Py<PyConnection>) -> Self {
        Self {
            source: Mutex::new(Some(Arc::new(source))),
            _connection: connection,
        }
    }

    fn source(&self) -> PyResult<Arc<UntypedSourceHandle>> {
        self.source.lock().clone().ok_or_else(writer_closed)
    }
}

/// Fit `batches` to the source's schema, push them in order and return their row count. A batch the
/// source rejects leaves the ones before it in the source.
pub fn push_batches(source: &UntypedSourceHandle, batches: Vec<RecordBatch>) -> PyResult<u64> {
    let mut rows = 0;
    for batch in conversion::align_batches_to_schema(batches, source.schema())? {
        let batch_rows = batch.num_rows() as u64;
        source
            .push_arrow(batch)
            .map_err(DbError::from)
            .into_pyresult()?;
        rows += batch_rows;
    }
    Ok(rows)
}
