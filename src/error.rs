//! Python exceptions and the mapping from core errors to them.
//!
//! Every exception carries a numeric `.code` from `laminardb.codes`. Checkpoint, connector and
//! pipeline failures all carry `INTERNAL_ERROR`; the core's own error code tells them apart.

use laminar_core::error_codes;
use laminar_db::DbError;
use laminar_db::api::{ApiError, codes};
use pyo3::create_exception;
use pyo3::exceptions::PyException;
use pyo3::prelude::*;

use crate::topology::PyTopologyMigrationReceipt;

create_exception!(
    laminardb,
    LaminarError,
    PyException,
    "Base exception for all LaminarDB errors."
);
create_exception!(
    laminardb,
    ConnectionError,
    LaminarError,
    "Raised when a connection cannot be established or is closed."
);
create_exception!(
    laminardb,
    QueryError,
    LaminarError,
    "Raised when a SQL query fails."
);
create_exception!(
    laminardb,
    IngestionError,
    LaminarError,
    "Raised when data ingestion fails."
);
create_exception!(
    laminardb,
    SchemaError,
    LaminarError,
    "Raised when a schema operation fails."
);
create_exception!(
    laminardb,
    SubscriptionError,
    LaminarError,
    "Raised when a subscription operation fails."
);
create_exception!(
    laminardb,
    StreamError,
    LaminarError,
    "Raised when the streaming pipeline fails."
);
create_exception!(
    laminardb,
    TopologyMigrationNotStartedError,
    StreamError,
    "Raised when a topology migration was recorded but its pipeline did not start."
);
create_exception!(
    laminardb,
    CheckpointError,
    LaminarError,
    "Raised when a checkpoint operation fails."
);
create_exception!(
    laminardb,
    ConnectorError,
    LaminarError,
    "Raised when a connector operation fails."
);

type NewException = fn(String) -> PyErr;

/// Converts a core result to a `PyResult`.
pub trait IntoPyResult<T> {
    fn into_pyresult(self) -> PyResult<T>;
}

impl<T> IntoPyResult<T> for Result<T, ApiError> {
    fn into_pyresult(self) -> PyResult<T> {
        self.map_err(|error| api_error(&error))
    }
}

impl<T> IntoPyResult<T> for Result<T, DbError> {
    fn into_pyresult(self) -> PyResult<T> {
        self.map_err(db_error)
    }
}

pub fn connection_closed() -> PyErr {
    api_error(&ApiError::Connection {
        code: codes::CONNECTION_CLOSED,
        message: "Connection is closed".into(),
    })
}

pub fn writer_closed() -> PyErr {
    api_error(&ApiError::Ingestion {
        code: codes::WRITER_CLOSED,
        message: "Writer is closed".into(),
    })
}

pub fn batch_schema_mismatch(message: String) -> PyErr {
    api_error(&ApiError::Ingestion {
        code: codes::BATCH_SCHEMA_MISMATCH,
        message,
    })
}

pub fn invalid_schema(message: String) -> PyErr {
    api_error(&ApiError::Schema {
        code: codes::INVALID_SCHEMA,
        message,
    })
}

pub fn ingestion_error(message: impl Into<String>) -> PyErr {
    api_error(&ApiError::ingestion(message))
}

pub fn query_error(message: impl Into<String>) -> PyErr {
    api_error(&ApiError::query(message))
}

pub fn checkpoint_error(message: String) -> PyErr {
    db_error(DbError::Checkpoint(message))
}

fn api_error(error: &ApiError) -> PyErr {
    let new_exception: NewException = match error {
        ApiError::Connection { .. } => ConnectionError::new_err,
        ApiError::Schema { .. } => SchemaError::new_err,
        ApiError::Ingestion { .. } => IngestionError::new_err,
        ApiError::Query { .. } => QueryError::new_err,
        ApiError::Subscription { .. } => SubscriptionError::new_err,
        ApiError::Internal { .. } => LaminarError::new_err,
    };
    exception(new_exception, error)
}

fn db_error(error: DbError) -> PyErr {
    match &error {
        DbError::SubscriptionReplayPruned { .. }
        | DbError::SubscriptionEpochNotCommitted { .. }
        | DbError::SubscriptionSequencePruned { .. }
        | DbError::SubscriptionSequenceNotPublished { .. } => {
            return api_error(&ApiError::subscription(error.to_string()));
        }
        DbError::CommittedRead(_) => return query_error(error.to_string()),
        DbError::TopologyMigrationNotStarted { receipt, .. } => {
            let receipt = PyTopologyMigrationReceipt::from_core((**receipt).clone());
            let exception = exception(TopologyMigrationNotStartedError::new_err, &error.into());
            set_attribute(&exception, "receipt", receipt);
            return exception;
        }
        _ => {}
    }
    let new_exception: NewException = match error.code() {
        error_codes::CHECKPOINT_FAILED => CheckpointError::new_err,
        error_codes::CONNECTOR_CONNECTION_FAILED => ConnectorError::new_err,
        error_codes::PIPELINE_ERROR | error_codes::MANAGED_STATE_BUDGET_EXCEEDED => {
            StreamError::new_err
        }
        _ => return api_error(&error.into()),
    };
    exception(new_exception, &error.into())
}

fn exception(new_exception: NewException, error: &ApiError) -> PyErr {
    let code = error.code();
    let title = CODES
        .iter()
        .find(|(_, known, _)| *known == code)
        .map_or("Unknown error", |(_, _, title)| *title);
    let exception = new_exception(format!("{title} ({code}): {}", error.message()));
    set_attribute(&exception, "code", code);
    exception
}

/// Fails only while the interpreter shuts down, when nothing can read the attribute.
fn set_attribute<T>(exception: &PyErr, name: &str, value: T)
where
    T: for<'py> IntoPyObject<'py>,
{
    let _ = Python::try_attach(|py| exception.value(py).setattr(name, value));
}

/// Each error code: its name in `laminardb.codes`, its value and its title in messages.
const CODES: &[(&str, i32, &str)] = &[
    (
        "CONNECTION_FAILED",
        codes::CONNECTION_FAILED,
        "Connection failed",
    ),
    (
        "CONNECTION_CLOSED",
        codes::CONNECTION_CLOSED,
        "Connection closed",
    ),
    (
        "CONNECTION_IN_USE",
        codes::CONNECTION_IN_USE,
        "Connection in use",
    ),
    ("TABLE_NOT_FOUND", codes::TABLE_NOT_FOUND, "Table not found"),
    ("TABLE_EXISTS", codes::TABLE_EXISTS, "Table exists"),
    ("SCHEMA_MISMATCH", codes::SCHEMA_MISMATCH, "Schema mismatch"),
    ("INVALID_SCHEMA", codes::INVALID_SCHEMA, "Invalid schema"),
    (
        "INGESTION_FAILED",
        codes::INGESTION_FAILED,
        "Ingestion failed",
    ),
    ("WRITER_CLOSED", codes::WRITER_CLOSED, "Writer closed"),
    (
        "BATCH_SCHEMA_MISMATCH",
        codes::BATCH_SCHEMA_MISMATCH,
        "Batch schema mismatch",
    ),
    ("QUERY_FAILED", codes::QUERY_FAILED, "Query failed"),
    ("SQL_PARSE_ERROR", codes::SQL_PARSE_ERROR, "SQL parse error"),
    ("QUERY_CANCELLED", codes::QUERY_CANCELLED, "Query cancelled"),
    (
        "SUBSCRIPTION_FAILED",
        codes::SUBSCRIPTION_FAILED,
        "Subscription failed",
    ),
    (
        "SUBSCRIPTION_CLOSED",
        codes::SUBSCRIPTION_CLOSED,
        "Subscription closed",
    ),
    (
        "SUBSCRIPTION_TIMEOUT",
        codes::SUBSCRIPTION_TIMEOUT,
        "Subscription timeout",
    ),
    ("INTERNAL_ERROR", codes::INTERNAL_ERROR, "Internal error"),
    ("SHUTDOWN", codes::SHUTDOWN, "Shutdown"),
];

/// Add the exception classes to the module.
pub fn register_exceptions(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    module.add("LaminarError", py.get_type::<LaminarError>())?;
    module.add("ConnectionError", py.get_type::<ConnectionError>())?;
    module.add("QueryError", py.get_type::<QueryError>())?;
    module.add("IngestionError", py.get_type::<IngestionError>())?;
    module.add("SchemaError", py.get_type::<SchemaError>())?;
    module.add("SubscriptionError", py.get_type::<SubscriptionError>())?;
    module.add("StreamError", py.get_type::<StreamError>())?;
    module.add(
        "TopologyMigrationNotStartedError",
        py.get_type::<TopologyMigrationNotStartedError>(),
    )?;
    module.add("CheckpointError", py.get_type::<CheckpointError>())?;
    module.add("ConnectorError", py.get_type::<ConnectorError>())?;
    Ok(())
}

/// Add the `codes` submodule.
pub fn register_codes(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let submodule = PyModule::new(module.py(), "codes")?;
    for (name, code, _) in CODES {
        submodule.add(*name, code)?;
    }
    module.add_submodule(&submodule)
}
