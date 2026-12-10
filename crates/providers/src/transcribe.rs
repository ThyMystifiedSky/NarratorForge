//! Speech to text, used to check generated audio against the text it should contain.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use nf_workers::Update;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::ProviderError;
use crate::slot::{Call, WorkerSlot, python_worker, venv_python};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimedWord {
    pub text: String,
    pub start_secs: f64,
    pub end_secs: f64,
    pub confidence: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transcription {
    pub text: String,
    pub language: String,
    pub duration_secs: f64,
    pub words: Vec<TimedWord>,
    pub transcribe_seconds: f64,
}

/// English only for now.
#[derive(Debug, Clone, Default)]
pub struct TranscribeOptions {
    /// Drop long silences before recognition. Off when checking generated speech, where
    /// everything that was said must be seen.
    pub skip_silence: bool,
    /// Names the speech should contain, as hint words for the recognizer.
    pub hotwords: Option<String>,
}

#[async_trait]
pub trait Transcriber: Send + Sync {
    /// `Err` explains what is missing, such as an uninstalled Python environment.
    fn availability(&self) -> Result<(), String>;

    fn estimated_vram_mib(&self) -> u64;

    fn is_loaded(&self) -> bool;

    async fn transcribe(
        &self,
        audio: &Path,
        model_dir: &Path,
        options: TranscribeOptions,
        job_id: uuid::Uuid,
        cancel: &CancellationToken,
        on_update: &mut (dyn FnMut(Update) + Send),
    ) -> Result<Transcription, ProviderError>;

    async fn unload(&self);

    /// Never waits for a busy worker.
    async fn unload_if_idle(&self, idle: Duration) -> bool;
}

/// faster-whisper large-v3 at float16 in its own environment.
pub struct WhisperWorker {
    project_dir: PathBuf,
    command: Option<(PathBuf, Vec<OsString>)>,
    slot: WorkerSlot,
}

impl WhisperWorker {
    pub fn new(workers_dir: &Path) -> Self {
        Self {
            project_dir: workers_dir.join("transcription"),
            command: None,
            slot: WorkerSlot::new(),
        }
    }

    /// Replaces the worker command, for tests that stand in a protocol-compatible double.
    pub fn with_command(mut self, program: PathBuf, args: Vec<OsString>) -> Self {
        self.command = Some((program, args));
        self
    }
}

#[async_trait]
impl Transcriber for WhisperWorker {
    fn availability(&self) -> Result<(), String> {
        if self.command.is_some() || venv_python(&self.project_dir).is_file() {
            Ok(())
        } else {
            Err(format!(
                "The transcription environment is not installed. Run `uv sync` in {}",
                self.project_dir.display()
            ))
        }
    }

    fn estimated_vram_mib(&self) -> u64 {
        // About 4.3 GiB measured on an RTX 5090.
        5 * 1024
    }

    fn is_loaded(&self) -> bool {
        self.slot.is_loaded()
    }

    async fn transcribe(
        &self,
        audio: &Path,
        model_dir: &Path,
        options: TranscribeOptions,
        job_id: uuid::Uuid,
        cancel: &CancellationToken,
        on_update: &mut (dyn FnMut(Update) + Send),
    ) -> Result<Transcription, ProviderError> {
        self.availability().map_err(ProviderError::Unavailable)?;
        let spec = python_worker(
            "transcription",
            &self.project_dir,
            "nf_transcription",
            self.command.as_ref(),
        );
        let call = Call {
            load_params: json!({ "model_dir": model_dir }),
            method: "transcribe",
            params: json!({
                "audio_path": audio,
                "language": "en",
                "skip_silence": options.skip_silence,
                "hotwords": options.hotwords,
            }),
            job_id,
            cancel,
            on_update,
        };
        // The load report is informational only.
        Ok(self
            .slot
            .call::<Value, Transcription>(&spec, call)
            .await?
            .response)
    }

    async fn unload(&self) {
        self.slot.unload().await;
    }

    async fn unload_if_idle(&self, idle: Duration) -> bool {
        self.slot.unload_if_idle(idle).await
    }
}
