//! Database configuration classes.

use std::collections::HashMap;
use std::time::Duration;

use laminar_core::streaming::StreamCheckpointConfig;
use laminar_db::{DeliveryGuarantee, LaminarDbBuilder, Profile, RestartPolicy};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::ai::PyAiConfig;

/// How often a failed pipeline restarts from its last checkpoint before it stays faulted.
#[pyclass(name = "RestartPolicy", frozen, get_all, from_py_object)]
#[derive(Clone)]
pub struct PyRestartPolicy {
    max_restarts: usize,
    window_ms: u64,
    initial_backoff_ms: u64,
    max_backoff_ms: u64,
}

#[pymethods]
impl PyRestartPolicy {
    #[new]
    #[pyo3(signature = (*, max_restarts=5, window_ms=60_000, initial_backoff_ms=500, max_backoff_ms=30_000))]
    fn new(
        max_restarts: usize,
        window_ms: u64,
        initial_backoff_ms: u64,
        max_backoff_ms: u64,
    ) -> Self {
        Self {
            max_restarts,
            window_ms,
            initial_backoff_ms,
            max_backoff_ms,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "RestartPolicy(max_restarts={}, window_ms={}, initial_backoff_ms={}, max_backoff_ms={})",
            self.max_restarts, self.window_ms, self.initial_backoff_ms, self.max_backoff_ms
        )
    }
}

impl PyRestartPolicy {
    fn to_core(&self) -> RestartPolicy {
        RestartPolicy {
            max_restarts: self.max_restarts,
            window: Duration::from_millis(self.window_ms),
            initial_backoff: Duration::from_millis(self.initial_backoff_ms),
            max_backoff: Duration::from_millis(self.max_backoff_ms),
        }
    }
}

/// Configuration for a LaminarDB connection. An option left at `None` keeps the core's default.
///
/// Example:
///     config = laminardb.LaminarConfig(storage_dir="data", checkpoint_interval_ms=10_000)
///     conn = laminardb.open("mydb", config=config)
#[pyclass(name = "LaminarConfig", frozen)]
pub struct PyLaminarConfig {
    #[pyo3(get)]
    buffer_size: usize,
    #[pyo3(get)]
    storage_dir: Option<String>,
    #[pyo3(get)]
    checkpoint_interval_ms: Option<u64>,
    #[pyo3(get)]
    manual_checkpoints: bool,
    #[pyo3(get)]
    checkpoint_timeout_ms: Option<u64>,
    #[pyo3(get)]
    recent_read_interval_ms: Option<u64>,
    #[pyo3(get)]
    object_store_url: Option<String>,
    object_store_options: HashMap<String, String>,
    delivery_guarantee: Option<DeliveryGuarantee>,
    #[pyo3(get)]
    restart_policy: Option<PyRestartPolicy>,
    #[pyo3(get)]
    source_idle_timeout_ms: Option<u64>,
    #[pyo3(get)]
    event_time_max_future_skew_ms: Option<u64>,
    #[pyo3(get)]
    temporal_join_idle_history_retention_ms: Option<u64>,
    #[pyo3(get)]
    push_source_max_bytes: Option<usize>,
    #[pyo3(get)]
    source_queue_max_bytes: Option<usize>,
    #[pyo3(get)]
    datafusion_memory_limit_bytes: Option<usize>,
    #[pyo3(get)]
    managed_state_max_bytes: Option<usize>,
    #[pyo3(get)]
    materialized_view_max_rows: Option<usize>,
    #[pyo3(get)]
    materialized_view_max_bytes: Option<usize>,
    #[pyo3(get)]
    reference_table_max_rows: Option<usize>,
    #[pyo3(get)]
    reference_table_max_bytes: Option<usize>,
    config_vars: HashMap<String, String>,
    ai: Option<PyAiConfig>,
}

#[pymethods]
impl PyLaminarConfig {
    #[new]
    #[pyo3(signature = (
        *,
        buffer_size=65536,
        storage_dir=None,
        checkpoint_interval_ms=None,
        manual_checkpoints=false,
        checkpoint_timeout_ms=None,
        recent_read_interval_ms=None,
        object_store_url=None,
        object_store_options=HashMap::new(),
        delivery_guarantee=None,
        restart_policy=None,
        source_idle_timeout_ms=None,
        event_time_max_future_skew_ms=None,
        temporal_join_idle_history_retention_ms=None,
        push_source_max_bytes=None,
        source_queue_max_bytes=None,
        datafusion_memory_limit_bytes=None,
        managed_state_max_bytes=None,
        materialized_view_max_rows=None,
        materialized_view_max_bytes=None,
        reference_table_max_rows=None,
        reference_table_max_bytes=None,
        config_vars=HashMap::new(),
        ai=None,
    ))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        buffer_size: usize,
        storage_dir: Option<String>,
        checkpoint_interval_ms: Option<u64>,
        manual_checkpoints: bool,
        checkpoint_timeout_ms: Option<u64>,
        recent_read_interval_ms: Option<u64>,
        object_store_url: Option<String>,
        object_store_options: HashMap<String, String>,
        delivery_guarantee: Option<&str>,
        restart_policy: Option<PyRestartPolicy>,
        source_idle_timeout_ms: Option<u64>,
        event_time_max_future_skew_ms: Option<u64>,
        temporal_join_idle_history_retention_ms: Option<u64>,
        push_source_max_bytes: Option<usize>,
        source_queue_max_bytes: Option<usize>,
        datafusion_memory_limit_bytes: Option<usize>,
        managed_state_max_bytes: Option<usize>,
        materialized_view_max_rows: Option<usize>,
        materialized_view_max_bytes: Option<usize>,
        reference_table_max_rows: Option<usize>,
        reference_table_max_bytes: Option<usize>,
        config_vars: HashMap<String, String>,
        ai: Option<PyAiConfig>,
    ) -> PyResult<Self> {
        if manual_checkpoints && checkpoint_interval_ms.is_some() {
            return Err(PyValueError::new_err(
                "manual_checkpoints and checkpoint_interval_ms are mutually exclusive",
            ));
        }
        let delivery_guarantee = delivery_guarantee
            .map(str::parse)
            .transpose()
            .map_err(PyValueError::new_err)?;
        let config = Self {
            buffer_size,
            storage_dir,
            checkpoint_interval_ms,
            manual_checkpoints,
            checkpoint_timeout_ms,
            recent_read_interval_ms,
            object_store_url,
            object_store_options,
            delivery_guarantee,
            restart_policy,
            source_idle_timeout_ms,
            event_time_max_future_skew_ms,
            temporal_join_idle_history_retention_ms,
            push_source_max_bytes,
            source_queue_max_bytes,
            datafusion_memory_limit_bytes,
            managed_state_max_bytes,
            materialized_view_max_rows,
            materialized_view_max_bytes,
            reference_table_max_rows,
            reference_table_max_bytes,
            config_vars,
            ai,
        };
        if !config.is_checkpointing()
            && (checkpoint_timeout_ms.is_some()
                || recent_read_interval_ms.is_some()
                || config.object_store_url.is_some())
        {
            return Err(PyValueError::new_err(
                "checkpoint options need checkpoint_interval_ms or manual_checkpoints",
            ));
        }
        Ok(config)
    }

    #[getter]
    fn delivery_guarantee(&self) -> Option<String> {
        self.delivery_guarantee
            .map(|guarantee| guarantee.to_string())
    }

    /// Omits the options that can hold credentials.
    fn __repr__(&self) -> String {
        format!(
            "LaminarConfig(buffer_size={}, storage_dir={:?}, checkpoint_interval_ms={:?})",
            self.buffer_size, self.storage_dir, self.checkpoint_interval_ms
        )
    }
}

impl PyLaminarConfig {
    /// Whether a failed pipeline restarts itself.
    pub fn is_supervised(&self) -> bool {
        self.restart_policy.is_some()
    }

    fn is_checkpointing(&self) -> bool {
        self.manual_checkpoints || self.checkpoint_interval_ms.is_some()
    }

    pub fn to_builder(&self) -> PyResult<LaminarDbBuilder> {
        // Every other profile replaces a buffer size that equals the core's default.
        let mut builder = LaminarDbBuilder::new()
            .profile(Profile::BareMetal)
            .buffer_size(self.buffer_size)
            .object_store_options(self.object_store_options.clone());
        if let Some(dir) = &self.storage_dir {
            builder = builder.storage_dir(dir);
        }
        if self.is_checkpointing() {
            builder = builder.checkpoint(StreamCheckpointConfig {
                interval_ms: self.checkpoint_interval_ms,
                timeout_ms: self.checkpoint_timeout_ms,
                recent_read_interval_ms: self.recent_read_interval_ms,
                ..StreamCheckpointConfig::default()
            });
        }
        if let Some(url) = &self.object_store_url {
            builder = builder.object_store_url(url);
        }
        if let Some(guarantee) = self.delivery_guarantee {
            builder = builder.delivery_guarantee(guarantee);
        }
        if let Some(policy) = &self.restart_policy {
            builder = builder.restart_policy(policy.to_core());
        }
        if let Some(ms) = self.source_idle_timeout_ms {
            builder = builder.source_idle_timeout(Duration::from_millis(ms));
        }
        if let Some(ms) = self.event_time_max_future_skew_ms {
            builder = builder.event_time_max_future_skew(Duration::from_millis(ms));
        }
        if let Some(ms) = self.temporal_join_idle_history_retention_ms {
            builder = builder.temporal_join_idle_history_retention(Duration::from_millis(ms));
        }
        if let Some(bytes) = self.push_source_max_bytes {
            builder = builder.push_source_max_bytes(bytes);
        }
        if let Some(bytes) = self.source_queue_max_bytes {
            builder = builder.source_queue_max_bytes(bytes);
        }
        if let Some(bytes) = self.datafusion_memory_limit_bytes {
            builder = builder.datafusion_memory_limit_bytes(bytes);
        }
        if let Some(bytes) = self.managed_state_max_bytes {
            builder = builder.pipeline_max_managed_state_bytes(bytes);
        }
        if let Some(rows) = self.materialized_view_max_rows {
            builder = builder.materialized_view_max_rows(rows);
        }
        if let Some(bytes) = self.materialized_view_max_bytes {
            builder = builder.materialized_view_max_bytes(bytes);
        }
        if let Some(rows) = self.reference_table_max_rows {
            builder = builder.reference_table_max_rows(rows);
        }
        if let Some(bytes) = self.reference_table_max_bytes {
            builder = builder.reference_table_max_bytes(bytes);
        }
        for (name, value) in &self.config_vars {
            builder = builder.config_var(name, value);
        }
        if let Some(ai) = &self.ai {
            builder = builder.ai(ai.build_runtime()?);
        }
        Ok(builder)
    }
}
