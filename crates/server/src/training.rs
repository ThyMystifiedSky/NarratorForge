//! LoRA training runs: a durable job around the official trainer. Everything a run produces
//! lives under its narrator's name.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use nf_core::training::TrainingConfig;
use nf_core::{Job, JobKind, ResourceRequirements};
use nf_database::{Db, TrainingMetric, TrainingRun};
use nf_models::{ModelError, ModelSpec, ModelStore};
use nf_providers::{LoraTrainer, ProviderError, SpeechProvider, TrainingPaths, Transcriber};
use nf_scheduler::{JobContext, JobError, JobHandler};
use nf_workers::Update;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::datasets::{export_dir, folder_name};

/// Free memory a run needs, measured on an RTX 5090 with some spare: PyTorch allocated at most
/// 17.3 GiB at a batch of 2 and 21.1 GiB at 4, plus its context.
fn estimated_vram_mib(batch_size: u64) -> u64 {
    if batch_size <= 2 {
        21 * 1024
    } else {
        24 * 1024
    }
}
/// Metrics are written in groups, so the database is not touched dozens of times a second.
const METRIC_BATCH: usize = 40;

#[derive(Debug, Serialize, Deserialize)]
pub struct TrainingParams {
    pub run_id: Uuid,
}

/// `<voices>/<narrator>/<name>-<id>`: checkpoints, logs and settings of one run.
pub(crate) fn run_dir(voices_dir: &Path, run: &TrainingRun) -> PathBuf {
    let id = run.id.simple().to_string();
    voices_dir.join(folder_name(&run.narrator)).join(format!(
        "{}-{}",
        folder_name(&run.name),
        &id[id.len() - 8..]
    ))
}

#[derive(Debug, Serialize)]
pub struct Checkpoint {
    pub step: u32,
    pub path: String,
}

/// The saved steps of a run, newest first.
pub(crate) fn checkpoints(run_dir: &Path) -> Vec<Checkpoint> {
    let Ok(entries) = std::fs::read_dir(run_dir.join("checkpoints")) else {
        return Vec::new();
    };
    let mut found: Vec<Checkpoint> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let step = name.strip_prefix("step_")?.parse().ok()?;
            entry
                .path()
                .join("lora_weights.safetensors")
                .is_file()
                .then(|| Checkpoint {
                    step,
                    path: crate::library::display_path(&entry.path()),
                })
        })
        .collect();
    found.sort_by_key(|c| std::cmp::Reverse(c.step));
    found
}

fn fail(error: impl std::fmt::Display) -> JobError {
    JobError::fatal(error.to_string())
}

pub struct LoraTraining {
    pub db: Db,
    pub models: ModelStore,
    pub model: &'static ModelSpec,
    pub trainer: Arc<LoraTrainer>,
    pub providers: Vec<Arc<dyn SpeechProvider>>,
    pub transcriber: Arc<dyn Transcriber>,
    pub datasets_dir: PathBuf,
    pub voices_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl LoraTraining {
    async fn train(&self, context: &JobContext, run: &TrainingRun) -> Result<Value, JobError> {
        let config: TrainingConfig = serde_json::from_value(run.config.clone()).map_err(fail)?;
        let dataset = self
            .db
            .dataset(run.dataset_id)
            .await
            .map_err(fail)?
            .ok_or_else(|| fail("the dataset of this run was deleted"))?;
        let dataset_dir = export_dir(&self.datasets_dir, &dataset);
        if !dataset_dir.join("train.jsonl").is_file() {
            return Err(fail("export the dataset again; its files are missing"));
        }
        context.progress(0.0, "checking the speech model").await;
        let model_dir = self
            .models
            .ensure_verified(self.model, &context.cancel, |_, _| {})
            .await
            .map_err(|e| match e {
                ModelError::Cancelled => JobError::Cancelled,
                other => fail(other),
            })?;
        // Training takes the whole GPU.
        for provider in &self.providers {
            provider.unload().await;
        }
        self.transcriber.unload().await;

        let output = run_dir(&self.voices_dir, run);
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel::<TrainingMetric>();
        let (db, run_id) = (self.db.clone(), run.id);
        let writer = tokio::spawn(async move {
            let mut batch = Vec::with_capacity(METRIC_BATCH);
            while receiver.recv_many(&mut batch, METRIC_BATCH).await > 0 {
                if let Err(error) = db.save_training_metrics(run_id, &batch).await {
                    tracing::warn!(%error, "could not store training metrics");
                }
                batch.clear();
            }
        });

        let progress = context.progress_channel();
        let mut on_update = |update: Update| match update {
            Update::Progress { fraction, message } => progress.send(fraction, message),
            Update::Metric { name, value, step } => {
                if let (Some((split, name)), Some(step)) = (name.split_once('/'), step) {
                    // The receiver outlives this closure.
                    let _ = sender.send(TrainingMetric {
                        split: split.into(),
                        name: name.into(),
                        step: step as i64,
                        value,
                    });
                }
            }
            Update::Log { message, .. } => tracing::info!("trainer: {message}"),
        };
        let paths = TrainingPaths {
            model_dir: &model_dir,
            dataset_dir: &dataset_dir,
            output_dir: &output,
            cache_dir: &self.cache_dir,
        };
        let outcome = self
            .trainer
            .train(
                paths,
                config,
                context.job.id,
                &context.cancel,
                &mut on_update,
            )
            .await;
        drop(sender);
        let _ = writer.await;
        progress.finish().await;

        let report = outcome.map_err(|e| match e {
            e if e.is_cancelled() => JobError::Cancelled,
            e @ ProviderError::Worker(_) => JobError::Failed {
                retryable: false,
                message: e.to_string(),
            },
            other => fail(other),
        })?;
        Ok(json!({ "run_id": run.id, "report": report }))
    }
}

#[async_trait]
impl JobHandler for LoraTraining {
    fn kind(&self) -> JobKind {
        JobKind::LoraTraining
    }

    async fn requirements(&self, job: &Job) -> ResourceRequirements {
        let run = match serde_json::from_value::<TrainingParams>(job.params.clone()) {
            Ok(params) => self.db.training_run(params.run_id).await.ok().flatten(),
            Err(_) => None,
        };
        let batch = run.and_then(|r| r.config["batch_size"].as_u64());
        // Memory held by our own idle models is released before training starts.
        let mut reclaimable: u64 = self
            .providers
            .iter()
            .filter(|p| p.is_loaded())
            .map(|p| p.descriptor().estimated_vram_mib)
            .sum();
        if self.transcriber.is_loaded() {
            reclaimable += self.transcriber.estimated_vram_mib();
        }
        ResourceRequirements {
            gpu: true,
            vram_mib: estimated_vram_mib(batch.unwrap_or(u64::MAX))
                .saturating_sub(reclaimable)
                .max(1),
        }
    }

    async fn run(&self, context: JobContext) -> Result<Value, JobError> {
        let params: TrainingParams = serde_json::from_value(context.job.params.clone())
            .map_err(|e| JobError::fatal(format!("invalid job parameters: {e}")))?;
        let run = self
            .db
            .training_run(params.run_id)
            .await
            .map_err(fail)?
            .ok_or_else(|| fail("the training run was deleted"))?;
        self.train(&context, &run).await
    }
}
