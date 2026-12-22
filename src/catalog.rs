//! Classes describing catalog objects and connectors.

use pyo3::prelude::*;

use crate::conversion::schema_to_pyarrow;

/// Information about a registered source.
#[pyclass(name = "SourceInfo", frozen)]
pub struct PySourceInfo {
    #[pyo3(get)]
    name: String,
    schema: arrow_schema::SchemaRef,
    #[pyo3(get)]
    watermark_column: Option<String>,
}

#[pymethods]
impl PySourceInfo {
    #[getter]
    fn schema(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        schema_to_pyarrow(py, &self.schema)
    }

    fn __repr__(&self) -> String {
        format!(
            "SourceInfo(name='{}', columns={})",
            self.name,
            self.schema.fields().len()
        )
    }
}

impl PySourceInfo {
    pub fn from_core(info: laminar_db::SourceInfo) -> Self {
        Self {
            name: info.name,
            schema: info.schema,
            watermark_column: info.watermark_column,
        }
    }
}

/// Information about a registered sink.
#[pyclass(name = "SinkInfo", frozen, get_all)]
pub struct PySinkInfo {
    name: String,
}

#[pymethods]
impl PySinkInfo {
    fn __repr__(&self) -> String {
        format!("SinkInfo(name='{}')", self.name)
    }
}

impl PySinkInfo {
    pub fn from_core(info: laminar_db::SinkInfo) -> Self {
        Self { name: info.name }
    }
}

/// Information about a registered stream.
#[pyclass(name = "StreamInfo", frozen, get_all)]
pub struct PyStreamInfo {
    name: String,
    sql: Option<String>,
}

#[pymethods]
impl PyStreamInfo {
    fn __repr__(&self) -> String {
        format!("StreamInfo(name='{}')", self.name)
    }
}

impl PyStreamInfo {
    pub fn from_core(info: laminar_db::StreamInfo) -> Self {
        Self {
            name: info.name,
            sql: info.sql,
        }
    }
}

/// Information about a registered query.
#[pyclass(name = "QueryInfo", frozen, get_all)]
pub struct PyQueryInfo {
    id: u64,
    sql: String,
    active: bool,
}

#[pymethods]
impl PyQueryInfo {
    fn __repr__(&self) -> String {
        format!("QueryInfo(id={}, active={})", self.id, self.active)
    }
}

impl PyQueryInfo {
    pub fn from_core(info: laminar_db::QueryInfo) -> Self {
        Self {
            id: info.id,
            sql: info.sql,
            active: info.active,
        }
    }
}

/// Information about a materialized view.
#[pyclass(name = "MaterializedViewInfo", frozen, get_all)]
pub struct PyMaterializedViewInfo {
    name: String,
    sql: String,
    /// The view's lifecycle state, such as `"Running"`.
    state: String,
}

#[pymethods]
impl PyMaterializedViewInfo {
    fn __repr__(&self) -> String {
        format!(
            "MaterializedViewInfo(name='{}', state='{}')",
            self.name, self.state
        )
    }
}

impl PyMaterializedViewInfo {
    pub fn from_core(info: laminar_db::MaterializedViewInfo) -> Self {
        Self {
            name: info.name,
            sql: info.sql,
            state: info.state,
        }
    }
}

/// An option of a connector, set in the `WITH (...)` clause.
#[pyclass(name = "ConnectorOption", frozen, get_all, skip_from_py_object)]
#[derive(Clone)]
pub struct PyConnectorOption {
    key: String,
    description: String,
    required: bool,
    default: Option<String>,
}

#[pymethods]
impl PyConnectorOption {
    fn __repr__(&self) -> String {
        format!(
            "ConnectorOption(key='{}', required={})",
            self.key,
            if self.required { "True" } else { "False" }
        )
    }
}

/// A connector this build provides, as a source or as a sink.
#[pyclass(name = "ConnectorInfo", frozen, get_all)]
pub struct PyConnectorInfo {
    name: String,
    display_name: String,
    version: String,
    is_source: bool,
    is_sink: bool,
    options: Vec<PyConnectorOption>,
}

#[pymethods]
impl PyConnectorInfo {
    fn __repr__(&self) -> String {
        let direction = if self.is_source { "source" } else { "sink" };
        format!("ConnectorInfo(name='{}', {direction})", self.name)
    }
}

impl PyConnectorInfo {
    pub fn from_core(info: laminar_db::ConnectorInfo) -> Self {
        Self {
            name: info.name,
            display_name: info.display_name,
            version: info.version,
            is_source: info.is_source,
            is_sink: info.is_sink,
            options: info
                .config_keys
                .into_iter()
                .map(|option| PyConnectorOption {
                    key: option.key,
                    description: option.description,
                    required: option.required,
                    default: option.default,
                })
                .collect(),
        }
    }
}
