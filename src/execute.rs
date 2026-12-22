//! `ExecuteResult`: the outcome of `Connection.execute()`.

use pyo3::prelude::*;

use crate::query::QueryResult;
use crate::reader::RunningQuery;
use crate::topology::PyTopologyMigrationReceipt;

/// The result of a SQL statement. `int(result)` is its row count.
#[pyclass(name = "ExecuteResult", frozen)]
pub struct ExecuteResult {
    /// `"ddl"`, `"rows_affected"`, `"query"`, `"metadata"` or `"topology_migration"`.
    #[pyo3(get)]
    result_type: &'static str,
    /// Rows a statement changed or a query returned; 0 for other results.
    #[pyo3(get)]
    rows_affected: u64,
    /// The DDL statement type, such as `"CREATE SOURCE"`.
    #[pyo3(get)]
    ddl_type: Option<String>,
    #[pyo3(get)]
    ddl_object: Option<String>,
    /// The migration a DDL script made to a running checkpointed database.
    #[pyo3(get)]
    topology_migration: Option<PyTopologyMigrationReceipt>,
    query_result: Option<QueryResult>,
}

#[pymethods]
impl ExecuteResult {
    /// The rows of a query or metadata result, otherwise `None`.
    pub fn to_query_result(&self) -> Option<QueryResult> {
        self.query_result.clone()
    }

    fn __int__(&self) -> u64 {
        self.rows_affected
    }

    /// False only for a statement that changed no rows.
    fn __bool__(&self) -> bool {
        self.rows_affected > 0 || self.result_type != "rows_affected"
    }

    fn __repr__(&self) -> String {
        if let Some(result) = &self.query_result {
            return format!(
                "ExecuteResult({}, rows={})",
                self.result_type,
                result.num_rows()
            );
        }
        match (&self.ddl_type, &self.ddl_object) {
            (Some(statement), Some(object)) => format!("ExecuteResult(ddl, {statement} {object})"),
            _ if self.result_type == "rows_affected" => {
                format!("ExecuteResult(rows_affected={})", self.rows_affected)
            }
            _ => format!("ExecuteResult({})", self.result_type),
        }
    }
}

impl ExecuteResult {
    /// Read a query's rows to the end; every other result converts as it is.
    pub async fn from_core(result: laminar_db::ExecuteResult) -> PyResult<Self> {
        use laminar_db::ExecuteResult as Core;
        let empty = |result_type| Self {
            result_type,
            rows_affected: 0,
            ddl_type: None,
            ddl_object: None,
            topology_migration: None,
            query_result: None,
        };
        Ok(match result {
            Core::Ddl(info) => Self {
                ddl_type: Some(info.statement_type),
                ddl_object: Some(info.object_name),
                ..empty("ddl")
            },
            Core::RowsAffected(rows) => Self {
                rows_affected: rows,
                ..empty("rows_affected")
            },
            Core::Query(handle) => {
                let rows = RunningQuery::new(handle)?.read_all().await?;
                Self {
                    rows_affected: rows.num_rows() as u64,
                    query_result: Some(rows),
                    ..empty("query")
                }
            }
            Core::Metadata(batch) => Self {
                query_result: Some(QueryResult::from_batch(batch)),
                ..empty("metadata")
            },
            Core::TopologyMigration(receipt) => Self {
                topology_migration: Some(PyTopologyMigrationReceipt::from_core(*receipt)),
                ..empty("topology_migration")
            },
        })
    }
}
