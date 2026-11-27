use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use nf_core::speech::{ReferenceAudio, SynthesisRequest, Voice};
use nf_core::training::TrainingConfig;
use nf_core::{AppConfig, EventBus, Job, JobKind, now_ms};
use nf_database::{Db, DbError, NewJob, TrainingRun};
use nf_hardware::GpuMonitor;
use nf_models::{ModelSpec, ModelStore};
use nf_providers::{LoraTrainer, NATIVE_ID, ProviderDescriptor, SpeechProvider, VoxCpm2Worker};
use nf_providers::{Transcriber, WhisperWorker};
use nf_scheduler::{Scheduler, SchedulerError, VramProbe};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::datasets::{
    BuildParams, DatasetBuild, DatasetExport, ExportParams, RecordingTranscribe, TextSource,
    TranscribeParams, common_narrator, export_dir,
};
use crate::handlers::{
    ModelDownload, ModelVerify, SpeechSynthesis, SynthesisParams, VerificationPlan,
};
use crate::library::{AudioImport, BookImport, ImportParams, display_path, within};
use crate::training::{Checkpoint, LoraTraining, TrainingParams, checkpoints, run_dir};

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
    pub transcription_model: Option<&'static ModelSpec>,
    pub transcription_command: Option<(PathBuf, Vec<OsString>)>,
    pub training_command: Option<(PathBuf, Vec<OsString>)>,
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
    /// Speak with the adapter of this training run.
    pub voice_run: Option<Uuid>,
    /// Which of its checkpoints; the latest by default.
    pub voice_step: Option<u32>,
    /// Check the words by transcription. Defaults to the runtime setting; asking for it
    /// explicitly makes an unavailable check an error instead of a skipped one.
    pub verify: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct TranscriberStatus {
    pub model_id: &'static str,
    /// Environment and model are both present.
    pub available: bool,
    pub unavailable_reason: Option<String>,
    pub loaded: bool,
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
    trainer: Arc<LoraTrainer>,
    queueing: tokio::sync::Mutex<()>,
    pub db: Db,
    pub events: EventBus,
    pub hardware: Arc<GpuMonitor>,
    pub models: ModelStore,
    /// The first entry is the default.
    pub providers: Vec<Arc<dyn SpeechProvider>>,
    pub speech_model: &'static ModelSpec,
    pub transcriber: Arc<dyn Transcriber>,
    pub transcription_model: &'static ModelSpec,
    pub scheduler: Scheduler,
    stop: CancellationToken,
    /// Held for the lifetime of the app: one process owns a data directory.
    _lock: File,
}

/// A title or person's name as typed: trimmed, without control characters, not endless.
fn clean_name(text: &str) -> String {
    text.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(300)
        .collect()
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
        let _ = std::fs::remove_dir_all(config.temp_dir());
        std::fs::create_dir_all(config.datasets_dir())?;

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

        let transcription_model = options
            .transcription_model
            .unwrap_or(&nf_models::WHISPER_LARGE_V3);
        let mut whisper = WhisperWorker::new(&config.workers_dir);
        if let Some((program, args)) = options.transcription_command {
            whisper = whisper.with_command(program, args);
        }
        let transcriber: Arc<dyn Transcriber> = Arc::new(whisper);
        let specs = vec![speech_model, transcription_model];
        let mut trainer = LoraTrainer::new(&config.workers_dir);
        if let Some((program, args)) = options.training_command {
            trainer = trainer.with_command(program, args);
        }
        let trainer = Arc::new(trainer);

        let probe = Probe((!options.ignore_gpu).then(|| hardware.clone()));
        let synthesis = SpeechSynthesis {
            db: db.clone(),
            models: models.clone(),
            model: speech_model,
            providers: providers.clone(),
            transcriber: transcriber.clone(),
            transcription_model,
            hardware: hardware.clone(),
            artifacts_dir: config.artifacts_dir(),
        };
        let scheduler = Scheduler::start(
            db.clone(),
            events.clone(),
            Arc::new(probe),
            vec![
                Arc::new(synthesis),
                Arc::new(RecordingTranscribe {
                    db: db.clone(),
                    models: models.clone(),
                    model: transcription_model,
                    transcriber: transcriber.clone(),
                    temp_dir: config.temp_dir(),
                }),
                Arc::new(LoraTraining {
                    db: db.clone(),
                    models: models.clone(),
                    model: speech_model,
                    trainer: trainer.clone(),
                    providers: providers.clone(),
                    transcriber: transcriber.clone(),
                    datasets_dir: config.datasets_dir(),
                    voices_dir: config.voices_dir(),
                    cache_dir: config.training_cache_dir(),
                }),
                Arc::new(DatasetBuild {
                    db: db.clone(),
                    model: transcription_model,
                }),
                Arc::new(DatasetExport {
                    db: db.clone(),
                    datasets_dir: config.datasets_dir(),
                }),
                Arc::new(AudioImport {
                    db: db.clone(),
                    library_dir: config.library_dir(),
                }),
                Arc::new(BookImport {
                    db: db.clone(),
                    library_dir: config.library_dir(),
                }),
                Arc::new(ModelDownload {
                    store: models.clone(),
                    models: specs.clone(),
                }),
                Arc::new(ModelVerify {
                    store: models.clone(),
                    models: specs,
                }),
            ],
        )
        .await?;

        let app = Arc::new(Self {
            config,
            queueing: Default::default(),
            trainer,
            db,
            events,
            hardware,
            models,
            providers,
            speech_model,
            transcriber,
            transcription_model,
            scheduler,
            stop: CancellationToken::new(),
            _lock: lock,
        });
        tokio::spawn(unload_idle_models(
            app.db.clone(),
            app.providers.clone(),
            app.transcriber.clone(),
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
        self.transcriber.unload().await;
    }

    pub fn model_specs(&self) -> [&'static ModelSpec; 2] {
        [self.speech_model, self.transcription_model]
    }

    /// `Err` explains why generated speech cannot be checked.
    fn transcription_ready(&self) -> Result<(), String> {
        self.transcriber.availability()?;
        if self.models.locate(self.transcription_model).is_none() {
            return Err(format!(
                "the transcription model is not installed; download {}",
                self.transcription_model.id
            ));
        }
        Ok(())
    }

    pub fn transcriber_status(&self) -> TranscriberStatus {
        let ready = self.transcription_ready();
        TranscriberStatus {
            model_id: self.transcription_model.id,
            available: ready.is_ok(),
            unavailable_reason: ready.err(),
            loaded: self.transcriber.is_loaded(),
        }
    }

    pub async fn submit_speech(
        &self,
        input: SpeechInput,
        reference: Option<ReferenceAudio>,
    ) -> Result<Job, AppError> {
        let settings = self.db.runtime_settings().await?;
        let voice = match input.voice_run {
            Some(run) => Some(self.voice(run, input.voice_step).await?),
            None => None,
        };
        let request = SynthesisRequest {
            voice,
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
        let (verification, unchecked_reason) = if !input.verify.unwrap_or(settings.verify_speech) {
            (None, Some("checking was turned off".to_string()))
        } else {
            match self.transcription_ready() {
                Ok(()) => (
                    Some(VerificationPlan {
                        max_regenerations: settings.max_regenerations,
                    }),
                    None,
                ),
                Err(reason) if input.verify == Some(true) => return Err(AppError::Invalid(reason)),
                Err(reason) => (None, Some(reason)),
            }
        };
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
            verification,
            unchecked_reason,
        };
        let params = serde_json::to_value(params).map_err(|e| AppError::Invalid(e.to_string()))?;
        let job = NewJob {
            // One automatic retry covers a transient crash or out-of-memory.
            max_attempts: 2,
            ..NewJob::new(JobKind::SpeechSynthesis, params)
        };
        Ok(self.scheduler.submit(job).await?)
    }

    /// Queues an import. `restricted` limits it to the configured library folders, which is
    /// required for anything arriving over HTTP.
    pub async fn submit_import(
        &self,
        kind: JobKind,
        mut params: ImportParams,
        restricted: bool,
    ) -> Result<Job, AppError> {
        let missing = || AppError::Invalid("that path does not exist or is not allowed".into());
        if restricted {
            // One message for both cases, so the API cannot be used to probe the filesystem.
            let roots = self.library_roots().await?;
            params.path = within(&params.path, &roots).ok_or_else(missing)?;
            params.allowed_roots = Some(roots);
        } else {
            params.path = std::fs::canonicalize(&params.path).map_err(|_| missing())?;
            params.allowed_roots = None;
        }
        params.title = params
            .title
            .map(|t| clean_name(&t))
            .filter(|t| !t.is_empty());
        params.narrator = params
            .narrator
            .map(|n| clean_name(&n))
            .filter(|n| !n.is_empty());
        let params = serde_json::to_value(params).map_err(|e| AppError::Invalid(e.to_string()))?;
        Ok(self.scheduler.submit(NewJob::new(kind, params)).await?)
    }

    /// The folders the API may browse and import from: configured ones, then those added in
    /// the app. Added folders are ignored while the server is open to more than this machine.
    pub async fn library_roots(&self) -> Result<Vec<PathBuf>, AppError> {
        let mut roots = self.config.library_roots.clone();
        if self.config.folders_editable() {
            let added = self.db.added_library_roots().await?;
            roots.extend(added.into_iter().map(PathBuf::from));
        }
        Ok(roots)
    }

    /// Adds a folder chosen in the app. A whole drive is refused.
    pub async fn add_library_root(&self, path: &Path) -> Result<(), AppError> {
        let invalid = |message: &str| AppError::Invalid(message.into());
        let real = std::fs::canonicalize(path)
            .ok()
            .filter(|p| p.is_dir())
            .ok_or_else(|| invalid("that folder does not exist"))?;
        if real.parent().is_none() {
            return Err(invalid("choose a folder rather than a whole drive"));
        }
        let shown = display_path(&real);
        let mut added = self.db.added_library_roots().await?;
        let known = self
            .config
            .library_roots
            .iter()
            .filter_map(|r| std::fs::canonicalize(r).ok())
            .any(|r| r == real);
        if !known && !added.contains(&shown) {
            added.push(shown);
            self.db.save_added_library_roots(&added).await?;
        }
        Ok(())
    }

    /// Stops offering a folder added in the app. Nothing on disk or in the library changes.
    pub async fn remove_library_root(&self, path: &str) -> Result<(), AppError> {
        let mut added = self.db.added_library_roots().await?;
        added.retain(|r| r != path);
        Ok(self.db.save_added_library_roots(&added).await?)
    }

    /// Removes an item from the library. Managed copies are deleted; originals never are.
    pub async fn remove_managed_copy(&self, id: Uuid) {
        // The folder name is a parsed UUID, so it cannot point anywhere else.
        let dir = self.config.library_dir().join(id.to_string());
        if dir.is_dir()
            && let Err(error) = tokio::fs::remove_dir_all(&dir).await
        {
            tracing::warn!(%error, "could not delete a managed copy");
        }
    }

    /// Corrects a recording's narrator or author. An empty string clears the field.
    pub async fn set_credits(
        &self,
        id: Uuid,
        narrator: Option<String>,
        author: Option<String>,
    ) -> Result<bool, AppError> {
        let narrator = narrator.map(|n| clean_name(&n));
        let author = author.map(|a| clean_name(&a));
        Ok(self
            .db
            .set_recording_credits(id, narrator.as_deref(), author.as_deref())
            .await?)
    }

    pub async fn submit_transcription(&self, recording_id: Uuid) -> Result<Job, AppError> {
        self.db
            .recording(recording_id)
            .await?
            .ok_or_else(|| AppError::Invalid("no such recording".into()))?;
        self.transcription_ready().map_err(AppError::Invalid)?;
        // Held across the check and the insert, so two requests cannot both queue it.
        let _queueing = self.queueing.lock().await;
        let waiting = self
            .db
            .unfinished_job(JobKind::RecordingTranscribe, "recording_id", recording_id)
            .await?;
        if let Some(job) = waiting {
            return Ok(job);
        }
        let params = serde_json::to_value(TranscribeParams { recording_id })
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        // Finished chapters are kept, so a retry continues rather than starts over.
        let job = NewJob {
            max_attempts: 2,
            ..NewJob::new(JobKind::RecordingTranscribe, params)
        };
        Ok(self.scheduler.submit(job).await?)
    }

    pub async fn submit_dataset(&self, mut build: BuildParams) -> Result<Job, AppError> {
        let invalid = |message: &str| AppError::Invalid(message.into());
        build.name = build
            .name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect();
        if build.name.is_empty() {
            return Err(invalid("give the dataset a name"));
        }
        build.recording_ids.dedup();
        if build.recording_ids.is_empty() || build.recording_ids.len() > 500 {
            return Err(invalid("choose between 1 and 500 recordings"));
        }
        let o = build.options;
        let sane = o.min_secs >= 0.5
            && o.max_secs <= 30.0
            && o.min_secs < o.max_secs
            && (0.5..=1.0).contains(&o.min_confidence)
            && (0.0..=10.0).contains(&o.max_gap_secs);
        if !sane {
            return Err(invalid(
                "sample lengths must be 0.5 to 30 s and confidence 0.5 to 1",
            ));
        }
        let mut recordings = Vec::with_capacity(build.recording_ids.len());
        for &id in &build.recording_ids {
            let recording = self
                .db
                .recording(id)
                .await?
                .ok_or_else(|| invalid("no such recording"))?;
            if build.text_source == TextSource::Ebook && recording.book_id.is_none() {
                return Err(AppError::Invalid(format!(
                    "link an ebook to \"{}\" first, or build from the transcript",
                    recording.title
                )));
            }
            recordings.push(recording);
        }
        common_narrator(&recordings).map_err(AppError::Invalid)?;
        let params = serde_json::to_value(build).map_err(|e| AppError::Invalid(e.to_string()))?;
        Ok(self
            .scheduler
            .submit(NewJob::new(JobKind::DatasetBuild, params))
            .await?)
    }

    pub async fn submit_export(&self, dataset_id: Uuid) -> Result<Job, AppError> {
        self.db
            .dataset(dataset_id)
            .await?
            .ok_or_else(|| AppError::Invalid("no such dataset".into()))?;
        let params = serde_json::to_value(ExportParams { dataset_id })
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        Ok(self
            .scheduler
            .submit(NewJob::new(JobKind::DatasetExport, params))
            .await?)
    }

    /// A trained checkpoint as something to speak with.
    async fn voice(&self, run_id: Uuid, step: Option<u32>) -> Result<Voice, AppError> {
        let invalid = |message: &str| AppError::Invalid(message.into());
        let run = self
            .db
            .training_run(run_id)
            .await?
            .ok_or_else(|| invalid("no such voice"))?;
        if run.model_revision != self.speech_model.revision {
            return Err(invalid(
                "this voice was trained on a different model version",
            ));
        }
        let checkpoint = self
            .training_checkpoints(&run)
            .into_iter()
            .find(|c| step.is_none_or(|s| s == c.step))
            .ok_or_else(|| invalid("that checkpoint does not exist"))?;
        Ok(Voice {
            run_id,
            step: checkpoint.step,
            name: format!("{} · {}", run.narrator, run.name),
            adapter_dir: checkpoint.path.into(),
        })
    }

    /// `Err` explains why training cannot run here.
    pub fn training_ready(&self) -> Result<(), String> {
        self.trainer.availability()
    }

    pub fn training_run_dir(&self, run: &TrainingRun) -> PathBuf {
        run_dir(&self.config.voices_dir(), run)
    }

    pub fn training_checkpoints(&self, run: &TrainingRun) -> Vec<Checkpoint> {
        checkpoints(&self.training_run_dir(run))
    }

    async fn unfinished_training(&self, run_id: Uuid) -> Result<Option<Job>, AppError> {
        Ok(self
            .db
            .unfinished_job(JobKind::LoraTraining, "run_id", run_id)
            .await?)
    }

    async fn queue_training(&self, run_id: Uuid) -> Result<Job, AppError> {
        let params = serde_json::to_value(TrainingParams { run_id })
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        // Never retried by itself: a failure after hours needs a person to look.
        let job = self
            .scheduler
            .submit(NewJob::new(JobKind::LoraTraining, params))
            .await?;
        self.db.set_training_job(run_id, job.id).await?;
        Ok(job)
    }

    /// Starts a new LoRA run on an exported dataset.
    pub async fn submit_training(
        &self,
        dataset_id: Uuid,
        name: &str,
        config: TrainingConfig,
    ) -> Result<(TrainingRun, Job), AppError> {
        let invalid = |message: &str| AppError::Invalid(message.into());
        let name = clean_name(name);
        if name.is_empty() {
            return Err(invalid("give the training run a name"));
        }
        config.validate().map_err(AppError::Invalid)?;
        let dataset = self
            .db
            .dataset(dataset_id)
            .await?
            .ok_or_else(|| invalid("no such dataset"))?;
        let narrator = dataset
            .narrator
            .clone()
            .ok_or_else(|| invalid("this dataset has no narrator; build it again"))?;
        let exported = export_dir(&self.config.datasets_dir(), &dataset);
        if dataset.exported_at.is_none() || !exported.join("train.jsonl").is_file() {
            return Err(invalid("export the dataset first"));
        }
        self.trainer.availability().map_err(AppError::Invalid)?;
        let mut run = TrainingRun {
            id: Uuid::now_v7(),
            name,
            narrator,
            dataset_id,
            dataset_name: dataset.name,
            model_revision: self.speech_model.revision.to_string(),
            config: serde_json::to_value(config).map_err(|e| AppError::Invalid(e.to_string()))?,
            job_id: None,
            created_at: now_ms(),
        };
        self.db.insert_training_run(&run).await?;
        let job = self.queue_training(run.id).await?;
        run.job_id = Some(job.id);
        Ok((run, job))
    }

    /// Continues a stopped run from its last checkpoint.
    pub async fn resume_training(&self, run_id: Uuid) -> Result<Job, AppError> {
        let invalid = |message: &str| AppError::Invalid(message.into());
        let run = self
            .db
            .training_run(run_id)
            .await?
            .ok_or_else(|| invalid("no such training run"))?;
        self.trainer.availability().map_err(AppError::Invalid)?;
        let _queueing = self.queueing.lock().await;
        if let Some(job) = self.unfinished_training(run_id).await? {
            return Ok(job);
        }
        let reached = self
            .training_checkpoints(&run)
            .first()
            .map_or(0, |c| c.step);
        if u64::from(reached) >= run.config["steps"].as_u64().unwrap_or(u64::MAX) {
            return Err(invalid("this run has already finished"));
        }
        self.queue_training(run_id).await
    }

    /// Deletes a run with its checkpoints and logs.
    pub async fn delete_training(&self, run_id: Uuid) -> Result<bool, AppError> {
        let Some(run) = self.db.training_run(run_id).await? else {
            return Ok(false);
        };
        if self.unfinished_training(run_id).await?.is_some() {
            return Err(AppError::Invalid("cancel the run first".into()));
        }
        let folder = self.training_run_dir(&run);
        if folder.is_dir() {
            tokio::fs::remove_dir_all(&folder).await?;
        }
        if let Some(narrator) = folder.parent() {
            // Only succeeds once the narrator has no other runs.
            let _ = tokio::fs::remove_dir(narrator).await;
        }
        Ok(self.db.delete_training_run(run_id).await?)
    }

    /// Deletes a dataset's records and its export. Source recordings are not involved.
    pub async fn delete_dataset(&self, id: Uuid) -> Result<bool, AppError> {
        let Some(dataset) = self.db.dataset(id).await? else {
            return Ok(false);
        };
        for run in self.db.training_runs().await? {
            if run.dataset_id == id && self.unfinished_training(run.id).await?.is_some() {
                return Err(AppError::Invalid(format!(
                    "\"{}\" is training from this dataset; cancel it first",
                    run.name
                )));
            }
        }
        if !self.db.delete_dataset(id).await? {
            return Ok(false);
        }
        let datasets = self.config.datasets_dir();
        let export = export_dir(&datasets, &dataset);
        if export.is_dir()
            && let Err(error) = tokio::fs::remove_dir_all(&export).await
        {
            tracing::warn!(%error, "could not delete a dataset export");
        }
        // The narrator's folder goes too once empty; this fails harmlessly while it is not.
        if let Some(parent) = export.parent().filter(|p| *p != datasets) {
            let _ = tokio::fs::remove_dir(parent).await;
        }
        Ok(true)
    }

    pub async fn submit_model_job(&self, kind: JobKind, model_id: &str) -> Result<Job, AppError> {
        if !self.model_specs().iter().any(|m| m.id == model_id) {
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
    transcriber: Arc<dyn Transcriber>,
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
        if transcriber.unload_if_idle(Duration::from_secs(idle)).await {
            tracing::info!("unloaded idle transcription model");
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
