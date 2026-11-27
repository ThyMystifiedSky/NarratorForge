//! What each job kind actually does.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use nf_core::speech::SynthesisRequest;
use nf_core::{Event, Job, JobKind, ResourceRequirements, now_ms};
use nf_database::{Db, Generation};
use nf_hardware::GpuMonitor;
use nf_models::{ModelError, ModelSpec, ModelStore};
use nf_providers::{ProviderError, SpeechProvider, SynthesisOutcome};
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
}

fn model_error(error: ModelError) -> JobError {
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
    })
}

pub struct SpeechSynthesis {
    pub db: Db,
    pub models: ModelStore,
    pub model: &'static ModelSpec,
    pub providers: Vec<Arc<dyn SpeechProvider>>,
    pub hardware: Arc<GpuMonitor>,
    pub artifacts_dir: PathBuf,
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

    async fn generate(
        &self,
        context: &JobContext,
        params: &SynthesisParams,
        model_dir: &Path,
        partial: &Path,
    ) -> Result<SynthesisOutcome, JobError> {
        let provider = self
            .provider(&params.provider)
            .ok_or_else(|| JobError::fatal(format!("unknown provider {}", params.provider)))?;
        // This job holds the exclusive GPU slot, so no other engine is mid-request.
        for other in &self.providers {
            if other.descriptor().id != params.provider {
                other.unload().await;
            }
        }
        let progress = context.progress_channel();
        let events = context.events().clone();
        let job_id = context.job.id;
        let mut on_update = |update: Update| match update {
            Update::Progress { fraction, message } => progress.send(fraction, message),
            Update::Log { level, message } => {
                events.publish(Event::WorkerLog {
                    job_id: Some(job_id),
                    level,
                    message,
                });
            }
            Update::Metric { .. } => {}
        };
        let outcome = provider
            .synthesize(
                &params.request,
                model_dir,
                partial,
                job_id,
                &context.cancel,
                &mut on_update,
            )
            .await;
        progress.finish().await;
        outcome.map_err(provider_error)
    }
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
        let vram_mib = if target.is_some_and(|p| p.is_loaded()) {
            LOADED_HEADROOM_MIB
        } else {
            let estimate = target.map_or(0, |p| p.descriptor().estimated_vram_mib);
            estimate
                .saturating_sub(reclaimable)
                .max(LOADED_HEADROOM_MIB)
        };
        ResourceRequirements {
            gpu: true,
            vram_mib,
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
            .ensure_verified(self.model, &context.cancel, report)
            .await;
        sender.finish().await;
        let model_dir = model_dir.map_err(model_error)?;

        let generation_id = Uuid::now_v7();
        let relative = format!("audio/{generation_id}.wav");
        let target = self.artifacts_dir.join(&relative);
        let partial = target.with_extension("wav.partial");

        let before = self.hardware.primary().map(|g| g.memory_used_mib);
        let mut peak = DevicePeak::default();
        let outcome = tokio::select! {
            outcome = self.generate(&context, &params, &model_dir, &partial) => outcome,
            () = self.watch_device(&mut peak) => Err(JobError::fatal("GPU sampling stopped")),
        };

        // Publish the file only once it is known to be a good WAV.
        let published = async {
            let outcome = outcome?;
            let (sample_rate, channels, duration) = wav_info(&partial).map_err(JobError::fatal)?;
            if sample_rate != self.model.sample_rate {
                return Err(JobError::fatal(format!(
                    "expected {} Hz audio, got {sample_rate} Hz",
                    self.model.sample_rate
                )));
            }
            tokio::fs::rename(&partial, &target)
                .await
                .map_err(|e| JobError::fatal(format!("could not store audio: {e}")))?;
            Ok((outcome, sample_rate, channels, duration))
        }
        .await;
        let (outcome, sample_rate, channels, duration) = match published {
            Ok(value) => value,
            Err(error) => {
                let _ = tokio::fs::remove_file(&partial).await;
                return Err(error);
            }
        };

        let metrics = json!({
            "cold_start": outcome.cold_start,
            "load_seconds": outcome.cold_start.then_some(outcome.model.load_seconds),
            "generate_seconds": outcome.report.generate_seconds,
            "real_time_factor": outcome.report.generate_seconds / duration,
            "peak_allocated_mib": outcome.report.peak_allocated_mib,
            "peak_reserved_mib": outcome.report.peak_reserved_mib,
            "peak_amplitude": outcome.report.peak_amplitude,
            "first_audio_seconds": outcome.report.first_audio_seconds,
            "device_used_before_mib": before,
            "device_used_peak_mib": peak.used_mib,
            "device_utilization_peak_percent": peak.utilization_percent,
            "device": outcome.model.device,
            "dtype": outcome.model.dtype,
            "audio_vae_dtype": outcome.model.audio_vae_dtype,
            "torch_version": outcome.model.torch_version,
            "cuda_version": outcome.model.cuda_version,
            "voxcpm_version": outcome.model.voxcpm_version,
            "torch_compile": outcome.model.torch_compile,
        });
        let generation = Generation {
            id: generation_id,
            job_id: context.job.id,
            provider: params.provider.clone(),
            model_id: params.model_id.clone(),
            model_revision: params.model_revision.clone(),
            request: serde_json::to_value(&params.request)
                .map_err(|e| JobError::fatal(e.to_string()))?,
            audio_path: relative,
            sample_rate,
            channels,
            duration_secs: duration,
            metrics,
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

pub struct ModelDownload {
    pub models: ModelStore,
    pub model: &'static ModelSpec,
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
        let sender = context.progress_channel();
        let report = throttled(&sender, "fetching");
        let result = self
            .models
            .download(self.model, &context.cancel, report)
            .await;
        sender.finish().await;
        let path = result.map_err(model_error)?;
        Ok(json!({ "path": path, "revision": self.model.revision }))
    }
}

pub struct ModelVerify {
    pub models: ModelStore,
    pub model: &'static ModelSpec,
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
        let sender = context.progress_channel();
        let report = throttled(&sender, "verifying");
        let result = self
            .models
            .verify(self.model, &context.cancel, report)
            .await;
        sender.finish().await;
        let path = result.map_err(model_error)?;
        Ok(json!({ "path": path, "revision": self.model.revision }))
    }
}
