//! `Connection`: one LaminarDB database.
//!
//! Every core call runs detached from the interpreter. The connection hands out the core database
//! under its lock and releases the lock before the call, so calls from different threads run
//! concurrently.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use arrow_array::cast::AsArray;
use laminar_db::api::ApiError;
use laminar_db::process_function::remote::{LocalPythonWorker, LocalPythonWorkerConfig};
use laminar_db::subscription::SubscribeStart;
use laminar_db::{
    CommittedRead, DbError, ExecuteResult as CoreExecuteResult, LaminarDB, UntypedSourceHandle,
};
use parking_lot::Mutex;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use pyo3_async_runtimes::tokio::future_into_py;

use crate::async_support::{AsyncSubscription, block_on};
use crate::callback::CallbackSubscription;
use crate::catalog::{
    PyConnectorInfo, PyMaterializedViewInfo, PyQueryInfo, PySinkInfo, PySourceInfo, PyStreamInfo,
};
use crate::checkpoint::{PyCheckpointResult, PyCheckpointStats};
use crate::config::PyLaminarConfig;
use crate::conversion;
use crate::error::{IntoPyResult, connection_closed, invalid_schema, query_error};
use crate::execute::ExecuteResult;
use crate::metrics::{PyPipelineMetrics, PyPipelineTopology, PySourceMetrics, PyStreamMetrics};
use crate::process_function;
use crate::query::{CommittedQueryResult, QueryResult};
use crate::reader::RunningQuery;
use crate::stream_subscription::{AsyncStreamSubscription, StreamReader, StreamSubscription};
use crate::subscription::{QueryStreamIter, Subscription};
use crate::topology::{PyTopologyDeclaration, PyTopologyMigrationReceipt};
use crate::writer::{Writer, push_batches};

/// A connection to a LaminarDB database.
///
/// Use as a context manager for automatic cleanup:
///
///     with laminardb.open(":memory:") as conn:
///         conn.insert("sensors", {"ts": 1, "value": 42.0})
#[pyclass(name = "Connection", frozen)]
pub struct PyConnection {
    /// `None` once the connection is closed.
    database: Mutex<Option<OpenDatabase>>,
}

/// A database and the Python workers that its process functions call.
struct OpenDatabase {
    db: Arc<LaminarDB>,
    process_workers: Vec<LocalPythonWorker>,
}

impl OpenDatabase {
    async fn shutdown(self) -> Result<(), DbError> {
        process_function::shut_down(&self.db, self.process_workers).await
    }
}

#[pymethods]
impl PyConnection {
    // ── Ingestion ──

    /// Insert data into a source. Returns the number of rows inserted.
    fn insert(&self, py: Python<'_>, table: &str, data: &Bound<'_, PyAny>) -> PyResult<u64> {
        let source = self.source(py, table)?;
        let batches = conversion::python_to_batches(py, data)?;
        py.detach(|| push_batches(&source, batches))
    }

    /// Insert JSON string data into a source.
    fn insert_json(&self, py: Python<'_>, table: &str, data: &str) -> PyResult<u64> {
        let source = self.source(py, table)?;
        py.detach(|| push_batches(&source, conversion::json_str_to_batches(data)?))
    }

    /// Insert CSV string data into a source.
    fn insert_csv(&self, py: Python<'_>, table: &str, data: &str) -> PyResult<u64> {
        let source = self.source(py, table)?;
        py.detach(|| push_batches(&source, conversion::csv_str_to_batches(data)?))
    }

    /// Create a writer for repeated inserts into one source.
    fn writer(slf: &Bound<'_, Self>, table: &str) -> PyResult<Writer> {
        let source = slf.get().source(slf.py(), table)?;
        Ok(Writer::new(source, slf.clone().unbind()))
    }

    // ── Queries ──

    /// Execute a SQL statement (DDL, DML, or query).
    fn execute(&self, py: Python<'_>, sql: &str) -> PyResult<ExecuteResult> {
        let db = self.db()?;
        block_on(py, async {
            ExecuteResult::from_core(db.execute(sql).await.into_pyresult()?).await
        })
    }

    /// Execute a SQL query and return the full result.
    fn query(&self, py: Python<'_>, sql: &str) -> PyResult<QueryResult> {
        let db = self.db()?;
        block_on(py, run_query(&db, sql))
    }

    /// Execute a SQL query (DuckDB-style alias for `query()`).
    fn sql(&self, py: Python<'_>, query: &str) -> PyResult<QueryResult> {
        self.query(py, query)
    }

    /// Execute a SQL query and iterate over its result batches as they are produced.
    fn stream(&self, py: Python<'_>, sql: &str) -> PyResult<QueryStreamIter> {
        self.start_query(py, sql).map(QueryStreamIter::new)
    }

    /// Query materialized views as of one committed checkpoint.
    ///
    /// By default this reads the newest committed checkpoint. `epoch` reads exactly that one while it
    /// is retained, `at_least_epoch` waits for a checkpoint at or after it, and `recent` waits for
    /// one that holds every record the views' sources could see when the call was made.
    #[pyo3(signature = (sql, *, epoch=None, at_least_epoch=None, recent=false))]
    fn query_committed(
        &self,
        py: Python<'_>,
        sql: &str,
        epoch: Option<u64>,
        at_least_epoch: Option<u64>,
        recent: bool,
    ) -> PyResult<Py<CommittedQueryResult>> {
        let at = match (epoch, at_least_epoch, recent) {
            (None, None, false) => CommittedRead::Latest,
            (Some(epoch), None, false) => CommittedRead::Exact(epoch),
            (None, Some(epoch), false) => CommittedRead::AtLeast(epoch),
            (None, at_least, true) => CommittedRead::Recent {
                at_least: at_least.unwrap_or(0),
            },
            (Some(_), _, _) => {
                return Err(PyValueError::new_err(
                    "epoch cannot be combined with at_least_epoch or recent",
                ));
            }
        };
        let db = self.db()?;
        let query = block_on(py, db.query_committed(sql, at)).into_pyresult()?;
        CommittedQueryResult::from_core(py, query)
    }

    /// Query a materialized view's rows, or re-run a stream's SQL as a batch query. `filter` is a
    /// SQL condition on the result.
    #[pyo3(signature = (name, filter = None))]
    fn query_stream(
        &self,
        py: Python<'_>,
        name: &str,
        filter: Option<&str>,
    ) -> PyResult<QueryResult> {
        let db = self.db()?;
        block_on(py, async {
            let quoted = quote_identifier(name);
            let relation = if db.materialized_views().iter().any(|view| view.name == name) {
                quoted
            } else {
                let sql = stream_sql(&db, name)
                    .ok_or_else(|| query_error(format!("Stream not found: {name}")))?;
                format!("({sql}) AS {quoted}")
            };
            let sql = match filter {
                Some(filter) => format!("SELECT * FROM {relation} WHERE {filter}"),
                None => format!("SELECT * FROM {relation}"),
            };
            run_query(&db, &sql).await
        })
    }

    /// Show the query execution plan, one `key: value` line per property.
    fn explain(&self, py: Python<'_>, query: &str) -> PyResult<String> {
        let db = self.db()?;
        let explain = format!("EXPLAIN {query}");
        let CoreExecuteResult::Metadata(plan) =
            block_on(py, db.execute(&explain)).into_pyresult()?
        else {
            return Err(query_error("EXPLAIN did not return a plan"));
        };
        let text = |index: usize| plan.columns().get(index)?.as_string_opt::<i32>();
        let (Some(keys), Some(values)) = (text(0), text(1)) else {
            return Err(query_error("EXPLAIN returned an unknown plan format"));
        };
        let lines: Vec<_> = keys
            .iter()
            .zip(values)
            .map(|(key, value)| {
                format!("{}: {}", key.unwrap_or_default(), value.unwrap_or_default())
            })
            .collect();
        Ok(lines.join("\n"))
    }

    /// Cancel a running query by ID.
    fn cancel_query(&self, py: Python<'_>, query_id: u64) -> PyResult<()> {
        self.with_db(py, |db| db.cancel_query(query_id))?
            .into_pyresult()
    }

    // ── Subscriptions ──

    /// Run a SQL query and read its result batches as they are produced (sync iterator).
    ///
    /// The query reads the rows present now and then ends. To follow new rows, create a stream and
    /// use `subscribe_stream()`.
    fn subscribe(&self, py: Python<'_>, sql: &str) -> PyResult<Subscription> {
        self.start_query(py, sql).map(Subscription::new)
    }

    /// Like `subscribe()`, as an async iterator.
    fn subscribe_async<'py>(&self, py: Python<'py>, sql: String) -> PyResult<Bound<'py, PyAny>> {
        let db = self.db()?;
        future_into_py(py, async move {
            RunningQuery::start(&db, &sql)
                .await
                .map(AsyncSubscription::new)
        })
    }

    /// Like `subscribe()`, calling `on_data` from a background thread.
    ///
    /// `on_data` receives a `QueryResult` for each batch. `on_error` receives the message of an
    /// error the subscription or `on_data` raised; the subscription stops if it is absent or
    /// raises.
    #[pyo3(signature = (sql, on_data, on_error = None))]
    fn subscribe_callback(
        &self,
        py: Python<'_>,
        sql: &str,
        on_data: Py<PyAny>,
        on_error: Option<Py<PyAny>>,
    ) -> PyResult<CallbackSubscription> {
        let query = self.start_query(py, sql)?;
        CallbackSubscription::for_query(query, on_data, on_error)
    }

    /// Subscribe to a named stream or materialized view (sync iterator).
    ///
    /// A materialized view delivers its current rows first, then each change to them. `filter` is
    /// a SQL condition on the rows. `as_of_epoch` and `after_sequence` resume after that
    /// checkpoint epoch or delivery sequence, on a stream created with `retain_history`.
    #[pyo3(signature = (name, *, filter=None, as_of_epoch=None, after_sequence=None))]
    fn subscribe_stream(
        slf: &Bound<'_, Self>,
        name: &str,
        filter: Option<&str>,
        as_of_epoch: Option<u64>,
        after_sequence: Option<u64>,
    ) -> PyResult<StreamSubscription> {
        let start = subscribe_start(as_of_epoch, after_sequence)?;
        Self::open_subscription(slf, name, filter, start).map(StreamSubscription::new)
    }

    /// Subscribe to a named stream or materialized view (async iterator). The options are those of
    /// `subscribe_stream()`.
    #[pyo3(signature = (name, *, filter=None, as_of_epoch=None, after_sequence=None))]
    fn subscribe_stream_async<'py>(
        slf: &Bound<'py, Self>,
        name: String,
        filter: Option<String>,
        as_of_epoch: Option<u64>,
        after_sequence: Option<u64>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let start = subscribe_start(as_of_epoch, after_sequence)?;
        let db = slf.get().db()?;
        let connection = slf.clone().unbind();
        future_into_py(slf.py(), async move {
            let portal = db
                .open_subscription(&name, filter.as_deref(), start)
                .await
                .into_pyresult()?;
            Ok(AsyncStreamSubscription::new(StreamReader::new(
                portal, connection,
            )))
        })
    }

    /// Subscribe to a named stream or materialized view with a callback. The callbacks are those of
    /// `subscribe_callback()` and the options those of `subscribe_stream()`.
    #[pyo3(signature = (name, on_data, on_error=None, *, filter=None, as_of_epoch=None, after_sequence=None))]
    fn subscribe_stream_callback(
        slf: &Bound<'_, Self>,
        name: &str,
        on_data: Py<PyAny>,
        on_error: Option<Py<PyAny>>,
        filter: Option<&str>,
        as_of_epoch: Option<u64>,
        after_sequence: Option<u64>,
    ) -> PyResult<CallbackSubscription> {
        let start = subscribe_start(as_of_epoch, after_sequence)?;
        let reader = Self::open_subscription(slf, name, filter, start)?;
        CallbackSubscription::for_stream(reader, on_data, on_error)
    }

    // ── Catalog ──

    /// Create a source from a PyArrow Schema or a dict of column names to type names.
    fn create_table(&self, py: Python<'_>, name: &str, schema: &Bound<'_, PyAny>) -> PyResult<()> {
        let columns = conversion::python_to_schema(schema)?
            .fields()
            .iter()
            .map(|field| {
                Ok(format!(
                    "{} {}",
                    field.name(),
                    arrow_type_to_sql(field.data_type())?
                ))
            })
            .collect::<PyResult<Vec<_>>>()?
            .join(", ");
        let db = self.db()?;
        let ddl = format!("CREATE SOURCE {name} ({columns})");
        block_on(py, db.execute(&ddl)).into_pyresult()?;
        Ok(())
    }

    /// Get the schema of a source, stream, materialized view or table as a PyArrow Schema.
    fn schema(&self, py: Python<'_>, table: &str) -> PyResult<Py<PyAny>> {
        let db = self.db()?;
        let (schema, _) = block_on(py, async {
            let select = format!("SELECT * FROM {}", quote_identifier(table));
            match db.read_schema(&select).await {
                // The core cannot select from a stream that was created before its source.
                Err(DbError::DataFusion(_)) => match stream_sql(&db, table) {
                    Some(sql) => db.read_schema(&sql).await.into_pyresult(),
                    None => Err(ApiError::table_not_found(table)).into_pyresult(),
                },
                schema => schema.into_pyresult(),
            }
        })?;
        conversion::schema_to_pyarrow(py, &schema)
    }

    /// List the names of all sources.
    fn list_tables(&self, py: Python<'_>) -> PyResult<Vec<String>> {
        self.with_db(py, |db| {
            db.sources().into_iter().map(|source| source.name).collect()
        })
    }

    /// List the names of all sources (DuckDB-style alias for `list_tables()`).
    fn tables(&self, py: Python<'_>) -> PyResult<Vec<String>> {
        self.list_tables(py)
    }

    /// List the names of all streams, materialized views included.
    fn list_streams(&self, py: Python<'_>) -> PyResult<Vec<String>> {
        self.with_db(py, |db| {
            db.streams().into_iter().map(|stream| stream.name).collect()
        })
    }

    /// List the names of all sinks.
    fn list_sinks(&self, py: Python<'_>) -> PyResult<Vec<String>> {
        self.with_db(py, |db| {
            db.sinks().into_iter().map(|sink| sink.name).collect()
        })
    }

    /// List source info with schemas and watermark columns.
    fn sources(&self, py: Python<'_>) -> PyResult<Vec<PySourceInfo>> {
        self.with_db(py, |db| {
            db.sources()
                .into_iter()
                .map(PySourceInfo::from_core)
                .collect()
        })
    }

    /// List sink info.
    fn sinks(&self, py: Python<'_>) -> PyResult<Vec<PySinkInfo>> {
        self.with_db(py, |db| {
            db.sinks().into_iter().map(PySinkInfo::from_core).collect()
        })
    }

    /// List stream info with SQL definitions.
    fn streams(&self, py: Python<'_>) -> PyResult<Vec<PyStreamInfo>> {
        self.with_db(py, |db| {
            db.streams()
                .into_iter()
                .map(PyStreamInfo::from_core)
                .collect()
        })
    }

    /// List the names of all streams (DuckDB-style alias for `list_streams()`).
    fn materialized_views(&self, py: Python<'_>) -> PyResult<Vec<String>> {
        self.list_streams(py)
    }

    /// List materialized views with their SQL definitions and states.
    fn materialized_view_info(&self, py: Python<'_>) -> PyResult<Vec<PyMaterializedViewInfo>> {
        self.with_db(py, |db| {
            db.materialized_views()
                .into_iter()
                .map(PyMaterializedViewInfo::from_core)
                .collect()
        })
    }

    /// List active and completed query info.
    fn queries(&self, py: Python<'_>) -> PyResult<Vec<PyQueryInfo>> {
        self.with_db(py, |db| {
            db.queries()
                .into_iter()
                .map(PyQueryInfo::from_core)
                .collect()
        })
    }

    /// List the connectors this build provides: its sources, then its sinks.
    fn connectors(&self, py: Python<'_>) -> PyResult<Vec<PyConnectorInfo>> {
        self.with_db(py, |db| {
            let registry = db.connector_registry();
            let sources = registry.list_sources();
            let sinks = registry.list_sinks();
            sources
                .iter()
                .filter_map(|name| registry.source_info(name))
                .chain(sinks.iter().filter_map(|name| registry.sink_info(name)))
                .map(PyConnectorInfo::from_core)
                .collect()
        })
    }

    // ── Process functions ──

    /// Run a Python process function over `source` and publish its output as the stream `output`.
    ///
    /// Call it after creating the source and before `start()`. `laminardb-process build` writes the
    /// manifest of `handler_file`. For `handler.py` it is `handler.manifest.json` unless `manifest`
    /// is given. `python` runs the worker and needs the package `laminardb-process`; by default it is
    /// this interpreter. `timeout_ms` is the longest that a call may take, at most 30000. It includes
    /// the time to replace a lost worker.
    ///
    /// A lost worker is replaced at most five times in a minute. After that the pipeline fails, and
    /// closing the connection raises the reason. The connection stops the worker when it closes.
    #[pyo3(signature = (handler_file, *, source, output, manifest=None, python=None, python_paths=Vec::new(), max_in_flight=2, timeout_ms=15_000))]
    #[allow(clippy::too_many_arguments)]
    fn register_process_function(
        &self,
        py: Python<'_>,
        handler_file: PathBuf,
        source: &str,
        output: &str,
        manifest: Option<PathBuf>,
        python: Option<PathBuf>,
        python_paths: Vec<PathBuf>,
        max_in_flight: usize,
        timeout_ms: u64,
    ) -> PyResult<()> {
        let db = self.db()?;
        let config = LocalPythonWorkerConfig {
            python: match python {
                Some(python) => python,
                None => py.import("sys")?.getattr("executable")?.extract()?,
            },
            manifest: manifest.unwrap_or_else(|| handler_file.with_extension("manifest.json")),
            handler_file,
            python_paths,
            max_in_flight,
            timeout: Duration::from_millis(timeout_ms),
        };
        let worker = block_on(
            py,
            process_function::start_worker(&db, source, output, config),
        )
        .into_pyresult()?;
        let mut database = self.database.lock();
        let database = database.as_mut().ok_or_else(connection_closed)?;
        database.process_workers.push(worker);
        Ok(())
    }

    // ── Pipeline lifecycle ──

    /// Start the streaming pipeline.
    fn start(&self, py: Python<'_>) -> PyResult<()> {
        let db = self.db()?;
        block_on(py, db.start()).into_pyresult()
    }

    /// Stop the streaming pipeline. `start()` runs it again.
    fn stop(&self, py: Python<'_>) -> PyResult<()> {
        let db = self.db()?;
        block_on(py, db.stop_pipeline()).into_pyresult()
    }

    /// Drain in-flight events and stop the pipeline for good.
    fn shutdown(&self, py: Python<'_>) -> PyResult<()> {
        let (db, process_workers) = {
            let mut database = self.database.lock();
            let database = database.as_mut().ok_or_else(connection_closed)?;
            (
                Arc::clone(&database.db),
                std::mem::take(&mut database.process_workers),
            )
        };
        block_on(py, process_function::shut_down(&db, process_workers)).into_pyresult()
    }

    /// Shut the pipeline down and close the connection. Safe to call more than once.
    fn close(&self, py: Python<'_>) -> PyResult<()> {
        let Some(database) = self.database.lock().take() else {
            return Ok(());
        };
        block_on(py, database.shutdown()).into_pyresult()
    }

    /// Whether the connection is closed.
    #[getter]
    fn is_closed(&self) -> bool {
        self.database.lock().is_none()
    }

    /// Why the pipeline last faulted; `None` after a clean start.
    #[getter]
    fn last_fault(&self, py: Python<'_>) -> PyResult<Option<String>> {
        self.with_db(py, LaminarDB::last_fault)
    }

    // ── Checkpoints ──

    /// Take a checkpoint now. `timeout_ms` can only shorten the configured checkpoint timeout.
    #[pyo3(signature = (timeout_ms = None))]
    fn checkpoint(&self, py: Python<'_>, timeout_ms: Option<u64>) -> PyResult<PyCheckpointResult> {
        let db = self.db()?;
        let checkpoint = block_on(py, async {
            match timeout_ms {
                Some(ms) => db.checkpoint_with_timeout(Duration::from_millis(ms)).await,
                None => db.checkpoint().await,
            }
        });
        PyCheckpointResult::from_core(checkpoint.into_pyresult()?)
    }

    /// Whether checkpointing is enabled for this connection.
    #[getter]
    fn is_checkpoint_enabled(&self, py: Python<'_>) -> PyResult<bool> {
        self.with_db(py, LaminarDB::is_checkpoint_enabled)
    }

    /// Checkpoint performance statistics, or `None` before a checkpointed pipeline starts.
    fn checkpoint_stats(&self, py: Python<'_>) -> PyResult<Option<PyCheckpointStats>> {
        let db = self.db()?;
        let stats = block_on(py, db.checkpoint_stats());
        Ok(stats.map(PyCheckpointStats::from_core))
    }

    // ── Topology changes of a checkpointed database ──

    /// Apply a script of `CREATE` and `DROP` statements, keeping the state of every object the
    /// script leaves alone. A running pipeline is stopped, migrated and started again.
    fn migrate_topology(&self, py: Python<'_>, sql: &str) -> PyResult<PyTopologyMigrationReceipt> {
        let db = self.db()?;
        block_on(py, db.migrate_topology(sql))
            .into_pyresult()
            .map(PyTopologyMigrationReceipt::from_core)
    }

    /// Migrate the database to exactly the topology `definitions` creates.
    fn declare_topology(
        &self,
        py: Python<'_>,
        definitions: &str,
    ) -> PyResult<PyTopologyDeclaration> {
        let db = self.db()?;
        block_on(py, db.declare_topology(definitions))
            .into_pyresult()
            .map(PyTopologyDeclaration::from_core)
    }

    /// Undo the latest topology migration of a stopped pipeline, before the migrated pipeline has
    /// committed a checkpoint.
    fn abandon_topology_migration(&self, py: Python<'_>) -> PyResult<()> {
        let db = self.db()?;
        block_on(py, db.abandon_topology_migration()).into_pyresult()
    }

    // ── Pipeline state and metrics ──

    /// Get the pipeline topology graph.
    fn topology(&self, py: Python<'_>) -> PyResult<PyPipelineTopology> {
        self.with_db(py, |db| {
            PyPipelineTopology::from_core(db.pipeline_topology())
        })
    }

    /// Get the pipeline state as a string.
    #[getter]
    fn pipeline_state(&self, py: Python<'_>) -> PyResult<&'static str> {
        self.with_db(py, LaminarDB::pipeline_state)
    }

    /// Get the global pipeline watermark.
    #[getter]
    fn pipeline_watermark(&self, py: Python<'_>) -> PyResult<i64> {
        self.with_db(py, LaminarDB::pipeline_watermark)
    }

    /// Get total events processed across all sources.
    #[getter]
    fn total_events_processed(&self, py: Python<'_>) -> PyResult<u64> {
        self.with_db(py, LaminarDB::total_events_processed)
    }

    /// Get the number of registered sources.
    #[getter]
    fn source_count(&self, py: Python<'_>) -> PyResult<usize> {
        self.with_db(py, LaminarDB::source_count)
    }

    /// Get the number of registered sinks.
    #[getter]
    fn sink_count(&self, py: Python<'_>) -> PyResult<usize> {
        self.with_db(py, LaminarDB::sink_count)
    }

    /// Get the number of active queries.
    #[getter]
    fn active_query_count(&self, py: Python<'_>) -> PyResult<usize> {
        self.with_db(py, LaminarDB::active_query_count)
    }

    /// Get pipeline-wide metrics snapshot.
    fn metrics(&self, py: Python<'_>) -> PyResult<PyPipelineMetrics> {
        self.with_db(py, |db| PyPipelineMetrics::from_core(db.metrics()))
    }

    /// Get metrics for a specific source, or None if not found.
    fn source_metrics(&self, py: Python<'_>, name: &str) -> PyResult<Option<PySourceMetrics>> {
        self.with_db(py, |db| {
            db.source_metrics(name).map(PySourceMetrics::from_core)
        })
    }

    /// Get metrics for all sources.
    fn all_source_metrics(&self, py: Python<'_>) -> PyResult<Vec<PySourceMetrics>> {
        self.with_db(py, |db| {
            db.all_source_metrics()
                .into_iter()
                .map(PySourceMetrics::from_core)
                .collect()
        })
    }

    /// Get metrics for a specific stream, or None if not found.
    fn stream_metrics(&self, py: Python<'_>, name: &str) -> PyResult<Option<PyStreamMetrics>> {
        self.with_db(py, |db| {
            db.stream_metrics(name).map(PyStreamMetrics::from_core)
        })
    }

    /// Get metrics for all streams.
    fn all_stream_metrics(&self, py: Python<'_>) -> PyResult<Vec<PyStreamMetrics>> {
        self.with_db(py, |db| {
            db.all_stream_metrics()
                .into_iter()
                .map(PyStreamMetrics::from_core)
                .collect()
        })
    }

    /// Get statistics for a table/source as a dict.
    fn stats<'py>(&self, py: Python<'py>, table: &str) -> PyResult<Bound<'py, PyDict>> {
        let metrics = self.with_db(py, |db| db.source_metrics(table))?;
        let stats = PyDict::new(py);
        stats.set_item("name", table)?;
        stats.set_item(
            "total_events",
            metrics.as_ref().map(|metrics| metrics.total_events),
        )?;
        if let Some(metrics) = metrics {
            stats.set_item("pending", metrics.pending)?;
            stats.set_item("capacity", metrics.capacity)?;
            stats.set_item("is_backpressured", metrics.is_backpressured)?;
            stats.set_item("watermark", metrics.watermark)?;
            stats.set_item("utilization", metrics.utilization)?;
        }
        Ok(stats)
    }

    fn __repr__(&self) -> &'static str {
        if self.is_closed() {
            "Connection(closed)"
        } else {
            "Connection(open)"
        }
    }

    fn __enter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __exit__(
        &self,
        py: Python<'_>,
        _exc_type: &Bound<'_, PyAny>,
        _exc_val: &Bound<'_, PyAny>,
        _exc_tb: &Bound<'_, PyAny>,
    ) -> PyResult<bool> {
        self.close(py)?;
        Ok(false)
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
        let database = self.database.lock().take();
        future_into_py(py, async move {
            if let Some(database) = database {
                database.shutdown().await.into_pyresult()?;
            }
            Ok(false)
        })
    }
}

impl Drop for PyConnection {
    /// Shut down a connection that was never closed. Without this the core keeps the checkpoint
    /// directory locked until the process exits.
    fn drop(&mut self) {
        let Some(database) = self.database.get_mut().take() else {
            return;
        };
        Python::try_attach(|py| {
            if let Err(error) = block_on(py, database.shutdown()).into_pyresult() {
                error.write_unraisable(py, None);
            }
        });
    }
}

impl PyConnection {
    pub fn open(py: Python<'_>, config: Option<&PyLaminarConfig>) -> PyResult<Self> {
        let builder = match config {
            Some(config) => config.to_builder()?,
            None => LaminarDB::builder(),
        };
        let db = block_on(py, builder.build()).into_pyresult()?;
        if config.is_some_and(PyLaminarConfig::is_supervised) {
            db.enable_supervision();
        }
        Ok(Self {
            database: Mutex::new(Some(OpenDatabase {
                db,
                process_workers: Vec::new(),
            })),
        })
    }

    fn db(&self) -> PyResult<Arc<LaminarDB>> {
        let database = self.database.lock();
        let database = database.as_ref().ok_or_else(connection_closed)?;
        Ok(Arc::clone(&database.db))
    }

    /// Run a core call that does not wait.
    fn with_db<T: Send>(
        &self,
        py: Python<'_>,
        call: impl FnOnce(&LaminarDB) -> T + Send,
    ) -> PyResult<T> {
        let db = self.db()?;
        Ok(py.detach(|| call(&db)))
    }

    fn source(&self, py: Python<'_>, name: &str) -> PyResult<UntypedSourceHandle> {
        self.with_db(py, |db| db.source_untyped(name))?
            .into_pyresult()
    }

    fn start_query(&self, py: Python<'_>, sql: &str) -> PyResult<RunningQuery> {
        let db = self.db()?;
        block_on(py, RunningQuery::start(&db, sql))
    }

    fn open_subscription(
        slf: &Bound<'_, Self>,
        name: &str,
        filter: Option<&str>,
        start: SubscribeStart,
    ) -> PyResult<StreamReader> {
        let db = slf.get().db()?;
        let portal =
            block_on(slf.py(), db.open_subscription(name, filter, start)).into_pyresult()?;
        Ok(StreamReader::new(portal, slf.clone().unbind()))
    }
}

async fn run_query(db: &LaminarDB, sql: &str) -> PyResult<QueryResult> {
    let result = db.execute(sql).await.into_pyresult()?;
    ExecuteResult::from_core(result)
        .await?
        .to_query_result()
        .ok_or_else(|| query_error(format!("Expected query result, got DDL/DML: {sql}")))
}

fn stream_sql(db: &LaminarDB, name: &str) -> Option<String> {
    db.streams()
        .into_iter()
        .find(|stream| stream.name == name)
        .and_then(|stream| stream.sql)
}

fn quote_identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn subscribe_start(
    as_of_epoch: Option<u64>,
    after_sequence: Option<u64>,
) -> PyResult<SubscribeStart> {
    match (as_of_epoch, after_sequence) {
        (None, None) => Ok(SubscribeStart::Tail),
        (Some(epoch), None) => Ok(SubscribeStart::AsOfEpoch(epoch)),
        (None, Some(sequence)) => Ok(SubscribeStart::AfterSequence(sequence)),
        (Some(_), Some(_)) => Err(PyValueError::new_err(
            "as_of_epoch and after_sequence are mutually exclusive",
        )),
    }
}

fn arrow_type_to_sql(data_type: &arrow_schema::DataType) -> PyResult<&'static str> {
    use arrow_schema::DataType;
    match data_type {
        DataType::Int8 => Ok("TINYINT"),
        DataType::Int16 => Ok("SMALLINT"),
        DataType::Int32 => Ok("INT"),
        DataType::Int64 => Ok("BIGINT"),
        DataType::UInt8 => Ok("TINYINT UNSIGNED"),
        DataType::UInt16 => Ok("SMALLINT UNSIGNED"),
        DataType::UInt32 => Ok("INT UNSIGNED"),
        DataType::UInt64 => Ok("BIGINT UNSIGNED"),
        DataType::Float32 => Ok("FLOAT"),
        DataType::Float64 => Ok("DOUBLE"),
        DataType::Boolean => Ok("BOOLEAN"),
        DataType::Utf8 | DataType::LargeUtf8 => Ok("VARCHAR"),
        DataType::Binary | DataType::LargeBinary => Ok("BLOB"),
        DataType::Date32 | DataType::Date64 => Ok("DATE"),
        DataType::Timestamp(_, _) => Ok("TIMESTAMP"),
        DataType::Decimal128(_, _) | DataType::Decimal256(_, _) => Ok("DECIMAL"),
        DataType::Duration(_) | DataType::Interval(_) => Ok("BIGINT"),
        other => Err(invalid_schema(format!(
            "Unsupported Arrow type for DDL: {other:?}"
        ))),
    }
}
