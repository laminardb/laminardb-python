//! Python workers of process functions.

use laminar_db::process_function::remote::{LocalPythonWorker, LocalPythonWorkerConfig};
use laminar_db::{DbError, LaminarDB};

/// Start a worker and register its function. A worker whose registration fails is stopped.
pub async fn start_worker(
    db: &LaminarDB,
    source: &str,
    output: &str,
    config: LocalPythonWorkerConfig,
) -> Result<LocalPythonWorker, DbError> {
    let worker = LocalPythonWorker::start(config).await?;
    let client = worker.client();
    let descriptor = client.descriptor().clone();
    let registered = db
        .register_remote_process_function(output, source, descriptor, client)
        .await;
    if let Err(error) = registered {
        // The registration error is the one to report.
        let _ = worker.shutdown().await;
        return Err(error);
    }
    Ok(worker)
}

/// Stop the pipeline, then the workers that it calls until it has stopped.
pub async fn shut_down(db: &LaminarDB, workers: Vec<LocalPythonWorker>) -> Result<(), DbError> {
    let mut outcome = db.shutdown().await;
    for worker in workers {
        // A worker that was given up fails the pipeline too, and only its own error says why.
        outcome = worker.shutdown().await.and(outcome);
    }
    outcome
}
