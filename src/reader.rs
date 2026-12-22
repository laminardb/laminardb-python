//! Reads one query or named-stream subscription for the Python threads and tasks that share it.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::FutureExt;
use laminar_db::subscription::SubscriptionPortal;
use laminar_db::{ExecuteResult, LaminarDB, QueryHandle, QueryRows};
use pyo3::prelude::*;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::error::IntoPyResult;
use crate::query::QueryResult;
use crate::stream_subscription::SubscriptionFrame;

/// A core source of items, read in order.
pub trait ItemSource: Send {
    type Item: Send;

    /// Wait for the next item; `None` after the last one. Dropping the wait loses no item.
    fn next_item(&mut self) -> impl Future<Output = PyResult<Option<Self::Item>>> + Send;
}

/// Reads an [`ItemSource`], one caller at a time. Cancelling never waits: it wakes the caller that
/// is waiting for an item.
pub struct Reader<S> {
    source: Mutex<Option<S>>,
    /// Cancelled once no item will follow: the source ended or failed, or the reader was cancelled.
    ended: CancellationToken,
    is_cancelled: AtomicBool,
}

impl<S: ItemSource> Reader<S> {
    pub fn new(source: S) -> Self {
        Self {
            source: Mutex::new(Some(source)),
            ended: CancellationToken::new(),
            is_cancelled: AtomicBool::new(false),
        }
    }

    /// Whether another item may follow.
    pub fn is_active(&self) -> bool {
        !self.ended.is_cancelled()
    }

    pub fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Acquire)
    }

    /// Wait for the next item; `None` once the reader has ended.
    pub async fn next(&self) -> PyResult<Option<S::Item>> {
        let item = tokio::select! {
            biased;
            () = self.ended.cancelled() => Ok(None),
            item = self.read() => item,
        };
        self.release_if_ended();
        item
    }

    /// The next item if one is ready and no other caller is waiting for it.
    pub fn try_next(&self) -> PyResult<Option<S::Item>> {
        if !self.is_active() {
            return Ok(None);
        }
        let item = self.read().now_or_never().unwrap_or(Ok(None));
        self.release_if_ended();
        item
    }

    /// End the reader. Idempotent.
    pub fn cancel(&self) {
        if self.is_active() {
            self.is_cancelled.store(true, Ordering::Release);
            self.ended.cancel();
        }
        self.release_if_ended();
    }

    async fn read(&self) -> PyResult<Option<S::Item>> {
        let mut source = self.source.lock().await;
        let item = match source.as_mut() {
            Some(source) => source.next_item().await,
            None => Ok(None),
        };
        if !matches!(item, Ok(Some(_))) {
            self.ended.cancel();
        }
        item
    }

    /// Drop the source of an ended reader. A caller still reading holds the lock; it releases the
    /// source itself once it stops.
    fn release_if_ended(&self) {
        if !self.is_active()
            && let Ok(mut source) = self.source.try_lock()
        {
            source.take();
        }
    }
}

/// A running query and its rows. Dropping it cancels the query.
pub struct RunningQuery {
    _handle: QueryHandle,
    rows: QueryRows,
}

impl RunningQuery {
    /// Run `sql`, which must be a query.
    pub async fn start(db: &LaminarDB, sql: &str) -> PyResult<Self> {
        db.execute(sql)
            .await
            .and_then(ExecuteResult::into_query)
            .into_pyresult()
            .and_then(Self::new)
    }

    pub fn new(mut handle: QueryHandle) -> PyResult<Self> {
        let rows = handle.subscribe_raw().into_pyresult()?;
        Ok(Self {
            _handle: handle,
            rows,
        })
    }

    /// Every remaining row.
    pub async fn read_all(self) -> PyResult<QueryResult> {
        let schema = self.rows.schema();
        let batches = self.rows.read_all().await.into_pyresult()?;
        Ok(QueryResult::new(batches, schema))
    }
}

impl ItemSource for RunningQuery {
    type Item = QueryResult;

    async fn next_item(&mut self) -> PyResult<Option<QueryResult>> {
        let batch = self.rows.next_batch().await.into_pyresult()?;
        Ok(batch.map(QueryResult::from_batch))
    }
}

impl ItemSource for SubscriptionPortal {
    type Item = SubscriptionFrame;

    async fn next_item(&mut self) -> PyResult<Option<SubscriptionFrame>> {
        self.next_frame()
            .await
            .map(SubscriptionFrame::from_core)
            .transpose()
    }
}
