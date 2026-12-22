//! Synchronous readers of a running query: `Subscription` and the iterator of
//! `Connection.stream()`.

use pyo3::prelude::*;

use crate::async_support::block_on;
use crate::query::QueryResult;
use crate::reader::{Reader, RunningQuery};

/// The result batches of one query, read as they are produced.
#[pyclass(name = "Subscription", frozen)]
pub struct Subscription {
    reader: Reader<RunningQuery>,
}

#[pymethods]
impl Subscription {
    /// Whether the subscription is still active.
    #[getter]
    fn is_active(&self) -> bool {
        self.reader.is_active()
    }

    /// Cancel the subscription.
    fn cancel(&self) {
        self.reader.cancel();
    }

    /// Non-blocking poll for the next result.
    fn try_next(&self, py: Python<'_>) -> PyResult<Option<QueryResult>> {
        py.detach(|| self.reader.try_next())
    }

    fn __repr__(&self) -> &'static str {
        if self.is_active() {
            "Subscription(active)"
        } else {
            "Subscription(finished)"
        }
    }

    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&self, py: Python<'_>) -> PyResult<Option<QueryResult>> {
        block_on(py, self.reader.next())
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

impl Subscription {
    pub fn new(query: RunningQuery) -> Self {
        Self {
            reader: Reader::new(query),
        }
    }
}

/// The iterator of `Connection.stream()`.
#[pyclass(name = "_QueryStreamIter", frozen)]
pub struct QueryStreamIter {
    reader: Reader<RunningQuery>,
}

#[pymethods]
impl QueryStreamIter {
    /// Non-blocking poll for the next result batch.
    fn try_next(&self, py: Python<'_>) -> PyResult<Option<QueryResult>> {
        py.detach(|| self.reader.try_next())
    }

    /// Whether the stream is still active.
    #[getter]
    fn is_active(&self) -> bool {
        self.reader.is_active()
    }

    /// Cancel the stream.
    fn cancel(&self) {
        self.reader.cancel();
    }

    fn __repr__(&self) -> &'static str {
        if self.is_active() {
            "QueryStream(active)"
        } else {
            "QueryStream(finished)"
        }
    }

    fn __iter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __next__(&self, py: Python<'_>) -> PyResult<Option<QueryResult>> {
        block_on(py, self.reader.next())
    }
}

impl QueryStreamIter {
    pub fn new(query: RunningQuery) -> Self {
        Self {
            reader: Reader::new(query),
        }
    }
}
