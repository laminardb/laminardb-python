//! `QueryResult` class providing zero-copy exports to multiple formats.

use arrow_array::RecordBatch;
use arrow_schema::SchemaRef;
use pyo3::prelude::*;
use pyo3::types::{PyList, PyTuple};
use pyo3_arrow::PyTable;

use crate::conversion;

/// The result of a SQL query.
#[pyclass(name = "QueryResult", frozen, subclass, skip_from_py_object)]
#[derive(Clone)]
pub struct QueryResult {
    batches: Vec<RecordBatch>,
    schema: SchemaRef,
    // A named-subscription batch retains its shared-log charge until all
    // Python-visible clones of the result have been released.
    _subscription_lease: Option<laminar_db::subscription::SubscriptionFrameLease>,
}

#[pymethods]
impl QueryResult {
    /// Number of rows in the result.
    #[getter]
    pub fn num_rows(&self) -> usize {
        self.batches.iter().map(|b| b.num_rows()).sum()
    }

    /// Number of columns in the result.
    #[getter]
    fn num_columns(&self) -> usize {
        self.schema.fields().len()
    }

    /// The schema as a PyArrow Schema.
    #[getter]
    fn schema(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        conversion::schema_to_pyarrow(py, &self.schema)
    }

    /// Number of batches in the result.
    #[getter]
    fn num_batches(&self) -> usize {
        self.batches.len()
    }

    /// Column names.
    #[getter]
    fn columns(&self) -> Vec<String> {
        self.schema
            .fields()
            .iter()
            .map(|f| f.name().clone())
            .collect()
    }

    /// Convert to a PyArrow Table.
    pub fn to_arrow<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        conversion::batches_to_pyarrow(py, &self.batches, &self.schema)
    }

    /// Convert to a Pandas DataFrame.
    fn to_pandas<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        conversion::batches_to_pandas(py, &self.batches, &self.schema)
    }

    /// Convert to a Polars DataFrame.
    fn to_polars<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        conversion::batches_to_polars(py, &self.batches, &self.schema)
    }

    /// Convert to a list of Python dicts.
    fn to_dicts<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        conversion::batches_to_dicts(py, &self.batches, &self.schema)
    }

    /// Auto-detect best available library and convert.
    fn to_df<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        conversion::batches_to_best_df(py, &self.batches, &self.schema)
    }

    /// Arrow PyCapsule C Stream interface for zero-copy export.
    #[pyo3(signature = (requested_schema = None))]
    fn __arrow_c_stream__<'py>(
        &self,
        py: Python<'py>,
        requested_schema: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py_table = PyTable::try_new(self.batches.clone(), self.schema.clone())?;
        let table_obj = py_table.into_pyobject(py)?.into_any();
        match requested_schema {
            Some(schema) => table_obj.call_method1("__arrow_c_stream__", (schema,)),
            None => table_obj.call_method0("__arrow_c_stream__"),
        }
    }

    // ── DuckDB-style aliases ──

    /// Convert to a Pandas DataFrame (DuckDB-style alias for `to_pandas()`).
    fn df<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.to_pandas(py)
    }

    /// Convert to a Polars DataFrame (DuckDB-style alias).
    ///
    /// If `lazy=True`, wraps the result in a Polars `LazyFrame`.
    #[pyo3(signature = (*, lazy = false))]
    fn pl<'py>(&self, py: Python<'py>, lazy: bool) -> PyResult<Bound<'py, PyAny>> {
        let df = self.to_polars(py)?;
        if lazy {
            df.call_method0("lazy")
        } else {
            Ok(df)
        }
    }

    /// Convert to a PyArrow Table (DuckDB-style alias for `to_arrow()`).
    fn arrow<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.to_arrow(py)
    }

    /// Fetch all rows as a list of tuples.
    fn fetchall<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.batches_to_tuples(py, &self.batches)
    }

    /// Fetch the first row as a tuple, or None if empty.
    fn fetchone<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        if self.num_rows() == 0 {
            return Ok(py.None().into_bound(py));
        }
        // Slice only the first row from the first non-empty batch.
        for batch in &self.batches {
            if batch.num_rows() > 0 {
                let sliced = vec![batch.slice(0, 1)];
                let rows = self.batches_to_tuples(py, &sliced)?;
                return rows.get_item(0);
            }
        }
        Ok(py.None().into_bound(py))
    }

    /// Fetch up to `size` rows as a list of tuples.
    #[pyo3(signature = (size = 1))]
    fn fetchmany<'py>(&self, py: Python<'py>, size: usize) -> PyResult<Bound<'py, PyAny>> {
        if size == 0 {
            return Ok(PyList::empty(py).into_any());
        }
        // Collect only `size` rows worth of sliced batches.
        let mut remaining = size;
        let mut sliced = Vec::new();
        for batch in &self.batches {
            if remaining == 0 {
                break;
            }
            let take = std::cmp::min(remaining, batch.num_rows());
            if take > 0 {
                sliced.push(batch.slice(0, take));
                remaining -= take;
            }
        }
        self.batches_to_tuples(py, &sliced)
    }

    /// Print a preview of the result (up to `max_rows` rows).
    #[pyo3(signature = (max_rows = 20))]
    fn show<'py>(&self, py: Python<'py>, max_rows: usize) -> PyResult<()> {
        let table = self.to_arrow(py)?;
        let sliced = table.call_method1("slice", (0, max_rows))?;
        let df = sliced.call_method0("to_pandas")?;
        let text = df.call_method0("to_string")?;
        let builtins = py.import("builtins")?;
        builtins.call_method1("print", (text,))?;
        Ok(())
    }

    /// HTML representation for Jupyter notebooks.
    fn _repr_html_<'py>(&self, py: Python<'py>) -> PyResult<String> {
        match self.to_pandas(py) {
            Ok(df) => {
                let html = df.call_method0("_repr_html_")?;
                html.extract::<String>()
            }
            Err(_) => Ok(format!("<pre>{}</pre>", self.__repr__())),
        }
    }

    /// Number of rows (enables `len(result)`).
    fn __len__(&self) -> usize {
        self.num_rows()
    }

    /// Iterate over rows as tuples (enables `for row in result`).
    fn __iter__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let rows = self.fetchall(py)?;
        rows.call_method0("__iter__")
    }

    fn __repr__(&self) -> String {
        format!(
            "QueryResult(rows={}, columns={})",
            self.num_rows(),
            self.num_columns()
        )
    }
}

impl QueryResult {
    /// Convert a slice of RecordBatches to a Python list of tuples.
    fn batches_to_tuples<'py>(
        &self,
        py: Python<'py>,
        batches: &[RecordBatch],
    ) -> PyResult<Bound<'py, PyAny>> {
        let columns = conversion::batches_to_pyarrow(py, batches, &self.schema)?
            .getattr("columns")?
            .try_iter()?
            .map(|column| column?.call_method0("to_pylist"))
            .collect::<PyResult<Vec<_>>>()?;
        let rows = py
            .import("builtins")?
            .getattr("zip")?
            .call1(PyTuple::new(py, columns)?)?;
        py.get_type::<PyList>().call1((rows,))
    }

    /// Create from pre-collected batches and schema.
    pub fn new(batches: Vec<RecordBatch>, schema: SchemaRef) -> Self {
        Self {
            batches,
            schema,
            _subscription_lease: None,
        }
    }

    /// Create from a single RecordBatch (used by stream iterator).
    pub fn from_batch(batch: RecordBatch) -> Self {
        let schema = batch.schema();
        Self::new(vec![batch], schema)
    }

    /// Create from a named-subscription batch and retain its shared-log lease.
    pub fn from_subscription_batch(
        batch: RecordBatch,
        lease: laminar_db::subscription::SubscriptionFrameLease,
    ) -> Self {
        Self {
            _subscription_lease: Some(lease),
            ..Self::from_batch(batch)
        }
    }
}

/// A query over materialized views, read at one committed checkpoint.
#[pyclass(name = "CommittedQueryResult", extends = QueryResult, frozen, get_all)]
pub struct CommittedQueryResult {
    /// Epoch of the checkpoint.
    epoch: u64,
    checkpoint_id: u64,
    /// When the checkpoint was taken, in Unix milliseconds.
    taken_at_ms: u64,
}

#[pymethods]
impl CommittedQueryResult {
    fn __repr__(slf: PyRef<'_, Self>) -> String {
        let rows: &QueryResult = slf.as_super();
        format!(
            "CommittedQueryResult(rows={}, columns={}, epoch={})",
            rows.num_rows(),
            rows.num_columns(),
            slf.epoch
        )
    }
}

impl CommittedQueryResult {
    pub fn from_core(py: Python<'_>, query: laminar_db::CommittedQuery) -> PyResult<Py<Self>> {
        let checkpoint = Self {
            epoch: query.epoch,
            checkpoint_id: query.checkpoint_id,
            taken_at_ms: query.taken_at_ms,
        };
        let rows = QueryResult::new(query.batches, query.schema);
        Py::new(py, (checkpoint, rows))
    }
}
