//! Where a worker runs: a child process on this computer, or a session on a GPU node.
//! Providers ask a [`Launcher`]; they never need to know which it chose.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{Update, WorkerError, WorkerProcess, WorkerSpec};

/// A started worker, local or remote, speaking the worker protocol.
#[async_trait]
pub trait Worker: Send {
    async fn request(
        &mut self,
        method: &str,
        params: Value,
        job_id: Option<Uuid>,
        cancel: &CancellationToken,
        on_update: &mut (dyn FnMut(Update) + Send),
    ) -> Result<Value, WorkerError>;

    fn is_alive(&mut self) -> bool;

    async fn shutdown(self: Box<Self>);
}

#[async_trait]
impl Worker for WorkerProcess {
    async fn request(
        &mut self,
        method: &str,
        params: Value,
        job_id: Option<Uuid>,
        cancel: &CancellationToken,
        on_update: &mut (dyn FnMut(Update) + Send),
    ) -> Result<Value, WorkerError> {
        WorkerProcess::request(self, method, params, job_id, cancel, on_update).await
    }

    fn is_alive(&mut self) -> bool {
        WorkerProcess::is_alive(self)
    }

    async fn shutdown(self: Box<Self>) {
        WorkerProcess::shutdown(*self).await;
    }
}

/// Where the next worker of a kind would start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    Here,
    /// On a GPU node; `Err` says why that node cannot run this kind.
    Node {
        name: String,
        ready: Result<(), String>,
    },
}

#[async_trait]
pub trait Launcher: Send + Sync {
    /// `kind` is the worker's [`WorkerSpec::name`].
    fn placement(&self, kind: &str) -> Placement;

    async fn launch(&self, spec: &WorkerSpec) -> Result<Box<dyn Worker>, WorkerError>;
}

/// Always starts a child process on this computer.
#[derive(Debug, Default)]
pub struct LocalLauncher;

#[async_trait]
impl Launcher for LocalLauncher {
    fn placement(&self, _kind: &str) -> Placement {
        Placement::Here
    }

    async fn launch(&self, spec: &WorkerSpec) -> Result<Box<dyn Worker>, WorkerError> {
        Ok(Box::new(WorkerProcess::spawn(spec).await?))
    }
}

pub fn local() -> Arc<dyn Launcher> {
    Arc::new(LocalLauncher)
}
