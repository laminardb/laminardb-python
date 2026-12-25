//! Python bindings for the LaminarDB streaming SQL database.

mod ai;
mod async_support;
mod callback;
mod catalog;
mod checkpoint;
mod config;
mod connection;
mod conversion;
mod error;
mod execute;
mod metrics;
mod process_function;
mod query;
mod reader;
mod stream_subscription;
mod subscription;
mod topology;
mod writer;

use pyo3::prelude::*;

use connection::PyConnection;

/// The native extension module for laminardb.
#[pymodule]
fn _laminardb(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;

    // Classes
    m.add_class::<PyConnection>()?;
    m.add_class::<writer::Writer>()?;
    m.add_class::<query::QueryResult>()?;
    m.add_class::<query::CommittedQueryResult>()?;
    m.add_class::<subscription::Subscription>()?;
    m.add_class::<async_support::AsyncSubscription>()?;
    m.add_class::<subscription::QueryStreamIter>()?;
    m.add_class::<stream_subscription::StreamSubscription>()?;
    m.add_class::<stream_subscription::AsyncStreamSubscription>()?;
    m.add_class::<stream_subscription::SubscriptionFrame>()?;
    m.add_class::<callback::CallbackSubscription>()?;
    m.add_class::<execute::ExecuteResult>()?;

    // Configuration
    m.add_class::<config::PyLaminarConfig>()?;
    m.add_class::<config::PyRestartPolicy>()?;
    m.add_class::<ai::PyAiConfig>()?;
    m.add_class::<ai::PyAiModel>()?;
    m.add_class::<ai::PyAiProvider>()?;

    // Checkpoints and topology migration
    m.add_class::<checkpoint::PyCheckpointResult>()?;
    m.add_class::<checkpoint::PyCheckpointStats>()?;
    m.add_class::<topology::PyMigratedObject>()?;
    m.add_class::<topology::PyTopologyDeclaration>()?;
    m.add_class::<topology::PyTopologyMigrationReceipt>()?;

    // Catalog info classes
    m.add_class::<catalog::PySourceInfo>()?;
    m.add_class::<catalog::PySinkInfo>()?;
    m.add_class::<catalog::PyStreamInfo>()?;
    m.add_class::<catalog::PyQueryInfo>()?;
    m.add_class::<catalog::PyMaterializedViewInfo>()?;
    m.add_class::<catalog::PyConnectorInfo>()?;
    m.add_class::<catalog::PyConnectorOption>()?;

    // Topology & metrics classes
    m.add_class::<metrics::PyPipelineNode>()?;
    m.add_class::<metrics::PyPipelineEdge>()?;
    m.add_class::<metrics::PyPipelineTopology>()?;
    m.add_class::<metrics::PyPipelineMetrics>()?;
    m.add_class::<metrics::PySourceMetrics>()?;
    m.add_class::<metrics::PyStreamMetrics>()?;

    // Exceptions
    error::register_exceptions(m)?;

    error::register_codes(m)?;

    // Module-level functions
    m.add_function(wrap_pyfunction!(open, m)?)?;
    m.add_function(wrap_pyfunction!(connect, m)?)?;

    Ok(())
}

/// Open a LaminarDB database.
///
/// `path` is accepted for compatibility and does not select where data is stored: set
/// `LaminarConfig.storage_dir` for that.
///
/// Example:
///     db = laminardb.open("mydb", config=laminardb.LaminarConfig(buffer_size=1024))
#[pyfunction]
#[pyo3(signature = (path, *, config=None))]
#[allow(unused_variables)]
fn open(
    py: Python<'_>,
    path: &str,
    config: Option<&config::PyLaminarConfig>,
) -> PyResult<PyConnection> {
    PyConnection::open(py, config)
}

/// Open an in-memory database. Remote connections are not supported, so `uri` must be
/// `":memory:"`.
#[pyfunction]
fn connect(py: Python<'_>, uri: &str) -> PyResult<PyConnection> {
    if uri != ":memory:" {
        return Err(pyo3::exceptions::PyNotImplementedError::new_err(format!(
            "Remote connections are not yet supported. \
             Use laminardb.open(\":memory:\") for an in-memory database. \
             Got: {uri:?}"
        )));
    }
    PyConnection::open(py, None)
}
