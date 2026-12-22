//! Subscriptions that call a Python function for each batch from a background thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use parking_lot::Mutex;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3_async_runtimes::tokio::get_runtime;

use crate::query::QueryResult;
use crate::reader::{Reader, RunningQuery};
use crate::stream_subscription::StreamReader;

enum BatchReader {
    Query(Reader<RunningQuery>),
    Stream(StreamReader),
}

impl BatchReader {
    async fn next_batch(&self) -> PyResult<Option<QueryResult>> {
        match self {
            Self::Query(reader) => reader.next().await,
            Self::Stream(reader) => reader.next_batch().await,
        }
    }

    fn cancel(&self) {
        match self {
            Self::Query(reader) => reader.cancel(),
            Self::Stream(reader) => reader.cancel(),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::Query(_) => "query",
            Self::Stream(_) => "stream",
        }
    }
}

/// A subscription that calls `on_data` with each batch from a background thread.
#[pyclass(name = "CallbackSubscription", frozen)]
pub struct CallbackSubscription {
    reader: Arc<BatchReader>,
    is_running: Arc<AtomicBool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

#[pymethods]
impl CallbackSubscription {
    /// Whether the background thread is still running.
    #[getter]
    fn is_active(&self) -> bool {
        self.is_running.load(Ordering::Acquire)
    }

    /// Stop the subscription. Safe to call more than once.
    fn cancel(&self) {
        self.reader.cancel();
    }

    /// Block until the background thread exits.
    fn wait(&self, py: Python<'_>) -> PyResult<()> {
        let mut slot = self.thread.lock();
        let own_id = thread::current().id();
        if slot
            .as_ref()
            .is_some_and(|thread| thread.thread().id() == own_id)
        {
            return Err(PyRuntimeError::new_err(
                "wait() cannot be called from the subscription's own callback",
            ));
        }
        let Some(thread) = slot.take() else {
            return Ok(());
        };
        drop(slot);
        py.detach(|| thread.join())
            .map_err(|_| PyRuntimeError::new_err("the subscription's thread panicked"))
    }

    fn __repr__(&self) -> String {
        let state = if self.is_active() {
            "active"
        } else {
            "finished"
        };
        format!("CallbackSubscription({}, {state})", self.reader.kind())
    }
}

impl Drop for CallbackSubscription {
    fn drop(&mut self) {
        // Not joined: the thread may be waiting for the interpreter this drop holds.
        self.reader.cancel();
    }
}

impl CallbackSubscription {
    pub fn for_query(
        query: RunningQuery,
        on_data: Py<PyAny>,
        on_error: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        Self::spawn(BatchReader::Query(Reader::new(query)), on_data, on_error)
    }

    pub fn for_stream(
        reader: StreamReader,
        on_data: Py<PyAny>,
        on_error: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        Self::spawn(BatchReader::Stream(reader), on_data, on_error)
    }

    fn spawn(
        reader: BatchReader,
        on_data: Py<PyAny>,
        on_error: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        let reader = Arc::new(reader);
        let is_running = Arc::new(AtomicBool::new(true));
        let thread = thread::Builder::new()
            .name(format!("laminardb-callback-{}", reader.kind()))
            .spawn({
                let reader = Arc::clone(&reader);
                let is_running = Arc::clone(&is_running);
                move || {
                    deliver(&reader, &on_data, on_error.as_ref());
                    reader.cancel();
                    is_running.store(false, Ordering::Release);
                }
            })?;
        Ok(Self {
            reader,
            is_running,
            thread: Mutex::new(Some(thread)),
        })
    }
}

/// Call `on_data` with each batch until the subscription ends or a callback stops it.
fn deliver(reader: &BatchReader, on_data: &Py<PyAny>, on_error: Option<&Py<PyAny>>) {
    loop {
        let batch = match get_runtime().block_on(reader.next_batch()) {
            Ok(Some(batch)) => batch,
            Ok(None) => return,
            Err(error) => {
                Python::try_attach(|py| call_on_error(py, &error, on_error));
                return;
            }
        };
        let should_continue = Python::try_attach(|py| match on_data.call1(py, (batch,)) {
            Ok(_) => true,
            Err(error) => call_on_error(py, &error, on_error),
        });
        if !should_continue.unwrap_or(false) {
            return;
        }
    }
}

/// Pass an error to `on_error`; returns whether the subscription continues.
fn call_on_error(py: Python<'_>, error: &PyErr, on_error: Option<&Py<PyAny>>) -> bool {
    let Some(on_error) = on_error else {
        eprintln!("laminardb: callback error (no on_error handler): {error}");
        return false;
    };
    match on_error.call1(py, (error.to_string(),)) {
        Ok(_) => true,
        Err(error) => {
            eprintln!("laminardb: on_error callback raised: {error}");
            false
        }
    }
}
