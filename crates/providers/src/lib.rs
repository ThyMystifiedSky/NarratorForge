//! Typed provider interfaces. `VoxCpm2Worker` implements speech with either engine;
//! `WhisperWorker` transcribes. `planned` holds the contracts for later pipeline stages.

mod llm;
pub mod local;
pub mod planned;
mod slot;
mod train;
mod transcribe;
mod voxcpm;

use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use nf_core::speech::SynthesisRequest;
use nf_workers::{Update, WorkerError};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

pub use llm::{LiteraryAnalyzer, LlmError, OpenAiCompatible, is_this_machine};
pub use train::{LoraTrainer, TRAINER_SHA256, TrainingPaths, TrainingReport};
pub use transcribe::{TimedWord, TranscribeOptions, Transcriber, Transcription, WhisperWorker};
pub use voxcpm::{NANOVLLM_ID, NATIVE_ID, VoxCpm2Worker};

/// What a provider can do *through NarratorForge*, not what its model could do in principle.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct ProviderCapabilities {
    pub synthesis: bool,
    pub streaming: bool,
    pub voice_design: bool,
    pub reference_conditioning: bool,
    pub lora_inference: bool,
    pub training: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderDescriptor {
    pub id: &'static str,
    pub display_name: &'static str,
    pub model_id: &'static str,
    pub capabilities: ProviderCapabilities,
    /// Free VRAM to require before loading.
    pub estimated_vram_mib: u64,
}

/// Measured facts about a loaded model, as reported by the worker.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoadReport {
    pub load_seconds: f64,
    pub sample_rate: u32,
    pub device: String,
    pub dtype: String,
    pub audio_vae_dtype: String,
    pub torch_version: String,
    pub cuda_version: String,
    pub voxcpm_version: String,
    pub torch_compile: bool,
    /// Absent when the engine runs where the worker cannot read its memory counters.
    pub allocated_mib: Option<u64>,
    pub reserved_mib: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SynthesisReport {
    pub sample_rate: u32,
    pub samples: u64,
    pub generate_seconds: f64,
    pub peak_amplitude: f64,
    pub peak_allocated_mib: Option<u64>,
    pub peak_reserved_mib: Option<u64>,
    /// Time to the first chunk, for engines that stream internally.
    pub first_audio_seconds: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SynthesisOutcome {
    pub report: SynthesisReport,
    pub model: LoadReport,
    /// False when the model was already resident from an earlier request.
    pub cold_start: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("{0}")]
    Unavailable(String),
    #[error(transparent)]
    Worker(#[from] WorkerError),
    #[error("worker returned an unexpected response: {0}")]
    BadResponse(String),
}

impl ProviderError {
    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Worker(WorkerError::Cancelled))
    }

    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Worker(WorkerError::Remote { retryable, .. }) => *retryable,
            Self::Worker(
                WorkerError::Exited { .. }
                | WorkerError::Unresponsive
                | WorkerError::TimedOut { .. },
            ) => true,
            _ => false,
        }
    }
}

#[async_trait]
pub trait SpeechProvider: Send + Sync {
    fn descriptor(&self) -> ProviderDescriptor;

    /// `Err` explains what is missing, such as an uninstalled Python environment.
    fn availability(&self) -> Result<(), String>;

    fn is_loaded(&self) -> bool;

    /// Writes a WAV to `output`. Loads the model first when necessary.
    async fn synthesize(
        &self,
        request: &SynthesisRequest,
        model_dir: &Path,
        output: &Path,
        job_id: uuid::Uuid,
        cancel: &CancellationToken,
        on_update: &mut (dyn FnMut(Update) + Send),
    ) -> Result<SynthesisOutcome, ProviderError>;

    /// Stops the worker process, which is the reliable way to release CUDA memory.
    async fn unload(&self);

    /// Unloads only if idle for at least `idle`. Never waits for a busy provider.
    async fn unload_if_idle(&self, idle: Duration) -> bool;
}
