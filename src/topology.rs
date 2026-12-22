//! Results of changing the topology of a checkpointed database.

use laminar_db::{
    ObjectChange, TopologyDeclaration, TopologyMigrationPhase, TopologyMigrationReceipt,
};
use pyo3::prelude::*;

/// An object of a topology migration and what the migration does with it.
#[pyclass(name = "MigratedObject", frozen, get_all, skip_from_py_object)]
#[derive(Clone)]
pub struct PyMigratedObject {
    name: String,
    /// `"source"`, `"sink"`, `"table"`, `"lookup table"`, `"stream"` or `"materialized view"`.
    kind: String,
    /// `"kept"`, `"added"` or `"removed"`.
    change: &'static str,
}

#[pymethods]
impl PyMigratedObject {
    fn __repr__(&self) -> String {
        format!(
            "MigratedObject(name='{}', kind='{}', change='{}')",
            self.name, self.kind, self.change
        )
    }
}

/// A topology migration recorded in a checkpointed database's catalog.
#[pyclass(
    name = "TopologyMigrationReceipt",
    frozen,
    get_all,
    skip_from_py_object
)]
#[derive(Clone)]
pub struct PyTopologyMigrationReceipt {
    /// Catalog version that records the migration.
    catalog_version: u64,
    /// Epoch of the checkpoint the migrated pipeline continues.
    parent_epoch: u64,
    /// Checkpoint the migrated pipeline continues.
    parent_checkpoint_id: u64,
    parent_pipeline_sha256: String,
    target_pipeline_sha256: String,
    /// `"active"` once the migrated pipeline runs; `"committed"` when the next start runs it.
    phase: &'static str,
    objects: Vec<PyMigratedObject>,
}

#[pymethods]
impl PyTopologyMigrationReceipt {
    fn __repr__(&self) -> String {
        format!(
            "TopologyMigrationReceipt(catalog_version={}, phase='{}', objects={})",
            self.catalog_version,
            self.phase,
            self.objects.len()
        )
    }
}

impl PyTopologyMigrationReceipt {
    pub fn from_core(receipt: TopologyMigrationReceipt) -> Self {
        Self {
            catalog_version: receipt.catalog_version,
            parent_epoch: receipt.parent_epoch,
            parent_checkpoint_id: receipt.parent_checkpoint_id,
            parent_pipeline_sha256: receipt.parent_pipeline_sha256,
            target_pipeline_sha256: receipt.target_pipeline_sha256,
            phase: match receipt.phase {
                TopologyMigrationPhase::Committed => "committed",
                TopologyMigrationPhase::Active => "active",
            },
            objects: receipt
                .objects
                .into_iter()
                .map(|object| PyMigratedObject {
                    name: object.name,
                    kind: object.kind.to_string(),
                    change: match object.change {
                        ObjectChange::Kept => "kept",
                        ObjectChange::Added => "added",
                        ObjectChange::Removed => "removed",
                    },
                })
                .collect(),
        }
    }
}

/// What `Connection.declare_topology()` did.
#[pyclass(name = "TopologyDeclaration", frozen, get_all)]
pub struct PyTopologyDeclaration {
    /// `"uncataloged"`, `"unchanged"` or `"migrated"`.
    status: &'static str,
    /// The migration, when `status` is `"migrated"`.
    receipt: Option<PyTopologyMigrationReceipt>,
}

#[pymethods]
impl PyTopologyDeclaration {
    fn __repr__(&self) -> String {
        format!("TopologyDeclaration(status='{}')", self.status)
    }
}

impl PyTopologyDeclaration {
    pub fn from_core(declaration: TopologyDeclaration) -> Self {
        let (status, receipt) = match declaration {
            TopologyDeclaration::Uncataloged => ("uncataloged", None),
            TopologyDeclaration::Unchanged => ("unchanged", None),
            TopologyDeclaration::Migrated(receipt) => (
                "migrated",
                Some(PyTopologyMigrationReceipt::from_core(*receipt)),
            ),
        };
        Self { status, receipt }
    }
}
