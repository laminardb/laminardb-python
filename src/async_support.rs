//! Blocking on core calls, and the asynchronous query subscription.

use std::future::Future;
use std::sync::Arc;

use pyo3::exceptions::PyStopAsyncIteration;
use pyo3::prelude::*;
use pyo3_async_runtimes::tokio::{future_into_py, get_runtime};

use crate::reader::{Reader, RunningQuery};

/// Run a core call to completion on this thread, detached from the interpreter. Tasks the call
/// spawns outlive it on the shared runtime.
pub fn block_on<F>(py: Python<'_>, call: F) -> F::Output
where
    F: Future + Send,
    F::Output: Send,
{
    // A finalizer can run on a runtime worker, where only `block_in_place` allows blocking.
    py.detach(|| tokio::task::block_in_place(|| get_runtime().block_on(call)))
}

/// The result batches of one query, awaited as they are produced.
#[pyclass(name = "AsyncSubscription", frozen)]
pub struct AsyncSubscription {
    reader: Arc<Reader<RunningQuery>>,
}

#[pymethods]
impl AsyncSubscription {
    /// Whether the subscription is still active.
    #[getter]
    fn is_active(&self) -> bool {
        self.reader.is_active()
    }

    /// Cancel the subscription.
    fn cancel(&self) {
        self.reader.cancel();
    }

    fn __repr__(&self) -> &'static str {
        if self.is_active() {
            "AsyncSubscription(active)"
        } else {
            "AsyncSubscription(finished)"
        }
    }

    fn __aiter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __anext__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let reader = Arc::clone(&self.reader);
        future_into_py(py, async move {
            reader
                .next()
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

impl AsyncSubscription {
    pub fn new(query: RunningQuery) -> Self {
        Self {
            reader: Arc::new(Reader::new(query)),
        }
    }
}
