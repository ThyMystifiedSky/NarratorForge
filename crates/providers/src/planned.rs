//! Interfaces for later phases. **Nothing here is implemented.** They fix the shape of the
//! boundary so features can be added without reworking callers; expect them to change when
//! the first implementation meets reality.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::ProviderError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimedWord {
    pub text: String,
    pub start_secs: f64,
    pub end_secs: f64,
    pub confidence: Option<f64>,
}

#[async_trait]
pub trait Transcriber: Send + Sync {
    async fn transcribe(
        &self,
        audio: &Path,
        language: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<Vec<TimedWord>, ProviderError>;
}

#[async_trait]
pub trait Aligner: Send + Sync {
    /// Aligns known text to audio. Differences are reported, never forced to match.
    async fn align(
        &self,
        audio: &Path,
        text: &str,
        cancel: &CancellationToken,
    ) -> Result<Vec<TimedWord>, ProviderError>;
}

#[async_trait]
pub trait SpeakerEmbedder: Send + Sync {
    async fn embed(&self, audio: &Path) -> Result<Vec<f32>, ProviderError>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcousticProfile {
    pub median_pitch_hz: Option<f64>,
    pub words_per_minute: Option<f64>,
    pub integrated_loudness_lufs: Option<f64>,
}

#[async_trait]
pub trait AcousticAnalyzer: Send + Sync {
    async fn analyze(&self, audio: &Path) -> Result<AcousticProfile, ProviderError>;
}

/// An OpenAI-compatible endpoint. Book text is data: it goes in user content only, and the
/// response must validate against `schema`.
#[async_trait]
pub trait LiteraryAnalyzer: Send + Sync {
    async fn analyze(
        &self,
        instructions: &str,
        book_text: &str,
        schema: &serde_json::Value,
        cancel: &CancellationToken,
    ) -> Result<serde_json::Value, ProviderError>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrainingPlan {
    pub dataset_manifest: PathBuf,
    pub validation_manifest: Option<PathBuf>,
    pub output_dir: PathBuf,
    pub lora_rank: u32,
    pub lora_alpha: u32,
    pub learning_rate: f64,
    pub batch_size: u32,
    pub gradient_accumulation: u32,
    pub max_steps: u32,
    pub save_interval: u32,
    /// Resume from the latest checkpoint in `output_dir`, including optimizer state.
    pub resume: bool,
}

#[async_trait]
pub trait TrainingProvider: Send + Sync {
    fn estimate_vram_mib(&self, plan: &TrainingPlan) -> u64;

    async fn train(
        &self,
        plan: &TrainingPlan,
        cancel: &CancellationToken,
        on_metric: &mut (dyn FnMut(&str, f64, u64) + Send),
    ) -> Result<(), ProviderError>;

    fn checkpoints(&self, output_dir: &Path) -> Result<Vec<PathBuf>, ProviderError>;
}
