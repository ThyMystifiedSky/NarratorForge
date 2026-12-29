//! What each job kind actually does.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use nf_core::speech::SynthesisRequest;
use nf_core::verify::{Take, Verification, VerificationStatus, compare};
use nf_core::{Event, Job, JobKind, ResourceRequirements, now_ms};
use nf_database::{Db, Generation};
use nf_hardware::GpuMonitor;
use nf_models::{ModelError, ModelSpec, ModelStore};
use nf_providers::{
    ProviderError, SpeechProvider, SynthesisOutcome, TranscribeOptions, Transcriber, Transcription,
};
use nf_scheduler::{JobContext, JobError, JobHandler, ProgressSender};
use nf_workers::Update;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

/// Free VRAM to require when the model is already resident.
const LOADED_HEADROOM_MIB: u64 = 1024;

#[derive(Debug, Serialize, Deserialize)]
pub struct SynthesisParams {
    pub provider: String,
    pub model_id: String,
    pub model_revision: String,
    pub request: SynthesisRequest,
    /// Present when the audio is to be transcribed and checked.
    #[serde(default)]
    pub verification: Option<VerificationPlan>,
    /// Why it will not be checked, when `verification` is absent.
    #[serde(default)]
    pub unchecked_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationPlan {
    pub max_regenerations: u32,
    /// Names the text uses, given to the recognizer so it spells them the book's way.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
}

pub(crate) fn model_error(error: ModelError) -> JobError {
    match error {
        ModelError::Cancelled => JobError::Cancelled,
        other => JobError::Failed {
            retryable: matches!(other, ModelError::Download { .. }),
            message: other.to_string(),
        },
    }
}

fn provider_error(error: ProviderError) -> JobError {
    if error.is_cancelled() {
        JobError::Cancelled
    } else {
        JobError::Failed {
            retryable: error.is_retryable(),
            message: error.to_string(),
        }
    }
}

/// Reports model hashing or download progress without writing on every chunk.
/// Call `finish` on the sender after the closure is dropped.
fn throttled<'a>(sender: &'a ProgressSender, verb: &'static str) -> impl FnMut(f64, &str) + 'a {
    let mut last = -1.0_f64;
    move |fraction: f64, file: &str| {
        if fraction - last >= 0.01 || fraction >= 1.0 {
            last = fraction;
            sender.send(fraction, format!("{verb} {file}"));
        }
    }
}

/// The job result for a stored generation.
fn summary(generation: &Generation) -> Value {
    json!({
        "generation_id": generation.id,
        "duration_secs": generation.duration_secs,
        "sample_rate": generation.sample_rate,
        "metrics": generation.metrics,
        "verification": generation.verification,
    })
}

pub struct SpeechSynthesis {
    pub db: Db,
    pub models: ModelStore,
    pub model: &'static ModelSpec,
    pub providers: Vec<Arc<dyn SpeechProvider>>,
    pub transcriber: Arc<dyn Transcriber>,
    pub transcription_model: &'static ModelSpec,
    pub hardware: Arc<GpuMonitor>,
    pub artifacts_dir: PathBuf,
    /// Leave progress to the caller, which is doing something larger.
    pub quiet: bool,
}

#[derive(Debug, Default, Clone, Copy)]
struct DevicePeak {
    used_mib: Option<u64>,
    utilization_percent: Option<u32>,
}

impl SpeechSynthesis {
    fn provider(&self, id: &str) -> Option<&Arc<dyn SpeechProvider>> {
        self.providers.iter().find(|p| p.descriptor().id == id)
    }

    /// Samples whole-device figures, which include other applications on the GPU.
    async fn watch_device(&self, peak: &mut DevicePeak) {
        loop {
            if let Some(gpu) = self.hardware.primary() {
                peak.used_mib = peak.used_mib.max(Some(gpu.memory_used_mib));
                peak.utilization_percent =
                    peak.utilization_percent.max(gpu.gpu_utilization_percent);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// Synthesizes one take into `partial` and checks that it is a usable WAV.
    async fn generate(
        &self,
        context: &JobContext,
        provider: &Arc<dyn SpeechProvider>,
        request: &SynthesisRequest,
        model_dir: &Path,
        partial: &Path,
    ) -> Result<Candidate, JobError> {
        let progress = context.progress_channel();
        let events = context.events().clone();
        let job_id = context.job.id;
        let mut on_update = |update: Update| match update {
            Update::Progress { fraction, message } => {
                if !self.quiet {
                    progress.send(fraction, message);
                }
            }
            Update::Log { level, message } => {
                events.publish(Event::WorkerLog {
                    job_id: Some(job_id),
                    level,
                    message,
                });
            }
            Update::Metric { .. } => {}
        };
        let before = self.hardware.primary().map(|g| g.memory_used_mib);
        let mut peak = DevicePeak::default();
        let outcome = tokio::select! {
            outcome = provider.synthesize(
                request, model_dir, partial, job_id, &context.cancel, &mut on_update,
            ) => outcome.map_err(provider_error),
            () = self.watch_device(&mut peak) => Err(JobError::fatal("GPU sampling stopped")),
        };
        progress.finish().await;
        let outcome = outcome?;

        let (sample_rate, channels, duration) = wav_info(partial).map_err(JobError::fatal)?;
        if sample_rate != self.model.sample_rate {
            return Err(JobError::fatal(format!(
                "expected {} Hz audio, got {sample_rate} Hz",
                self.model.sample_rate
            )));
        }
        Ok(Candidate {
            issue: None,
            partial: partial.to_path_buf(),
            seed: request.seed,
            outcome,
            sample_rate,
            channels,
            duration,
            device_before_mib: before,
            peak,
        })
    }

    async fn transcribe(
        &self,
        context: &JobContext,
        model_dir: &Path,
        audio: &Path,
        names: &[String],
    ) -> Result<Transcription, ProviderError> {
        let progress = context.progress_channel();
        let mut on_update = |update: Update| {
            if let Update::Progress { fraction, message } = update
                && !self.quiet
            {
                progress.send(fraction, message);
            }
        };
        let result = self
            .transcriber
            .transcribe(
                audio,
                model_dir,
                TranscribeOptions {
                    hotwords: (!names.is_empty()).then(|| names.join(" ")),
                    ..TranscribeOptions::default()
                },
                context.job.id,
                &context.cancel,
                &mut on_update,
            )
            .await;
        progress.finish().await;
        result
    }

    /// Generates takes until one says what the text says or the retake budget is spent,
    /// and returns the one to keep. `partials` collects every file written, for cleanup.
    pub(crate) async fn best_take(
        &self,
        context: &JobContext,
        params: &SynthesisParams,
        model_dir: &Path,
        target: &Path,
        partials: &mut Vec<PathBuf>,
        checks: Option<&crate::quality::ClipChecks>,
    ) -> Result<(Candidate, Verification), JobError> {
        let provider = self
            .provider(&params.provider)
            .ok_or_else(|| JobError::fatal(format!("unknown provider {}", params.provider)))?;
        // This job holds the exclusive GPU slot, so no other engine is mid-request.
        for other in &self.providers {
            if other.descriptor().id != params.provider {
                other.unload().await;
            }
        }

        let mut unchecked = params
            .unchecked_reason
            .clone()
            .unwrap_or_else(|| "checking was not requested".into());
        let mut checker = None;
        if params.verification.is_some() {
            let sender = context.progress_channel();
            let report = throttled(&sender, "verifying");
            let found = self
                .models
                .worker_dir(self.transcription_model, &context.cancel, report)
                .await;
            sender.finish().await;
            match found {
                Ok(dir) => checker = Some(dir),
                Err(ModelError::Cancelled) => return Err(JobError::Cancelled),
                Err(error) => unchecked = error.to_string(),
            }
        }
        // Retakes only make sense when something can judge them.
        let retakes = match (&params.verification, &checker) {
            (Some(plan), Some(_)) => plan.max_regenerations,
            _ => 0,
        };

        let mut takes: Vec<Take> = Vec::new();
        let mut best: Option<Candidate> = None;
        let mut kept = 0;
        for attempt in 0..=retakes {
            let mut request = params.request.clone();
            // Distinct and reproducible: the stored request carries the kept take's seed.
            request.seed = request.seed.wrapping_add(attempt);
            let partial = target.with_extension(format!("take{attempt}.wav.partial"));
            partials.push(partial.clone());
            let mut candidate = match self
                .generate(context, provider, &request, model_dir, &partial)
                .await
            {
                Ok(candidate) => candidate,
                // A failed retake does not discard the audio already generated.
                Err(JobError::Failed { .. }) if best.is_some() => break,
                Err(error) => return Err(error),
            };
            let Some(checker_dir) = &checker else {
                return Ok((candidate, Verification::not_checked(unchecked)));
            };
            let names = params.verification.as_ref().map_or(&[][..], |p| &p.names);
            let heard = match self
                .transcribe(context, checker_dir, &candidate.partial, names)
                .await
            {
                Ok(transcription) => {
                    candidate.issue = checks.and_then(|c| {
                        c.check_audio(&params.request.text, &transcription, &candidate.partial)
                    });
                    transcription.text
                }
                Err(error) if error.is_cancelled() => return Err(JobError::Cancelled),
                Err(error) if best.is_none() => {
                    let reason = format!("transcription failed: {error}");
                    return Ok((candidate, Verification::not_checked(reason)));
                }
                Err(_) => break,
            };
            let mut comparison = compare(&params.request.text, &heard);
            comparison.passed &= candidate.issue.is_none();
            let closer = takes.get(kept).is_none_or(|current| {
                // A silent transcript can tie a recognizable but imperfect word.
                let score = |errors: usize, has_issue: bool| errors + usize::from(has_issue) * 2;
                (
                    score(comparison.errors(), candidate.issue.is_some()),
                    comparison.heard_words == 0,
                ) < (
                    score(
                        current.comparison.errors(),
                        best.as_ref().is_some_and(|take| take.issue.is_some()),
                    ),
                    current.comparison.heard_words == 0,
                )
            });
            takes.push(Take {
                seed: candidate.seed,
                heard,
                comparison,
            });
            if comparison.passed || closer {
                kept = takes.len() - 1;
                best = Some(candidate);
            }
            if comparison.passed {
                break;
            }
        }
        let status = if takes.get(kept).is_some_and(|t| t.comparison.passed) {
            VerificationStatus::Passed
        } else {
            VerificationStatus::NeedsReview
        };
        let best = best.ok_or_else(|| JobError::fatal("no audio was generated"))?;
        let verification = Verification {
            status,
            reason: None,
            takes,
            kept,
        };
        Ok((best, verification))
    }

    /// The full transcription of existing audio, words timed. `None` when nothing can hear it.
    pub(crate) async fn hear(
        &self,
        context: &JobContext,
        audio: &Path,
        names: &[String],
    ) -> Result<Option<Transcription>, JobError> {
        let checker = match self
            .models
            .worker_dir(self.transcription_model, &context.cancel, |_, _| {})
            .await
        {
            Ok(dir) => dir,
            Err(ModelError::Cancelled) => return Err(JobError::Cancelled),
            Err(_) => return Ok(None),
        };
        match self.transcribe(context, &checker, audio, names).await {
            Ok(transcription) => Ok(Some(transcription)),
            Err(error) if error.is_cancelled() => Err(JobError::Cancelled),
            Err(_) => Ok(None),
        }
    }
}

/// A take on disk that has not been published yet.
pub(crate) struct Candidate {
    pub(crate) issue: Option<nf_core::verify::QualityIssue>,
    pub(crate) partial: PathBuf,
    seed: u32,
    outcome: SynthesisOutcome,
    sample_rate: u32,
    channels: u16,
    pub(crate) duration: f64,
    device_before_mib: Option<u64>,
    peak: DevicePeak,
}

fn wav_info(path: &Path) -> Result<(u32, u16, f64), String> {
    let reader = hound::WavReader::open(path).map_err(|e| format!("invalid audio output: {e}"))?;
    let spec = reader.spec();
    let duration = f64::from(reader.duration()) / f64::from(spec.sample_rate.max(1));
    if reader.duration() == 0 {
        return Err("the audio output is empty".into());
    }
    Ok((spec.sample_rate, spec.channels, duration))
}

#[async_trait]
impl JobHandler for SpeechSynthesis {
    fn kind(&self) -> JobKind {
        JobKind::SpeechSynthesis
    }

    async fn requirements(&self, job: &Job) -> ResourceRequirements {
        let wanted = job.params["provider"].as_str().unwrap_or_default();
        let target = self.provider(wanted);
        // Memory held by the other engine is released before this one loads.
        let reclaimable: u64 = self
            .providers
            .iter()
            .filter(|p| p.is_loaded() && p.descriptor().id != wanted)
            .map(|p| p.descriptor().estimated_vram_mib)
            .sum();
        let mut needed = if target.is_some_and(|p| p.is_loaded()) {
            0
        } else {
            target.map_or(0, |p| p.descriptor().estimated_vram_mib)
        };
        if job.params["verification"].is_object() && !self.transcriber.is_loaded() {
            needed += self.transcriber.estimated_vram_mib();
        }
        ResourceRequirements {
            gpu: true,
            vram_mib: needed.saturating_sub(reclaimable).max(LOADED_HEADROOM_MIB),
        }
    }

    async fn run(&self, context: JobContext) -> Result<Value, JobError> {
        let params: SynthesisParams = serde_json::from_value(context.job.params.clone())
            .map_err(|e| JobError::fatal(format!("invalid job parameters: {e}")))?;
        params.request.validate().map_err(JobError::fatal)?;
        // A crash after the audio was recorded but before the job finished must not redo it.
        let existing = self.db.generation_for_job(context.job.id).await;
        if let Some(done) = existing.map_err(|e| JobError::fatal(e.to_string()))? {
            return Ok(summary(&done));
        }
        if params.model_revision != self.model.revision {
            return Err(JobError::fatal(
                "this job was created for a different model revision; submit it again",
            ));
        }

        let sender = context.progress_channel();
        let report = throttled(&sender, "verifying");
        let model_dir = self
            .models
            .worker_dir(self.model, &context.cancel, report)
            .await;
        sender.finish().await;
        let model_dir = model_dir.map_err(model_error)?;

        let generation_id = Uuid::now_v7();
        let relative = format!("audio/{generation_id}.wav");
        let target = self.artifacts_dir.join(&relative);

        // Publish only the chosen take; every other file is removed whatever happens.
        let mut partials = Vec::new();
        let chosen = async {
            let (best, verification) = self
                .best_take(&context, &params, &model_dir, &target, &mut partials, None)
                .await?;
            tokio::fs::rename(&best.partial, &target)
                .await
                .map_err(|e| JobError::fatal(format!("could not store audio: {e}")))?;
            Ok::<_, JobError>((best, verification))
        }
        .await;
        for partial in &partials {
            let _ = tokio::fs::remove_file(partial).await;
        }
        let (best, verification) = chosen?;
        let (outcome, duration) = (&best.outcome, best.duration);

        let metrics = json!({
            "cold_start": outcome.cold_start,
            "load_seconds": outcome.cold_start.then_some(outcome.model.load_seconds),
            "generate_seconds": outcome.report.generate_seconds,
            "real_time_factor": outcome.report.generate_seconds / duration,
            "peak_allocated_mib": outcome.report.peak_allocated_mib,
            "peak_reserved_mib": outcome.report.peak_reserved_mib,
            "peak_amplitude": outcome.report.peak_amplitude,
            "first_audio_seconds": outcome.report.first_audio_seconds,
            "device_used_before_mib": best.device_before_mib,
            "device_used_peak_mib": best.peak.used_mib,
            "device_utilization_peak_percent": best.peak.utilization_percent,
            "device": outcome.model.device,
            "dtype": outcome.model.dtype,
            "audio_vae_dtype": outcome.model.audio_vae_dtype,
            "torch_version": outcome.model.torch_version,
            "cuda_version": outcome.model.cuda_version,
            "voxcpm_version": outcome.model.voxcpm_version,
            "torch_compile": outcome.model.torch_compile,
        });
        let mut request = params.request.clone();
        request.seed = best.seed;
        let generation = Generation {
            id: generation_id,
            job_id: context.job.id,
            provider: params.provider.clone(),
            model_id: params.model_id.clone(),
            model_revision: params.model_revision.clone(),
            request: serde_json::to_value(&request).map_err(|e| JobError::fatal(e.to_string()))?,
            audio_path: relative,
            sample_rate: best.sample_rate,
            channels: best.channels,
            duration_secs: duration,
            metrics,
            verification: Some(
                serde_json::to_value(&verification).map_err(|e| JobError::fatal(e.to_string()))?,
            ),
            created_at: now_ms(),
        };
        if let Err(error) = self.db.insert_generation(&generation).await {
            let _ = tokio::fs::remove_file(&target).await;
            return Err(JobError::fatal(format!(
                "could not record the generation: {error}"
            )));
        }
        context.events().publish(Event::GenerationCreated {
            generation_id,
            job_id: context.job.id,
        });
        Ok(summary(&generation))
    }
}

fn requested_model(
    models: &[&'static ModelSpec],
    job: &Job,
) -> Result<&'static ModelSpec, JobError> {
    let id = job.params["model_id"].as_str().unwrap_or_default();
    models
        .iter()
        .copied()
        .find(|m| m.id == id)
        .ok_or_else(|| JobError::fatal(format!("unknown model {id}")))
}

pub struct ModelDownload {
    pub store: ModelStore,
    pub models: Vec<&'static ModelSpec>,
}

#[async_trait]
impl JobHandler for ModelDownload {
    fn kind(&self) -> JobKind {
        JobKind::ModelDownload
    }

    async fn requirements(&self, _job: &Job) -> ResourceRequirements {
        ResourceRequirements::default()
    }

    async fn run(&self, context: JobContext) -> Result<Value, JobError> {
        let model = requested_model(&self.models, &context.job)?;
        let sender = context.progress_channel();
        let report = throttled(&sender, "fetching");
        let result = self.store.download(model, &context.cancel, report).await;
        sender.finish().await;
        let path = result.map_err(model_error)?;
        Ok(json!({ "path": path, "revision": model.revision }))
    }
}

pub struct ModelVerify {
    pub store: ModelStore,
    pub models: Vec<&'static ModelSpec>,
}

#[async_trait]
impl JobHandler for ModelVerify {
    fn kind(&self) -> JobKind {
        JobKind::ModelVerify
    }

    async fn requirements(&self, _job: &Job) -> ResourceRequirements {
        ResourceRequirements::default()
    }

    async fn run(&self, context: JobContext) -> Result<Value, JobError> {
        let model = requested_model(&self.models, &context.job)?;
        let sender = context.progress_channel();
        let report = throttled(&sender, "verifying");
        let result = self.store.verify(model, &context.cancel, report).await;
        sender.finish().await;
        let path = result.map_err(model_error)?;
        Ok(json!({ "path": path, "revision": model.revision }))
    }
}
