//! Transcribing recordings, building datasets from transcript and ebook, and exporting them
//! in the official VoxCPM training format.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use nf_audio::{AudioError, Ffmpeg};
use nf_core::{Job, JobKind, ResourceRequirements, now_ms};
use nf_database::{Dataset, Db, RecordingChapter, SampleFilter, SampleRow};
use nf_datasets::{SegmentOptions, Silence, SpokenWord, segment, snap_to_silence};
use nf_models::{ModelError, ModelSpec, ModelStore};
use nf_providers::{ProviderError, TimedWord, TranscribeOptions, Transcriber};
use nf_scheduler::{JobContext, JobError, JobHandler};
use nf_workers::Update;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

/// Long chapters are transcribed in pieces; neighbours overlap so no word is cut in half.
const WINDOW_SECS: f64 = 600.0;
const OVERLAP_SECS: f64 = 10.0;
/// Quieter than this counts as a pause when placing cuts.
const SILENCE_DB: f64 = -40.0;
const MIN_SILENCE_SECS: f64 = 0.08;
/// Whole chapters are held out for validation: one in this many.
const VALIDATION_EVERY: usize = 10;

#[derive(Debug, Serialize, Deserialize)]
pub struct TranscribeParams {
    pub recording_id: Uuid,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BuildParams {
    pub name: String,
    pub recording_ids: Vec<Uuid>,
    pub options: SegmentOptions,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ExportParams {
    pub dataset_id: Uuid,
}

fn fail(error: impl std::fmt::Display) -> JobError {
    JobError::fatal(error.to_string())
}

fn audio_error(error: AudioError) -> JobError {
    match error {
        AudioError::Cancelled => JobError::Cancelled,
        other => fail(other),
    }
}

fn parse<T: serde::de::DeserializeOwned>(context: &JobContext) -> Result<T, JobError> {
    serde_json::from_value(context.job.params.clone())
        .map_err(|e| JobError::fatal(format!("invalid job parameters: {e}")))
}

/// The `(start, end)` pieces a chapter is transcribed in.
fn windows(start: f64, end: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut from = start;
    loop {
        let to = (from + WINDOW_SECS).min(end);
        out.push((from, to));
        if to >= end {
            return out;
        }
        from = to - OVERLAP_SECS;
    }
}

/// Appends one window's words, giving each overlap half to the window that heard it whole.
fn merge(words: &mut Vec<TimedWord>, next: Vec<TimedWord>, window_start: f64, first: bool) {
    let boundary = window_start + if first { 0.0 } else { OVERLAP_SECS / 2.0 };
    let middle = |w: &TimedWord| (w.start_secs + w.end_secs) / 2.0;
    words.retain(|w| first || middle(w) < boundary);
    words.extend(next.into_iter().filter(|w| first || middle(w) >= boundary));
}

pub struct RecordingTranscribe {
    pub db: Db,
    pub models: ModelStore,
    pub model: &'static ModelSpec,
    pub transcriber: Arc<dyn Transcriber>,
    pub temp_dir: PathBuf,
}

impl RecordingTranscribe {
    async fn chapter(
        &self,
        context: &JobContext,
        model_dir: &Path,
        source: &Path,
        chapter: &RecordingChapter,
        work: &Path,
    ) -> Result<Vec<TimedWord>, JobError> {
        let tools = Ffmpeg::locate().map_err(audio_error)?;
        let mut words = Vec::new();
        for (index, (start, end)) in windows(chapter.start_secs, chapter.end_secs)
            .into_iter()
            .enumerate()
        {
            let clip = work.join("window.wav");
            tools
                .extract_speech_input(source, start, end, &clip, &context.cancel)
                .await
                .map_err(audio_error)?;
            let mut ignore = |_: Update| {};
            let options = TranscribeOptions {
                // Skipping silence stops the recognizer inventing words in long pauses.
                skip_silence: true,
            };
            let heard = self
                .transcriber
                .transcribe(
                    &clip,
                    model_dir,
                    options,
                    context.job.id,
                    &context.cancel,
                    &mut ignore,
                )
                .await
                .map_err(|e| match e {
                    e if e.is_cancelled() => JobError::Cancelled,
                    e @ ProviderError::Worker(_) => JobError::Failed {
                        retryable: e.is_retryable(),
                        message: e.to_string(),
                    },
                    other => fail(other),
                })?;
            // Times become relative to the file, which is what the library refers to.
            let shifted = heard
                .words
                .into_iter()
                .map(|w| TimedWord {
                    start_secs: w.start_secs + start,
                    end_secs: w.end_secs + start,
                    ..w
                })
                .collect();
            merge(&mut words, shifted, start, index == 0);
        }
        Ok(words)
    }
}

#[async_trait]
impl JobHandler for RecordingTranscribe {
    fn kind(&self) -> JobKind {
        JobKind::RecordingTranscribe
    }

    async fn requirements(&self, _job: &Job) -> ResourceRequirements {
        let vram_mib = if self.transcriber.is_loaded() {
            1024
        } else {
            self.transcriber.estimated_vram_mib()
        };
        ResourceRequirements {
            gpu: true,
            vram_mib,
        }
    }

    async fn run(&self, context: JobContext) -> Result<Value, JobError> {
        let params: TranscribeParams = parse(&context)?;
        let id = params.recording_id;
        self.db
            .recording(id)
            .await
            .map_err(fail)?
            .ok_or_else(|| fail("the recording is no longer in the library"))?;
        let files = self.db.recording_files(id).await.map_err(fail)?;
        let chapters = self.db.recording_chapters(id).await.map_err(fail)?;
        let done: Vec<i64> = self
            .db
            .transcripts(id, self.model.revision)
            .await
            .map_err(fail)?
            .into_iter()
            .map(|(position, _)| position)
            .collect();

        context
            .progress(0.0, "checking the transcription model")
            .await;
        let model_dir = self
            .models
            .ensure_verified(self.model, &context.cancel, |_, _| {})
            .await
            .map_err(|e| match e {
                ModelError::Cancelled => JobError::Cancelled,
                other => fail(other),
            })?;

        let work = self.temp_dir.join(context.job.id.to_string());
        tokio::fs::create_dir_all(&work).await.map_err(fail)?;
        let total: f64 = chapters.iter().map(|c| c.end_secs - c.start_secs).sum();
        let mut finished = 0.0;
        let outcome = async {
            let mut words_total = 0;
            for chapter in &chapters {
                let length = chapter.end_secs - chapter.start_secs;
                if !done.contains(&chapter.position) {
                    context
                        .progress(
                            finished / total.max(1.0),
                            &format!(
                                "transcribing chapter {} of {}",
                                chapter.position + 1,
                                chapters.len()
                            ),
                        )
                        .await;
                    let file = files
                        .iter()
                        .find(|f| f.position == chapter.file_position)
                        .ok_or_else(|| fail("a chapter refers to a missing file"))?;
                    let source = PathBuf::from(&file.path);
                    if !source.is_file() {
                        return Err(JobError::fatal(format!("{} is missing", file.path)));
                    }
                    let words = self
                        .chapter(&context, &model_dir, &source, chapter, &work)
                        .await?;
                    words_total += words.len();
                    let json = serde_json::to_string(&words).map_err(fail)?;
                    self.db
                        .save_transcript(id, chapter.position, &json, self.model.revision)
                        .await
                        .map_err(fail)?;
                }
                finished += length;
            }
            Ok(json!({
                "recording_id": id,
                "chapters": chapters.len(),
                "already_done": done.len(),
                "new_words": words_total,
                "audio_secs": total,
            }))
        }
        .await;
        let _ = tokio::fs::remove_dir_all(&work).await;
        outcome
    }
}

/// Which `(recording, chapter)` pairs are held out, chosen without chance so that a rebuild
/// gives the same split. Adjacent clips are never divided between the two.
fn validation_chapters(chapters: &[(Uuid, i64)]) -> Vec<(Uuid, i64)> {
    let mut held: Vec<(Uuid, i64)> = chapters
        .iter()
        .skip(VALIDATION_EVERY - 1)
        .step_by(VALIDATION_EVERY)
        .copied()
        .collect();
    if held.is_empty() && chapters.len() > 1 {
        held.extend(chapters.last().copied());
    }
    held
}

pub struct DatasetBuild {
    pub db: Db,
    pub model: &'static ModelSpec,
}

#[async_trait]
impl JobHandler for DatasetBuild {
    fn kind(&self) -> JobKind {
        JobKind::DatasetBuild
    }

    async fn requirements(&self, _job: &Job) -> ResourceRequirements {
        ResourceRequirements::default()
    }

    async fn run(&self, context: JobContext) -> Result<Value, JobError> {
        let params: BuildParams = parse(&context)?;
        let dataset_id = Uuid::now_v7();
        let mut rows: Vec<SampleRow> = Vec::new();
        let mut sources = Vec::new();
        let mut chapter_keys: Vec<(Uuid, i64)> = Vec::new();

        for (index, &recording_id) in params.recording_ids.iter().enumerate() {
            if context.cancel.is_cancelled() {
                return Err(JobError::Cancelled);
            }
            context
                .progress(
                    index as f64 / params.recording_ids.len() as f64,
                    "aligning text and audio",
                )
                .await;
            let recording = self
                .db
                .recording(recording_id)
                .await
                .map_err(fail)?
                .ok_or_else(|| fail("a recording is no longer in the library"))?;
            let book_id = recording.book_id.ok_or_else(|| {
                JobError::fatal(format!("link an ebook to \"{}\" first", recording.title))
            })?;
            let chapters = self
                .db
                .recording_chapters(recording_id)
                .await
                .map_err(fail)?;
            let transcripts: HashMap<i64, String> = self
                .db
                .transcripts(recording_id, self.model.revision)
                .await
                .map_err(fail)?
                .into_iter()
                .collect();
            if transcripts.len() < chapters.len() {
                return Err(JobError::fatal(format!(
                    "\"{}\" is not fully transcribed yet",
                    recording.title
                )));
            }
            let mut spoken = Vec::new();
            for chapter in &chapters {
                let words: Vec<TimedWord> = transcripts
                    .get(&chapter.position)
                    .map(|j| serde_json::from_str(j))
                    .transpose()
                    .map_err(fail)?
                    .unwrap_or_default();
                spoken.extend(words.into_iter().map(|w| SpokenWord {
                    text: w.text,
                    file: chapter.file_position as u32,
                    chapter: chapter.position as u32,
                    start_secs: w.start_secs,
                    end_secs: w.end_secs,
                    confidence: w.confidence,
                }));
                chapter_keys.push((recording_id, chapter.position));
            }
            let mut sections = Vec::new();
            for chapter in self.db.book_chapters(book_id).await.map_err(fail)? {
                let full = self
                    .db
                    .book_chapter(book_id, chapter.position)
                    .await
                    .map_err(fail)?;
                sections.push(full.and_then(|c| c.text).unwrap_or_default());
            }
            let options = params.options;
            // Alignment is CPU work that can take a while on a long book.
            let (sentences, mut samples) =
                tokio::task::spawn_blocking(move || segment(&sections, &spoken, options))
                    .await
                    .map_err(fail)?;

            context
                .progress(
                    index as f64 / params.recording_ids.len() as f64,
                    "finding pauses",
                )
                .await;
            let tools = Ffmpeg::locate().map_err(audio_error)?;
            let mut silences: Vec<Vec<Silence>> = Vec::new();
            for file in self.db.recording_files(recording_id).await.map_err(fail)? {
                let source = PathBuf::from(&file.path);
                silences.push(
                    tools
                        .silences(&source, SILENCE_DB, MIN_SILENCE_SECS, &context.cancel)
                        .await
                        .map_err(audio_error)?,
                );
            }
            snap_to_silence(&mut samples, &silences);

            let book = self
                .db
                .book(book_id)
                .await
                .map_err(fail)?
                .ok_or_else(|| fail("the linked ebook is gone"))?;
            let files = self.db.recording_files(recording_id).await.map_err(fail)?;
            sources.push(json!({
                "recording_id": recording_id,
                "title": recording.title,
                "audio_sha256": files.iter().map(|f| f.sha256.as_str()).collect::<Vec<_>>(),
                "book_id": book_id,
                "book_sha256": book.sha256,
                "transcription_revision": self.model.revision,
                "sentences": sentences.len(),
                "sentences_found": sentences.iter().filter(|s| s.time.is_some()).count(),
            }));
            for sample in samples {
                let rejection = sample
                    .rejection
                    .and_then(|r| serde_json::to_value(r).ok())
                    .and_then(|v| v.as_str().map(String::from));
                rows.push(SampleRow {
                    id: Uuid::now_v7(),
                    dataset_id,
                    position: rows.len() as i64,
                    recording_id,
                    section: i64::from(sample.section),
                    chapter: i64::from(sample.chapter),
                    file_position: i64::from(sample.file),
                    start_secs: sample.start_secs,
                    end_secs: sample.end_secs,
                    text: sample.text,
                    heard: sample.heard,
                    corrected: None,
                    differences: serde_json::to_value(sample.differences).map_err(fail)?,
                    confidence: sample.confidence,
                    included: rejection.is_none(),
                    rejection,
                    split: "train".into(),
                });
            }
        }
        if rows.is_empty() {
            return Err(fail(
                "no sentence of the book was found in the audio; check that the right ebook is linked",
            ));
        }
        let held = validation_chapters(&chapter_keys);
        for row in &mut rows {
            if held.contains(&(row.recording_id, row.chapter)) {
                row.split = "validation".into();
            }
        }
        let included = rows.iter().filter(|r| r.included).count();
        let dataset = Dataset {
            id: dataset_id,
            name: params.name,
            options: serde_json::to_value(params.options).map_err(fail)?,
            sources: Value::Array(sources),
            created_at: now_ms(),
            exported_at: None,
            samples: 0,
            included: 0,
            included_secs: 0.0,
            validation_secs: 0.0,
        };
        self.db
            .insert_dataset(&dataset, &rows)
            .await
            .map_err(fail)?;
        Ok(json!({
            "dataset_id": dataset_id,
            "samples": rows.len(),
            "included": included,
            "validation_chapters": held.len(),
        }))
    }
}

pub struct DatasetExport {
    pub db: Db,
    pub datasets_dir: PathBuf,
}

impl DatasetExport {
    async fn write(
        &self,
        context: &JobContext,
        dataset_id: Uuid,
        staging: &Path,
    ) -> Result<(usize, usize), JobError> {
        let tools = Ffmpeg::locate().map_err(audio_error)?;
        tokio::fs::create_dir_all(staging.join("audio"))
            .await
            .map_err(fail)?;
        let dataset = self.db.require_dataset(dataset_id).await.map_err(fail)?;
        let mut files: HashMap<Uuid, Vec<String>> = HashMap::new();
        let mut manifests = [String::new(), String::new()];
        let mut counts = [0_usize, 0];
        let mut offset = 0;
        loop {
            let batch = self
                .db
                .samples(dataset_id, SampleFilter::Included, offset, 200)
                .await
                .map_err(fail)?;
            if batch.is_empty() {
                break;
            }
            offset += batch.len() as u32;
            for sample in batch {
                if let Entry::Vacant(slot) = files.entry(sample.recording_id) {
                    let found = self
                        .db
                        .recording_files(sample.recording_id)
                        .await
                        .map_err(fail)?;
                    if found.is_empty() {
                        return Err(fail("a source recording was removed from the library"));
                    }
                    slot.insert(found.into_iter().map(|f| f.path).collect());
                }
                let source = files[&sample.recording_id]
                    .get(sample.file_position as usize)
                    .ok_or_else(|| fail("a sample refers to a missing file"))?;
                let name = format!("audio/{:06}.flac", sample.position);
                tools
                    .extract_clip(
                        Path::new(source),
                        sample.start_secs,
                        sample.end_secs,
                        &staging.join(&name),
                        &context.cancel,
                    )
                    .await
                    .map_err(audio_error)?;
                let line = json!({
                    "audio": name,
                    "text": sample.corrected.as_deref().unwrap_or(&sample.text),
                    "duration": sample.end_secs - sample.start_secs,
                });
                let split = usize::from(sample.split == "validation");
                manifests[split].push_str(&format!("{line}\n"));
                counts[split] += 1;
                context
                    .progress(
                        f64::from(offset) / dataset.included.max(1) as f64,
                        "writing audio clips",
                    )
                    .await;
            }
        }
        for (name, content) in ["train.jsonl", "validation.jsonl"].iter().zip(&manifests) {
            tokio::fs::write(staging.join(name), content)
                .await
                .map_err(fail)?;
        }
        let card = json!({
            "dataset_id": dataset.id,
            "name": dataset.name,
            "options": dataset.options,
            "sources": dataset.sources,
            "train_clips": counts[0],
            "validation_clips": counts[1],
            "audio": "FLAC, mono, source sample rate; paths are relative to this folder",
            "exported_at": now_ms(),
        });
        let card = serde_json::to_string_pretty(&card).map_err(fail)?;
        tokio::fs::write(staging.join("dataset.json"), card)
            .await
            .map_err(fail)?;
        Ok((counts[0], counts[1]))
    }
}

#[async_trait]
impl JobHandler for DatasetExport {
    fn kind(&self) -> JobKind {
        JobKind::DatasetExport
    }

    async fn requirements(&self, _job: &Job) -> ResourceRequirements {
        ResourceRequirements::default()
    }

    async fn run(&self, context: JobContext) -> Result<Value, JobError> {
        let params: ExportParams = parse(&context)?;
        let target = self.datasets_dir.join(params.dataset_id.to_string());
        // Written beside the target and swapped in, so a failure keeps the previous export.
        let staging = target.with_extension("partial");
        let _ = tokio::fs::remove_dir_all(&staging).await;
        let written = self.write(&context, params.dataset_id, &staging).await;
        let (train, validation) = match written {
            Ok(counts) => counts,
            Err(error) => {
                let _ = tokio::fs::remove_dir_all(&staging).await;
                return Err(error);
            }
        };
        if target.exists() {
            tokio::fs::remove_dir_all(&target).await.map_err(fail)?;
        }
        tokio::fs::rename(&staging, &target).await.map_err(fail)?;
        self.db
            .mark_exported(params.dataset_id)
            .await
            .map_err(fail)?;
        Ok(json!({
            "dataset_id": params.dataset_id,
            "path": crate::library::display_path(&target),
            "train_clips": train,
            "validation_clips": validation,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start: f64) -> TimedWord {
        TimedWord {
            text: text.into(),
            start_secs: start,
            end_secs: start + 0.4,
            confidence: None,
        }
    }

    #[test]
    fn long_chapters_are_cut_into_overlapping_windows() {
        assert_eq!(windows(0.0, 30.0), [(0.0, 30.0)]);
        assert_eq!(
            windows(100.0, 1_500.0),
            [(100.0, 700.0), (690.0, 1_290.0), (1_280.0, 1_500.0)]
        );
    }

    #[test]
    fn words_in_an_overlap_are_taken_once() {
        let mut words = Vec::new();
        merge(
            &mut words,
            vec![word("a", 1.0), word("b", 592.0), word("cu", 599.5)],
            0.0,
            true,
        );
        // The second window starts at 590 and hears "b" and the whole of "cut".
        merge(
            &mut words,
            vec![word("b", 592.0), word("cut", 599.6), word("d", 700.0)],
            590.0,
            false,
        );
        let texts: Vec<_> = words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, ["a", "b", "cut", "d"]);
    }

    #[test]
    fn whole_chapters_are_held_out_deterministically() {
        let id = Uuid::nil();
        let chapters: Vec<_> = (0..25).map(|c| (id, c)).collect();
        assert_eq!(validation_chapters(&chapters), [(id, 9), (id, 19)]);
        assert_eq!(validation_chapters(&chapters[..3]), [(id, 2)]);
        assert!(validation_chapters(&chapters[..1]).is_empty());
    }
}
