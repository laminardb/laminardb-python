//! Checkpoint outcome and statistics classes.

use laminar_db::{CheckpointResult, CheckpointStats};
use pyo3::prelude::*;

use crate::error::checkpoint_error;

/// A committed checkpoint.
#[pyclass(name = "CheckpointResult", frozen, get_all)]
pub struct PyCheckpointResult {
    checkpoint_id: u64,
    epoch: u64,
    duration_ms: u64,
    /// Why the pipeline could not continue cleanly after the checkpoint committed, if it could not.
    continuation_error: Option<String>,
}

#[pymethods]
impl PyCheckpointResult {
    fn __bool__(&self) -> bool {
        true
    }

    fn __int__(&self) -> u64 {
        self.checkpoint_id
    }

    fn __repr__(&self) -> String {
        format!(
            "CheckpointResult(checkpoint_id={}, epoch={})",
            self.checkpoint_id, self.epoch
        )
    }
}

impl PyCheckpointResult {
    pub fn from_core(checkpoint: CheckpointResult) -> PyResult<Self> {
        if !checkpoint.success {
            return Err(checkpoint_error(checkpoint.error.unwrap_or_else(|| {
                format!("checkpoint {} did not commit", checkpoint.checkpoint_id)
            })));
        }
        Ok(Self {
            checkpoint_id: checkpoint.checkpoint_id,
            epoch: checkpoint.epoch,
            duration_ms: duration_ms(checkpoint.duration),
            continuation_error: checkpoint.error,
        })
    }
}

/// Checkpoint performance of the running pipeline.
#[pyclass(name = "CheckpointStats", frozen, get_all)]
pub struct PyCheckpointStats {
    completed: u64,
    failed: u64,
    last_duration_ms: Option<u64>,
    duration_p50_ms: u64,
    duration_p95_ms: u64,
    duration_p99_ms: u64,
    total_bytes_written: u64,
    /// `"Idle"`, `"PreCommitting"`, `"Persisting"` or `"Deciding"`.
    current_phase: String,
    current_epoch: u64,
}

#[pymethods]
impl PyCheckpointStats {
    fn __repr__(&self) -> String {
        format!(
            "CheckpointStats(completed={}, failed={}, current_epoch={})",
            self.completed, self.failed, self.current_epoch
        )
    }
}

impl PyCheckpointStats {
    pub fn from_core(stats: CheckpointStats) -> Self {
        Self {
            completed: stats.completed,
            failed: stats.failed,
            last_duration_ms: stats.last_duration.map(duration_ms),
            duration_p50_ms: stats.duration_p50_ms,
            duration_p95_ms: stats.duration_p95_ms,
            duration_p99_ms: stats.duration_p99_ms,
            total_bytes_written: stats.total_bytes_written,
            current_phase: stats.current_phase.to_string(),
            current_epoch: stats.current_epoch,
        }
    }
}

fn duration_ms(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}
