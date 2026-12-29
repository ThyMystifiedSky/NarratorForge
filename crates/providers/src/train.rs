//! Running the official LoRA trainer through its own worker.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use nf_core::training::TrainingConfig;
use nf_workers::{Launcher, Placement, Update, WorkerSpec, roles::TRAINING};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::ProviderError;
use crate::slot::{parse, python_worker, venv_python};

/// SHA-256 of `scripts/train_voxcpm_finetune.py` at upstream tag 2.0.3, as fetched by
/// `scripts/fetch_trainer`.
pub const TRAINER_SHA256: &str = "527741fa74865fc4d004bae9b800bf92bf1903682a0fab23ddd646f44b2f11cf";

pub struct TrainingPaths<'a> {
    pub model_dir: &'a Path,
    pub dataset_dir: &'a Path,
    pub output_dir: &'a Path,
    pub cache_dir: &'a Path,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrainingReport {
    pub steps_done: u32,
    pub checkpoint: String,
    pub seconds: f64,
    pub peak_allocated_mib: Option<u64>,
    pub peak_reserved_mib: Option<u64>,
}

pub struct LoraTrainer {
    project_dir: PathBuf,
    command: Option<(PathBuf, Vec<OsString>)>,
    launcher: Arc<dyn Launcher>,
}

impl LoraTrainer {
    pub fn new(workers_dir: &Path) -> Self {
        Self {
            project_dir: workers_dir.join("voxcpm"),
            command: None,
            launcher: nf_workers::local(),
        }
    }

    /// Decides where the trainer starts: here, or on a GPU node.
    pub fn with_launcher(mut self, launcher: Arc<dyn Launcher>) -> Self {
        self.launcher = launcher;
        self
    }

    /// How the trainer's worker starts on this computer.
    pub fn spec(&self) -> WorkerSpec {
        let mut spec = python_worker(
            TRAINING,
            &self.project_dir,
            "nf_voxcpm.train",
            self.command.as_ref(),
        );
        // A long run is expected; heartbeats still catch a hung worker.
        spec.request_timeout = Duration::from_secs(14 * 24 * 3600);
        spec
    }

    /// Replaces the worker command, for tests that stand in a protocol-compatible double.
    pub fn with_command(mut self, program: PathBuf, args: Vec<OsString>) -> Self {
        self.command = Some((program, args));
        self
    }

    /// The official training script, as fetched and checked by `scripts/fetch_trainer`.
    pub fn script(&self) -> PathBuf {
        self.project_dir.join("upstream/train_voxcpm_finetune.py")
    }

    /// `Err` explains what is missing, here or on the GPU node that would train.
    pub fn availability(&self) -> Result<(), String> {
        match self.launcher.placement(TRAINING) {
            Placement::Here => self.local_availability(),
            Placement::Node { name, ready } => ready.map_err(|why| format!("On {name}: {why}")),
        }
    }

    /// Whether training can run on this computer.
    pub fn local_availability(&self) -> Result<(), String> {
        if self.command.is_some() {
            Ok(())
        } else if !venv_python(&self.project_dir).is_file() {
            Err(format!(
                "The VoxCPM environment is not installed. Run `uv sync` in {}",
                self.project_dir.display()
            ))
        } else if !self.script().is_file() {
            Err("The VoxCPM trainer is not installed. Run scripts/fetch_trainer.ps1".into())
        } else {
            Ok(())
        }
    }

    /// Runs one training process to its end. Cancelling kills it; checkpoints stay.
    pub async fn train(
        &self,
        paths: TrainingPaths<'_>,
        config: TrainingConfig,
        job_id: Uuid,
        cancel: &CancellationToken,
        on_update: &mut (dyn FnMut(Update) + Send),
    ) -> Result<TrainingReport, ProviderError> {
        self.availability().map_err(ProviderError::Unavailable)?;
        let spec = self.spec();
        let mut params =
            serde_json::to_value(config).map_err(|e| ProviderError::BadResponse(e.to_string()))?;
        for (key, value) in [
            ("trainer", json!(self.script())),
            ("trainer_sha256", json!(TRAINER_SHA256)),
            ("model_dir", json!(paths.model_dir)),
            ("dataset_dir", json!(paths.dataset_dir)),
            ("output_dir", json!(paths.output_dir)),
            ("cache_dir", json!(paths.cache_dir)),
        ] {
            params[key] = value;
        }
        let mut worker = self.launcher.launch(&spec).await?;
        let response = worker
            .request("train", params, Some(job_id), cancel, on_update)
            .await;
        // Stopping the process releases all CUDA memory, whatever happened.
        worker.shutdown().await;
        parse(response?)
    }
}
