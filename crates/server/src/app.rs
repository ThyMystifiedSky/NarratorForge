use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use nf_core::speech::{ReferenceAudio, SynthesisRequest};
use nf_core::{AppConfig, EventBus, Job, JobKind};
use nf_database::{Db, DbError, NewJob};
use nf_hardware::GpuMonitor;
use nf_models::{ModelSpec, ModelStore};
use nf_providers::{NATIVE_ID, ProviderDescriptor, SpeechProvider, VoxCpm2Worker};
use nf_scheduler::{Scheduler, SchedulerError, VramProbe};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::handlers::{ModelDownload, ModelVerify, SpeechSynthesis, SynthesisParams};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("another NarratorForge process is already using {0}")]
    AlreadyRunning(PathBuf),
    #[error("{0}")]
    Invalid(String),
    #[error("unknown model {0}")]
    UnknownModel(String),
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Scheduler(#[from] SchedulerError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Seams for tests; production code uses the default.
#[derive(Default)]
pub struct AppOptions {
    pub hf_hub_dir: Option<Option<PathBuf>>,
    pub speech_model: Option<&'static ModelSpec>,
    pub speech_command: Option<(PathBuf, Vec<OsString>)>,
    pub ignore_gpu: bool,
}

/// What a client sends to generate speech. Omitted settings come from `RuntimeSettings`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeechInput {
    pub text: String,
    pub voice_description: Option<String>,
    pub cfg_value: Option<f64>,
    pub inference_timesteps: Option<u32>,
    pub seed: Option<u32>,
    /// Defaults to the official runtime.
    pub provider: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ProviderStatus {
    #[serde(flatten)]
    pub descriptor: ProviderDescriptor,
    pub available: bool,
    pub unavailable_reason: Option<String>,
    pub loaded: bool,
}

struct Probe(Option<Arc<GpuMonitor>>);

impl VramProbe for Probe {
    fn free_vram_mib(&self) -> Option<u64> {
        Some(self.0.as_ref()?.primary()?.memory_free_mib)
    }
}

pub struct App {
    pub config: AppConfig,
    pub db: Db,
    pub events: EventBus,
    pub hardware: Arc<GpuMonitor>,
    pub models: ModelStore,
    /// The first entry is the default.
    pub providers: Vec<Arc<dyn SpeechProvider>>,
    pub speech_model: &'static ModelSpec,
    pub scheduler: Scheduler,
    stop: CancellationToken,
    /// Held for the lifetime of the app: one process owns a data directory.
    _lock: File,
}

impl App {
    pub async fn start(config: AppConfig) -> Result<Arc<Self>, AppError> {
        Self::start_with(config, AppOptions::default()).await
    }

    pub async fn start_with(config: AppConfig, options: AppOptions) -> Result<Arc<Self>, AppError> {
        std::fs::create_dir_all(config.artifacts_dir().join("audio"))?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(config.data_dir.join("narratorforge.lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(AppError::AlreadyRunning(config.data_dir.clone()));
            }
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }

        // Holding the lock means no writer is active, so partial files are leftovers.
        remove_partial_audio(&config.artifacts_dir().join("audio"))?;

        let db = Db::open(&config.database_path()).await?;
        let events = EventBus::default();
        let hardware = Arc::new(GpuMonitor::new());
        let hub = options
            .hf_hub_dir
            .unwrap_or_else(nf_models::default_hf_hub_dir);
        let models = ModelStore::new(config.models_dir.clone(), hub);
        let speech_model = options.speech_model.unwrap_or(&nf_models::VOXCPM2);
        let mut native = VoxCpm2Worker::native(&config.workers_dir);
        let mut nanovllm = VoxCpm2Worker::nanovllm(&config.workers_dir);
        if let Some((program, args)) = options.speech_command {
            native = native.with_command(program.clone(), args.clone());
            nanovllm = nanovllm.with_command(program, args);
        }
        let providers: Vec<Arc<dyn SpeechProvider>> = vec![Arc::new(native), Arc::new(nanovllm)];

        let probe = Probe((!options.ignore_gpu).then(|| hardware.clone()));
        let synthesis = SpeechSynthesis {
            db: db.clone(),
            models: models.clone(),
            model: speech_model,
            providers: providers.clone(),
            hardware: hardware.clone(),
            artifacts_dir: config.artifacts_dir(),
        };
        let scheduler = Scheduler::start(
            db.clone(),
            events.clone(),
            Arc::new(probe),
            vec![
                Arc::new(synthesis),
                Arc::new(ModelDownload {
                    models: models.clone(),
                    model: speech_model,
                }),
                Arc::new(ModelVerify {
                    models: models.clone(),
                    model: speech_model,
                }),
            ],
        )
        .await?;

        let app = Arc::new(Self {
            config,
            db,
            events,
            hardware,
            models,
            providers,
            speech_model,
            scheduler,
            stop: CancellationToken::new(),
            _lock: lock,
        });
        tokio::spawn(unload_idle_models(
            app.db.clone(),
            app.providers.clone(),
            app.scheduler.clone(),
            app.stop.clone(),
        ));
        Ok(app)
    }

    pub fn stop_token(&self) -> CancellationToken {
        self.stop.clone()
    }

    pub async fn shutdown(&self) {
        self.stop.cancel();
        self.scheduler.shutdown().await;
        self.unload_providers().await;
        self.db.close().await;
    }

    pub fn provider_statuses(&self) -> Vec<ProviderStatus> {
        self.providers
            .iter()
            .map(|provider| {
                let availability = provider.availability();
                ProviderStatus {
                    descriptor: provider.descriptor(),
                    available: availability.is_ok(),
                    unavailable_reason: availability.err(),
                    loaded: provider.is_loaded(),
                }
            })
            .collect()
    }

    pub async fn unload_providers(&self) {
        for provider in &self.providers {
            provider.unload().await;
        }
    }

    pub async fn submit_speech(
        &self,
        input: SpeechInput,
        reference: Option<ReferenceAudio>,
    ) -> Result<Job, AppError> {
        let settings = self.db.runtime_settings().await?;
        let request = SynthesisRequest {
            text: input.text,
            voice_description: input.voice_description.filter(|v| !v.trim().is_empty()),
            reference,
            cfg_value: input.cfg_value.unwrap_or(settings.default_cfg_value),
            inference_timesteps: input
                .inference_timesteps
                .unwrap_or(settings.default_inference_timesteps),
            // The low bits of a v7 UUID are random. Recorded so a result can be reproduced.
            seed: input
                .seed
                .unwrap_or_else(|| Uuid::now_v7().as_u128() as u32),
        };
        request.validate().map_err(AppError::Invalid)?;
        let wanted = input.provider.as_deref().unwrap_or(NATIVE_ID);
        let provider = self
            .providers
            .iter()
            .find(|p| p.descriptor().id == wanted)
            .ok_or_else(|| AppError::Invalid(format!("unknown provider {wanted}")))?;
        // Never substitute another engine silently: output differs between them.
        provider.availability().map_err(AppError::Invalid)?;
        let params = SynthesisParams {
            provider: provider.descriptor().id.to_string(),
            model_id: self.speech_model.id.to_string(),
            model_revision: self.speech_model.revision.to_string(),
            request,
        };
        let params = serde_json::to_value(params).map_err(|e| AppError::Invalid(e.to_string()))?;
        let job = NewJob {
            // One automatic retry covers a transient crash or out-of-memory.
            max_attempts: 2,
            ..NewJob::new(JobKind::SpeechSynthesis, params)
        };
        Ok(self.scheduler.submit(job).await?)
    }

    pub async fn submit_model_job(&self, kind: JobKind, model_id: &str) -> Result<Job, AppError> {
        if model_id != self.speech_model.id {
            return Err(AppError::UnknownModel(model_id.into()));
        }
        let params = json!({ "model_id": model_id });
        let mut job = NewJob::new(kind, params);
        if kind == JobKind::ModelDownload {
            job.max_attempts = 3;
        }
        Ok(self.scheduler.submit(job).await?)
    }
}

fn remove_partial_audio(dir: &std::path::Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "partial") {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

async fn unload_idle_models(
    db: Db,
    providers: Vec<Arc<dyn SpeechProvider>>,
    scheduler: Scheduler,
    stop: CancellationToken,
) {
    loop {
        tokio::select! {
            () = stop.cancelled() => return,
            () = tokio::time::sleep(Duration::from_secs(5)) => {}
        }
        let Ok(settings) = db.runtime_settings().await else {
            continue;
        };
        let idle = settings.idle_unload_seconds;
        if idle == 0 || scheduler.is_gpu_busy() {
            continue;
        }
        for provider in &providers {
            if provider.unload_if_idle(Duration::from_secs(idle)).await {
                tracing::info!(
                    provider = provider.descriptor().id,
                    "unloaded idle speech model"
                );
            }
        }
    }
}
