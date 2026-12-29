use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use nf_audio::Ffmpeg;
use nf_characters::{Delivery, find_quotes, tagged_speaker, voiced_pieces};
use nf_core::speech::{MAX_TEXT_CHARS, ReferenceAudio, SynthesisRequest, Voice};
use nf_core::training::TrainingConfig;
use nf_core::{AppConfig, EventBus, Job, JobKind, JobStatus, RuntimeSettings, now_ms};
use nf_database::{Character, Db, DbError, LibraryBook, NewJob, Production, Segment, TrainingRun};
use nf_datasets::chunks;
use nf_hardware::GpuMonitor;
use nf_models::{ModelSpec, ModelStore};
use nf_providers::{LoraTrainer, NATIVE_ID, ProviderDescriptor, SpeechProvider, VoxCpm2Worker};
use nf_providers::{Transcriber, WhisperWorker};
use nf_scheduler::{Scheduler, SchedulerError, VramProbe};
use nf_workers::Launcher;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::analysis::CharacterAnalysis;
use crate::cast_revision::CastRevision;
use crate::datasets::{
    BuildParams, DatasetBuild, DatasetExport, ExportParams, RecordingTranscribe, TextSource,
    TranscribeParams, common_narrator, export_dir,
};
use crate::handlers::{
    ModelDownload, ModelVerify, SpeechSynthesis, SynthesisParams, VerificationPlan,
};
use crate::library::{AudioImport, BookImport, ImportParams, display_path, within};
use crate::nodes::{NodeLauncher, Nodes};
use crate::production::{
    CHUNK_CHARS, CastVoice, FORMATS, ProductionExport, ProductionRender, ProductionSettings,
    production_dir,
};
use crate::training::{Checkpoint, LoraTraining, TrainingParams, checkpoints, run_dir};

fn has_recorded_reference(character: &Character) -> bool {
    character.reference_sample_id.is_some() || !character.reference_variants.is_empty()
}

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

/// What a client sends to set up an audiobook.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductionInput {
    pub book_id: Uuid,
    /// Queue the whole production and its chaptered M4B in the same transaction.
    #[serde(default)]
    pub automatic: bool,
    #[serde(default)]
    pub remember_series_voice: bool,
    pub title: Option<String>,
    /// Positions of the book's sections to include; all by default.
    pub chapters: Option<Vec<i64>>,
    pub provider: Option<String>,
    pub voice_run: Option<Uuid>,
    pub voice_step: Option<u32>,
    pub voice_description: Option<String>,
    /// A training sample every passage is conditioned on.
    pub reference_sample_id: Option<Uuid>,
    /// Use only the clip's voice, without prompting the model with its transcript.
    #[serde(default)]
    pub audio_only_reference: bool,
    /// Rights and speaker consent, required with a reference sample.
    #[serde(default)]
    pub consent: bool,
    /// Who the export names as narrator.
    pub narrator: Option<String>,
    pub seed: Option<u32>,
    pub verify: Option<bool>,
    /// Read quotes in their speakers' voices, for characters that have a voice description.
    #[serde(default)]
    pub character_voices: Option<bool>,
}

pub(crate) fn production_settings(production: &Production) -> Result<ProductionSettings, AppError> {
    serde_json::from_value(production.settings.clone())
        .map_err(|e| AppError::Invalid(format!("unreadable production settings: {e}")))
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

struct Probe {
    local: Option<Arc<GpuMonitor>>,
    nodes: Arc<Nodes>,
}

impl VramProbe for Probe {
    fn free_vram_mib(&self) -> Option<u64> {
        // A GPU node's memory counts when work goes there.
        match self.nodes.node_free_vram_mib() {
            Some(free) => free,
            None => Some(self.local.as_ref()?.primary()?.memory_free_mib),
        }
    }
}

pub struct App {
    pub config: AppConfig,
    trainer: Arc<LoraTrainer>,
    pub(crate) queueing: tokio::sync::Mutex<()>,
    pub db: Db,
    pub events: EventBus,
    pub hardware: Arc<GpuMonitor>,
    pub(crate) tool_versions: tokio::sync::OnceCell<Vec<nf_hardware::ToolInfo>>,
    pub models: ModelStore,
    pub(crate) nodes: Arc<Nodes>,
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
pub(crate) fn clean_name(text: &str) -> String {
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
        let stop = CancellationToken::new();
        let nodes = Nodes::new(
            db.clone(),
            &db.runtime_settings().await?.gpu_target,
            stop.clone(),
        );
        let hub = options
            .hf_hub_dir
            .unwrap_or_else(nf_models::default_hf_hub_dir);
        let elsewhere = nodes.clone();
        let models = ModelStore::new(config.models_dir.clone(), hub)
            .with_elsewhere(Arc::new(move |_| elsewhere.runs_elsewhere()));
        let launcher: Arc<dyn Launcher> = Arc::new(NodeLauncher {
            nodes: nodes.clone(),
            models: models.clone(),
        });
        let speech_model = options.speech_model.unwrap_or(&nf_models::VOXCPM2);
        let mut native = VoxCpm2Worker::native(&config.workers_dir).with_launcher(launcher.clone());
        let mut nanovllm =
            VoxCpm2Worker::nanovllm(&config.workers_dir).with_launcher(launcher.clone());
        if let Some((program, args)) = options.speech_command {
            native = native.with_command(program.clone(), args.clone());
            nanovllm = nanovllm.with_command(program, args);
        }
        let providers: Vec<Arc<dyn SpeechProvider>> = vec![Arc::new(native), Arc::new(nanovllm)];

        let transcription_model = options
            .transcription_model
            .unwrap_or(&nf_models::WHISPER_LARGE_V3);
        let mut whisper = WhisperWorker::new(&config.workers_dir).with_launcher(launcher.clone());
        if let Some((program, args)) = options.transcription_command {
            whisper = whisper.with_command(program, args);
        }
        let transcriber: Arc<dyn Transcriber> = Arc::new(whisper);
        let specs = vec![speech_model, transcription_model];
        let mut trainer = LoraTrainer::new(&config.workers_dir).with_launcher(launcher);
        if let Some((program, args)) = options.training_command {
            trainer = trainer.with_command(program, args);
        }
        let trainer = Arc::new(trainer);

        let probe = Probe {
            local: (!options.ignore_gpu).then(|| hardware.clone()),
            nodes: nodes.clone(),
        };
        let synthesis = SpeechSynthesis {
            db: db.clone(),
            models: models.clone(),
            model: speech_model,
            providers: providers.clone(),
            transcriber: transcriber.clone(),
            transcription_model,
            hardware: hardware.clone(),
            artifacts_dir: config.artifacts_dir(),
            quiet: false,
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
                Arc::new(ProductionRender {
                    speech: SpeechSynthesis {
                        db: db.clone(),
                        models: models.clone(),
                        model: speech_model,
                        providers: providers.clone(),
                        transcriber: transcriber.clone(),
                        transcription_model,
                        hardware: hardware.clone(),
                        artifacts_dir: config.artifacts_dir(),
                        quiet: true,
                    },
                    productions_dir: config.productions_dir(),
                }),
                Arc::new(CharacterAnalysis {
                    db: db.clone(),
                    providers: providers.clone(),
                    transcriber: transcriber.clone(),
                }),
                Arc::new(ProductionExport {
                    db: db.clone(),
                    productions_dir: config.productions_dir(),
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
            tool_versions: tokio::sync::OnceCell::new(),
            config,
            queueing: Default::default(),
            trainer,
            db,
            events,
            hardware,
            models,
            nodes,
            providers,
            speech_model,
            transcriber,
            transcription_model,
            scheduler,
            stop,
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

    /// Starts model workers where the `gpu_target` setting says: here or on a GPU node.
    pub fn gpu_launcher(&self) -> Arc<dyn Launcher> {
        Arc::new(NodeLauncher {
            nodes: self.nodes.clone(),
            models: self.models.clone(),
        })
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
        // A GPU node reports its own model in its readiness, checked above.
        if !self.models.runs_elsewhere(self.transcription_model)
            && self.models.locate(self.transcription_model).is_none()
        {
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
        let job = self.prepare_speech(input, reference, None).await?;
        Ok(self.scheduler.submit(job).await?)
    }

    // Presets are measured for the official engine without a style or reference.
    async fn plain_guidance(
        &self,
        voice: Option<&Voice>,
        provider: &str,
        steps: u32,
        conditioned: bool,
    ) -> Result<Option<f64>, AppError> {
        if let Some(voice) = voice
            && provider == NATIVE_ID
            && !conditioned
        {
            return Ok(self
                .db
                .checkpoint_guidance(voice.run_id, voice.step, steps)
                .await?);
        }
        Ok(None)
    }

    pub(crate) async fn prepare_speech(
        &self,
        input: SpeechInput,
        reference: Option<ReferenceAudio>,
        retake_limit: Option<u32>,
    ) -> Result<NewJob, AppError> {
        let settings = self.db.runtime_settings().await?;
        let voice = match input.voice_run {
            Some(run) => Some(self.voice(run, input.voice_step).await?),
            None => None,
        };
        let steps = input
            .inference_timesteps
            .unwrap_or(settings.default_inference_timesteps);
        let description = input.voice_description.filter(|v| !v.trim().is_empty());
        let cfg = match input.cfg_value {
            Some(value) => value,
            None => self
                .plain_guidance(
                    voice.as_ref(),
                    input.provider.as_deref().unwrap_or(NATIVE_ID),
                    steps,
                    reference.is_some() || description.is_some(),
                )
                .await?
                .unwrap_or(settings.default_cfg_value),
        };
        let request = SynthesisRequest {
            voice,
            text: input.text,
            voice_description: description,
            reference,
            cfg_value: cfg,
            inference_timesteps: steps,
            // The low bits of a v7 UUID are random. Recorded so a result can be reproduced.
            seed: input
                .seed
                .unwrap_or_else(|| Uuid::now_v7().as_u128() as u32),
        };
        request.validate().map_err(AppError::Invalid)?;
        let (mut verification, unchecked_reason) =
            self.verification_plan(input.verify, &settings)?;
        if let (Some(plan), Some(limit)) = (&mut verification, retake_limit) {
            plan.max_regenerations = plan.max_regenerations.min(limit);
        }
        let provider = self.speech_provider(input.provider.as_deref())?;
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
        Ok(job)
    }

    /// How generated words will be checked, or why they will not be.
    fn verification_plan(
        &self,
        asked: Option<bool>,
        settings: &RuntimeSettings,
    ) -> Result<(Option<VerificationPlan>, Option<String>), AppError> {
        if !asked.unwrap_or(settings.verify_speech) {
            return Ok((None, Some("checking was turned off".to_string())));
        }
        match self.transcription_ready() {
            Ok(()) => Ok((
                Some(VerificationPlan {
                    max_regenerations: settings.max_regenerations,
                    names: Vec::new(),
                }),
                None,
            )),
            Err(reason) if asked == Some(true) => Err(AppError::Invalid(reason)),
            Err(reason) => Ok((None, Some(reason))),
        }
    }

    /// Never substitutes another engine silently: output differs between them.
    pub(crate) fn speech_provider(
        &self,
        wanted: Option<&str>,
    ) -> Result<&Arc<dyn SpeechProvider>, AppError> {
        let wanted = wanted.unwrap_or(NATIVE_ID);
        let provider = self
            .providers
            .iter()
            .find(|p| p.descriptor().id == wanted)
            .ok_or_else(|| AppError::Invalid(format!("unknown provider {wanted}")))?;
        provider.availability().map_err(AppError::Invalid)?;
        Ok(provider)
    }

    pub fn production_folder(&self, id: Uuid) -> PathBuf {
        production_dir(&self.config.productions_dir(), id)
    }

    pub(crate) async fn require_production(&self, id: Uuid) -> Result<Production, AppError> {
        self.db
            .production(id)
            .await?
            .ok_or_else(|| AppError::Invalid("no such production".into()))
    }

    /// Divides a book into passages. Nothing is generated until `render_production`.
    pub async fn create_production(&self, input: ProductionInput) -> Result<Production, AppError> {
        self.create_production_with_revision(input, None).await
    }

    pub(crate) async fn create_production_with_revision(
        &self,
        input: ProductionInput,
        revision: Option<CastRevision>,
    ) -> Result<Production, AppError> {
        let id = Uuid::now_v7();
        let folder = self.production_folder(id);
        let result = self.prepare_production(id, &folder, input, revision).await;
        if result.is_err() {
            let _ = tokio::fs::remove_dir_all(folder).await;
        }
        result
    }

    async fn prepare_production(
        &self,
        id: Uuid,
        folder: &Path,
        input: ProductionInput,
        revision: Option<CastRevision>,
    ) -> Result<Production, AppError> {
        let invalid = |message: &str| AppError::Invalid(message.into());
        if input.audio_only_reference && input.reference_sample_id.is_none() {
            return Err(invalid(
                "choose a reference clip for audio-only conditioning",
            ));
        }
        let book = self
            .db
            .book(input.book_id)
            .await?
            .ok_or_else(|| invalid("no such ebook"))?;
        let settings = self.db.runtime_settings().await?;
        let reuse = input.automatic
            && input.voice_run.is_none()
            && input.reference_sample_id.is_none()
            && input
                .voice_description
                .as_deref()
                .unwrap_or("")
                .trim()
                .is_empty();
        let saved = match book.series_id {
            Some(series) if reuse => self.db.series_narrator(series).await?,
            _ => None,
        };
        let voice = match (input.voice_run, saved) {
            (Some(run), _) => Some(self.voice(run, input.voice_step).await?),
            (None, Some((run, step))) => Some(self.voice(run, Some(step)).await?),
            _ => None,
        };
        let remember = if input.remember_series_voice {
            match (book.series_id, input.voice_run, &voice) {
                (Some(series), Some(run), Some(voice)) => Some((series, run, voice.step)),
                _ => {
                    return Err(invalid(
                        "choose a series and trained voice to save a series narrator",
                    ));
                }
            }
        } else {
            None
        };
        let (verification, _) = self.verification_plan(input.verify, &settings)?;
        let provider = self.speech_provider(input.provider.as_deref())?;
        let description = input
            .voice_description
            .map(|d| clean_name(&d))
            .filter(|d| !d.is_empty());

        let voiced = if input.character_voices.unwrap_or(input.automatic) {
            self.voiced_characters(&book).await?
        } else {
            HashMap::new()
        };
        let mut speaking: Vec<&Character> = Vec::new();
        let mut passages = Vec::new();
        for chapter in self.db.book_chapters(book.id).await? {
            if input
                .chapters
                .as_ref()
                .is_some_and(|wanted| !wanted.contains(&chapter.position))
            {
                continue;
            }
            let full = self.db.book_chapter(book.id, chapter.position).await?;
            let text = full.and_then(|c| c.text).unwrap_or_default();
            let quotes = if voiced.is_empty() {
                Vec::new()
            } else {
                self.db
                    .quotes(book.id, Some(chapter.position), false, 0, u32::MAX)
                    .await?
            };
            let mut spans: Vec<_> = quotes
                .iter()
                .filter_map(|q| {
                    let member = voiced.get(&q.character_id?)?;
                    let span =
                        usize::try_from(q.start_byte).ok()?..usize::try_from(q.end_byte).ok()?;
                    Some((span, member))
                })
                .collect();
            if voiced.values().any(has_recorded_reference) {
                for quote in find_quotes(&text) {
                    if quotes
                        .iter()
                        .any(|saved| saved.start_byte == quote.span.start as i64)
                    {
                        continue;
                    }
                    if let Some(name) = tagged_speaker(&text, &quote)
                        && let Some(member) = voiced.values().find(|voice| {
                            has_recorded_reference(voice) && voice.name.eq_ignore_ascii_case(name)
                        })
                    {
                        spans.push((quote.span, member));
                    }
                }
                spans.sort_by_key(|(span, _)| span.start);
            }
            let mut found = Vec::new();
            for piece in voiced_pieces(&text, &spans) {
                if let Some(member) = piece.speaker
                    && !speaking.iter().any(|s| s.name == member.name)
                {
                    speaking.push(member);
                }
                let speaker = piece.speaker.map(|m| m.name.clone());
                let mut cut = chunks(&text[piece.span], CHUNK_CHARS);
                if let Some(last) = cut.last_mut() {
                    last.ends_paragraph = piece.ends_paragraph;
                }
                found.extend(cut.into_iter().map(|c| (c, speaker.clone())));
            }
            let Some((first, _)) = found.first() else {
                continue;
            };
            let title = chapter
                .title
                .as_deref()
                .map(clean_name)
                .filter(|t| !t.is_empty());
            let position = chapter.position;
            // The heading is read out, unless the text already begins with it.
            if let Some(title) = &title
                && !first.text.to_lowercase().starts_with(&title.to_lowercase())
            {
                passages.push((position, title.clone(), title.clone(), true, None));
            }
            let name = title.unwrap_or_else(|| format!("Section {}", position + 1));
            passages.extend(
                found.into_iter().map(|(c, speaker)| {
                    (position, name.clone(), c.text, c.ends_paragraph, speaker)
                }),
            );
            if passages.len() > 100_000 {
                return Err(invalid("that is too much text for one production"));
            }
        }
        if passages.is_empty() {
            return Err(invalid("the chosen chapters hold no text"));
        }
        if input.character_voices == Some(true) && speaking.is_empty() {
            return Err(invalid(
                "none of the voiced characters speaks in the chosen chapters",
            ));
        }

        let mut cast = Vec::with_capacity(speaking.len());
        for (index, member) in speaking.into_iter().enumerate() {
            cast.push(self.snapshot_cast_voice(member, folder, index).await?);
        }
        let reference = match input.reference_sample_id {
            Some(sample) => Some(
                self.reference_from_sample(
                    sample,
                    input.consent,
                    input.audio_only_reference,
                    folder,
                )
                .await?,
            ),
            None => None,
        };
        // Nothing else would keep the narrator the same from one passage to the next.
        let narrator_voice = (voice.is_none() && reference.is_none()).then(|| CastVoice {
            name: "Narrator".into(),
            description: description.clone().unwrap_or_default(),
            reference_sample_id: None,
            reference: None,
            reference_variants: Default::default(),
            take: 0,
        });
        let credit = input
            .narrator
            .map(|n| clean_name(&n))
            .filter(|n| !n.is_empty())
            .or_else(|| {
                voice
                    .as_ref()
                    .and_then(|v| v.name.split(" · ").next().map(String::from))
            })
            .unwrap_or_else(|| "Synthetic voice".into());
        let plain_guidance = self
            .plain_guidance(
                voice.as_ref(),
                provider.descriptor().id,
                settings.default_inference_timesteps,
                reference.is_some() || description.is_some(),
            )
            .await?;
        // Names are said the same way throughout a series.
        let pronunciations = match book.series_id {
            Some(series) => self.series_pronunciations(series).await?,
            None => Vec::new(),
        };
        let mut draft_settings = ProductionSettings {
            book_id: Some(book.id),
            revision_of: None,
            provider: provider.descriptor().id.to_string(),
            model_revision: self.speech_model.revision.to_string(),
            voice,
            voice_description: description,
            reference,
            plain_guidance,
            cfg_value: settings.default_cfg_value,
            inference_timesteps: settings.default_inference_timesteps,
            seed: input
                .seed
                .unwrap_or_else(|| Uuid::now_v7().as_u128() as u32),
            verification,
            cast,
            narrator_voice,
            series_id: book.series_id,
            pronunciations,
        };
        let mut segments: Vec<Segment> = (0_i64..)
            .zip(passages)
            .map(
                |(position, (chapter, chapter_title, text, ends_paragraph, speaker))| Segment {
                    id: Uuid::now_v7(),
                    production_id: id,
                    position,
                    chapter,
                    chapter_title,
                    ends_paragraph,
                    text,
                    speaker,
                    status: "pending".into(),
                    audio: None,
                    duration_secs: None,
                    heard: None,
                    error: None,
                    takes_asked: 0,
                    review_note: None,
                    quality_issue: None,
                    original_text: None,
                },
            )
            .collect();
        if let Some(revision) = revision {
            revision
                .reuse(folder, &mut draft_settings, &mut segments)
                .await?;
        }
        let mut production = Production {
            id,
            title: input
                .title
                .map(|t| clean_name(&t))
                .filter(|t| !t.is_empty())
                .unwrap_or(book.title),
            author: book.authors.first().cloned(),
            narrator: credit,
            settings: serde_json::to_value(draft_settings)
                .map_err(|e| AppError::Invalid(e.to_string()))?,
            render_job: None,
            export_job: None,
            created_at: now_ms(),
        };
        self.db
            .insert_production(&mut production, &segments, input.automatic, remember)
            .await?;
        Ok(production)
    }

    /// The book's characters that have a voice, by id.
    async fn voiced_characters(
        &self,
        book: &LibraryBook,
    ) -> Result<HashMap<Uuid, Character>, AppError> {
        let cast = match book.series_id {
            Some(series) => self.db.characters(series).await?,
            None => Vec::new(),
        };
        Ok(cast
            .into_iter()
            .filter(|c| has_recorded_reference(c) || !c.voice_description.is_empty())
            .map(|c| (c.id, c))
            .collect())
    }

    async fn snapshot_cast_voice(
        &self,
        member: &Character,
        folder: &Path,
        index: usize,
    ) -> Result<CastVoice, AppError> {
        let default_sample = member.reference_sample_id.or_else(|| {
            Delivery::ALL
                .iter()
                .find_map(|delivery| member.reference_variants.get(delivery.key()).copied())
        });
        let mut voice = CastVoice {
            name: member.name.clone(),
            description: member.voice_description.clone(),
            reference_sample_id: default_sample,
            reference: None,
            reference_variants: Default::default(),
            take: 0,
        };
        if let Some(sample_id) = default_sample {
            let sample = self
                .character_reference_sample(sample_id, member.series_id)
                .await?;
            let path = folder.join(format!("cast-reference-{index}.flac"));
            voice.reference = Some(self.extract_reference(sample, path, false).await?);
        }
        for delivery in Delivery::ALL {
            if let Some(&sample_id) = member.reference_variants.get(delivery.key())
                && Some(sample_id) != default_sample
            {
                let sample = self
                    .character_reference_sample(sample_id, member.series_id)
                    .await?;
                let path = folder.join(format!("cast-reference-{index}-{}.flac", delivery.key()));
                let reference = self.extract_reference(sample, path, false).await?;
                voice.reference_variants.insert(delivery, reference);
            }
        }
        Ok(voice)
    }

    /// A training sample, copied into the production, to condition every passage on.
    async fn reference_from_sample(
        &self,
        sample_id: Uuid,
        consent: bool,
        audio_only: bool,
        folder: &Path,
    ) -> Result<ReferenceAudio, AppError> {
        let invalid = |message: &str| AppError::Invalid(message.into());
        if !consent {
            return Err(invalid(
                "confirm that you have the rights and the speaker's consent",
            ));
        }
        let sample = self
            .db
            .sample(sample_id)
            .await?
            .ok_or_else(|| invalid("no such sample"))?;
        self.extract_reference(sample, folder.join("reference.flac"), audio_only)
            .await
    }

    async fn extract_reference(
        &self,
        sample: nf_database::SampleRow,
        path: PathBuf,
        audio_only: bool,
    ) -> Result<ReferenceAudio, AppError> {
        let invalid = |message: &str| AppError::Invalid(message.into());
        let source = self
            .db
            .recording_files(sample.recording_id)
            .await?
            .into_iter()
            .find(|f| f.position == sample.file_position)
            .ok_or_else(|| invalid("the sample's recording is no longer in the library"))?;
        let tools = Ffmpeg::locate().map_err(|e| AppError::Invalid(e.to_string()))?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tools
            .extract_clip(
                Path::new(&source.path),
                sample.start_secs,
                sample.end_secs,
                &path,
                &self.stop,
            )
            .await
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        Ok(ReferenceAudio {
            path,
            transcript: (!audio_only).then(|| sample.corrected.unwrap_or(sample.text)),
            consent_confirmed: true,
        })
    }

    pub(crate) async fn unfinished_for(
        &self,
        kind: JobKind,
        production: Uuid,
    ) -> Result<Option<Job>, AppError> {
        Ok(self
            .db
            .unfinished_job(kind, "production_id", production)
            .await?)
    }

    /// Generates every passage that has no audio yet, including ones that failed before.
    pub async fn render_production(&self, id: Uuid) -> Result<Job, AppError> {
        self.queue_render(id, false).await
    }

    /// Pauses generation after the passage in progress; `render_production` resumes it.
    pub async fn pause_production(&self, id: Uuid) -> Result<Job, AppError> {
        self.require_production(id).await?;
        let job = self
            .unfinished_for(JobKind::ProductionRender, id)
            .await?
            .ok_or_else(|| AppError::Invalid("this audiobook is not being generated".into()))?;
        if job.status == JobStatus::Queued {
            return Err(AppError::Invalid(
                "generation has not started yet; cancel it instead".into(),
            ));
        }
        Ok(self.scheduler.pause(job.id).await?)
    }

    /// Designs the production's voices without generating passages, so they can be heard.
    pub async fn design_production_voices(&self, id: Uuid) -> Result<Job, AppError> {
        self.queue_render(id, true).await
    }

    pub(crate) async fn queue_render(&self, id: Uuid, voices_only: bool) -> Result<Job, AppError> {
        let invalid = |message: &str| AppError::Invalid(message.into());
        let _queueing = self.queueing.lock().await;
        let production = self.require_production(id).await?;
        self.speech_provider(production.settings["provider"].as_str())?;
        if voices_only
            && !production_settings(&production)?
                .designed_voices()
                .iter()
                .any(|voice| voice.voice.reference.is_none())
        {
            return Err(invalid("this production has no voices to design"));
        }
        if let Some(job) = self.unfinished_for(JobKind::ProductionRender, id).await? {
            // A full render designs the voices too; the reverse is not true.
            if !voices_only && job.params["voices_only"] == true {
                return Err(invalid("the voices are still being designed"));
            }
            return Ok(job);
        }
        // Resume a paused or interrupted render in place: an automatic export waits on that
        // job, and its parameters say how the production was started.
        if !voices_only
            && let Some(previous) = production.render_job
            && let Ok(job) = self.db.job(previous).await
            && job.status == JobStatus::Interrupted
            && job.params["voices_only"] != true
        {
            self.db.retry_failed_segments(id).await?;
            return Ok(self.scheduler.retry(previous).await?);
        }
        if !voices_only {
            self.db.retry_failed_segments(id).await?;
            if self.db.segment_counts(id).await?.pending == 0 {
                return Err(invalid("every passage already has audio"));
            }
        }
        let job = NewJob {
            // Finished passages are kept, so a retry continues.
            max_attempts: 2,
            ..NewJob::new(
                JobKind::ProductionRender,
                serde_json::json!({ "production_id": id, "voices_only": voices_only }),
            )
        };
        let job = self.scheduler.submit(job).await?;
        self.db.set_render_job(id, job.id).await?;
        Ok(job)
    }

    /// Discards one designed voice and the passages spoken in it; the next render draws it
    /// again. `None` if the production has no such voice.
    pub async fn redo_voice(&self, id: Uuid, key: &str) -> Result<Option<()>, AppError> {
        let _queueing = self.queueing.lock().await;
        let production = self.require_production(id).await?;
        for kind in [JobKind::ProductionRender, JobKind::ProductionExport] {
            if self.unfinished_for(kind, id).await?.is_some() {
                return Err(AppError::Invalid("stop its job first".into()));
            }
        }
        let mut settings = production_settings(&production)?;
        let folder = self.production_folder(id).join("segments");
        let Some(old_clip) = settings
            .designed_voices()
            .iter()
            .find(|d| d.key == key)
            .map(|d| (d.clip(&folder), d.voice.reference.is_some()))
        else {
            return Ok(None);
        };
        let (old_clip, recorded) = old_clip;
        if recorded {
            return Err(AppError::Invalid(
                "this voice uses a recording chosen in the series cast".into(),
            ));
        }
        let Some(speaker) = settings.draw_again(key) else {
            return Ok(None);
        };
        let settings =
            serde_json::to_value(settings).map_err(|e| AppError::Invalid(e.to_string()))?;
        let discarded = self
            .db
            .redo_speaker(id, &settings, speaker.as_deref())
            .await?;
        for path in discarded
            .iter()
            .map(|name| folder.join(name))
            .chain([old_clip])
        {
            let _ = tokio::fs::remove_file(path).await;
        }
        Ok(Some(()))
    }

    pub async fn export_production(&self, id: Uuid, format: &str) -> Result<Job, AppError> {
        let _queueing = self.queueing.lock().await;
        self.require_production(id).await?;
        if !FORMATS.contains(&format) {
            return Err(AppError::Invalid(
                "the format must be m4b, mp3 or flac".into(),
            ));
        }
        let counts = self.db.segment_counts(id).await?;
        if counts.pending > 0 || counts.failed > 0 {
            return Err(AppError::Invalid(format!(
                "{} passages have no audio yet",
                counts.pending + counts.failed
            )));
        }
        if let Some(job) = self.unfinished_for(JobKind::ProductionExport, id).await? {
            return Ok(job);
        }
        let params = serde_json::json!({ "production_id": id, "format": format });
        let job = self
            .scheduler
            .submit(NewJob::new(JobKind::ProductionExport, params))
            .await?;
        self.db.set_export_job(id, job.id).await?;
        Ok(job)
    }

    /// Asks for another take of one passage, with new text if given.
    pub async fn redo_segment(
        &self,
        production: Uuid,
        segment: Uuid,
        text: Option<String>,
    ) -> Result<Option<Segment>, AppError> {
        let found = self.db.segment(segment).await?;
        let Some(old) = found.filter(|s| s.production_id == production) else {
            return Ok(None);
        };
        let text = text
            .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|t| *t != old.text);
        if let Some(text) = &text
            && (text.is_empty() || text.chars().count() > MAX_TEXT_CHARS)
        {
            return Err(AppError::Invalid(format!(
                "a passage needs 1 to {MAX_TEXT_CHARS} characters"
            )));
        }
        self.db.redo_segment(segment, text.as_deref()).await?;
        if let Some(audio) = old.audio {
            let path = self
                .production_folder(production)
                .join("segments")
                .join(audio);
            let _ = tokio::fs::remove_file(path).await;
        }
        // The new take is generated and the book exported again without being asked. The
        // passage is already marked, so a refusal here leaves it for the next render.
        if let Err(error) = self.queue_update(production).await {
            tracing::warn!(%error, "could not queue generation after a redo");
        }
        Ok(self.db.segment(segment).await?)
    }

    pub async fn delete_production(&self, id: Uuid) -> Result<bool, AppError> {
        let _queueing = self.queueing.lock().await;
        if self.db.production(id).await?.is_none() {
            return Ok(false);
        }
        for kind in [JobKind::ProductionRender, JobKind::ProductionExport] {
            if self.unfinished_for(kind, id).await?.is_some() {
                return Err(AppError::Invalid("cancel its job first".into()));
            }
        }
        let folder = self.production_folder(id);
        if folder.is_dir() {
            tokio::fs::remove_dir_all(&folder).await?;
        }
        Ok(self.db.delete_production(id).await?)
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
        if build.narration_only && build.text_source != TextSource::Ebook {
            return Err(invalid(
                "excluding quoted training passages requires a linked ebook",
            ));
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

    async fn unfinished_export(&self, dataset_id: Uuid) -> Result<Option<Job>, AppError> {
        Ok(self
            .db
            .unfinished_job(JobKind::DatasetExport, "dataset_id", dataset_id)
            .await?)
    }

    /// Refuses to touch a dataset's folder while a training run is reading it.
    async fn not_training_from(&self, dataset_id: Uuid) -> Result<(), AppError> {
        for run in self.db.training_runs().await? {
            if run.dataset_id == dataset_id && self.unfinished_training(run.id).await?.is_some() {
                return Err(AppError::Invalid(format!(
                    "\"{}\" is training from this dataset; cancel it first",
                    run.name
                )));
            }
        }
        Ok(())
    }

    /// Refuses to read or remove a dataset's folder while it is being written.
    pub(crate) async fn not_exporting(&self, dataset_id: Uuid) -> Result<(), AppError> {
        match self.unfinished_export(dataset_id).await? {
            Some(_) => Err(AppError::Invalid(
                "this dataset is being exported; wait for it or cancel it".into(),
            )),
            None => Ok(()),
        }
    }

    pub async fn submit_export(&self, dataset_id: Uuid) -> Result<Job, AppError> {
        // Held across the checks and the insert: two exports would share one folder.
        let _queueing = self.queueing.lock().await;
        self.db
            .dataset(dataset_id)
            .await?
            .ok_or_else(|| AppError::Invalid("no such dataset".into()))?;
        if let Some(job) = self.unfinished_export(dataset_id).await? {
            return Ok(job);
        }
        self.not_training_from(dataset_id).await?;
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
        let _queueing = self.queueing.lock().await;
        let dataset = self
            .db
            .dataset(dataset_id)
            .await?
            .ok_or_else(|| invalid("no such dataset"))?;
        let narrator = dataset
            .narrator
            .clone()
            .ok_or_else(|| invalid("this dataset has no narrator; build it again"))?;
        self.require_consent(&narrator).await?;
        let exported = export_dir(&self.config.datasets_dir(), &dataset);
        if dataset.exported_at.is_none() || !exported.join("train.jsonl").is_file() {
            return Err(invalid("export the dataset first"));
        }
        self.not_exporting(dataset_id).await?;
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
        self.require_consent(&run.narrator).await?;
        let reached = self
            .training_checkpoints(&run)
            .first()
            .map_or(0, |c| c.step);
        if u64::from(reached) >= run.config["steps"].as_u64().unwrap_or(u64::MAX) {
            return Err(invalid("this run has already finished"));
        }
        self.not_exporting(run.dataset_id).await?;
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
        let _queueing = self.queueing.lock().await;
        let Some(dataset) = self.db.dataset(id).await? else {
            return Ok(false);
        };
        self.not_training_from(id).await?;
        self.not_exporting(id).await?;
        if !self.db.delete_dataset(id).await? {
            return Ok(false);
        }
        let datasets = self.config.datasets_dir();
        let export = export_dir(&datasets, &dataset);
        // An export that was cut off leaves its part-written folder beside the target.
        let mut partial = export.clone().into_os_string();
        partial.push(".partial");
        for folder in [export.clone(), PathBuf::from(partial)] {
            if folder.is_dir()
                && let Err(error) = tokio::fs::remove_dir_all(&folder).await
            {
                tracing::warn!(%error, "could not delete a dataset export");
            }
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
        // Held across the check and the insert: two downloads would write one file.
        let _queueing = self.queueing.lock().await;
        if let Some(job) = self.db.unfinished_job(kind, "model_id", model_id).await? {
            return Ok(job);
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
