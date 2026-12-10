//! Transcribing recordings, building datasets from transcript and ebook, and exporting them
//! in the official VoxCPM training format.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::{StreamExt, TryStreamExt, stream};
use nf_audio::{AudioError, Ffmpeg};
use nf_characters::find_quotes;
use nf_core::{Job, JobKind, ResourceRequirements, now_ms};
use nf_database::{Dataset, Db, Recording, RecordingChapter, SampleFilter, SampleRow};
use nf_datasets::{
    SegmentOptions, Silence, SpokenWord, segment, segment_transcript, snap_to_silence,
};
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
/// Most clips cut at once. Each is its own short FFmpeg process, mostly waiting to start.
const MAX_PARALLEL_CLIPS: usize = 16;

#[derive(Debug, Serialize, Deserialize)]
pub struct TranscribeParams {
    pub recording_id: Uuid,
}

/// Where sample text comes from. The ebook is the better source; the transcript is for
/// narration whose ebook is not available, and is never chosen silently.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextSource {
    #[default]
    Ebook,
    Transcript,
}

impl TextSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ebook => "ebook",
            Self::Transcript => "transcript",
        }
    }
}

/// The narrator all the recordings share, or why there is none. Spelling may differ in case.
pub(crate) fn common_narrator(recordings: &[Recording]) -> Result<String, String> {
    let mut found: Option<&str> = None;
    for recording in recordings {
        let narrator = recording
            .narrator
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .ok_or_else(|| format!("set the narrator of \"{}\" first", recording.title))?;
        match found {
            Some(first) if first.to_lowercase() != narrator.to_lowercase() => {
                return Err(format!(
                    "a dataset is for one narrator, but these are read by {first} and {narrator}"
                ));
            }
            Some(_) => {}
            None => found = Some(narrator),
        }
    }
    found
        .map(String::from)
        .ok_or_else(|| "no recordings were chosen".into())
}

/// A name made safe to use as one folder on Windows and Linux.
pub(crate) fn folder_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_.,'".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let cleaned = cleaned.trim_matches([' ', '.']);
    let stem = cleaned.split('.').next().unwrap_or_default().trim();
    let reserved = ["con", "prn", "aux", "nul"].contains(&stem.to_lowercase().as_str())
        || (stem.len() == 4
            && (stem[..3].eq_ignore_ascii_case("com") || stem[..3].eq_ignore_ascii_case("lpt"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    match cleaned {
        "" => "unnamed".into(),
        _ if reserved => format!("_{cleaned}"),
        _ => cleaned.into(),
    }
}

/// `<datasets>/<narrator>/<name>-<id>`, so each voice's training data is kept together.
pub(crate) fn export_dir(datasets_dir: &Path, dataset: &Dataset) -> PathBuf {
    match &dataset.narrator {
        Some(narrator) => {
            let id = dataset.id.simple().to_string();
            // The end of a version 7 UUID is its random part.
            let short = &id[id.len() - 8..];
            datasets_dir
                .join(folder_name(narrator))
                .join(format!("{}-{short}", folder_name(&dataset.name)))
        }
        None => datasets_dir.join(dataset.id.to_string()),
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BuildParams {
    pub name: String,
    #[serde(default)]
    pub text_source: TextSource,
    /// Hold back quoted ebook passages from training while preserving validation.
    #[serde(default)]
    pub narration_only: bool,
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
                ..TranscribeOptions::default()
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
        // Long recordings are decoded in batches, which was measured to take 7.1 GiB with the
        // model, more than checking a clip does.
        let vram_mib = if self.transcriber.is_loaded() {
            4 * 1024
        } else {
            8 * 1024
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
        let mut quoted_rows = Vec::new();

        let mut recordings = Vec::with_capacity(params.recording_ids.len());
        for &id in &params.recording_ids {
            recordings.push(
                self.db
                    .recording(id)
                    .await
                    .map_err(fail)?
                    .ok_or_else(|| fail("a recording is no longer in the library"))?,
            );
        }
        let narrator = common_narrator(&recordings).map_err(fail)?;

        for (index, recording) in recordings.iter().enumerate() {
            let recording_id = recording.id;
            if context.cancel.is_cancelled() {
                return Err(JobError::Cancelled);
            }
            context
                .progress(
                    index as f64 / recordings.len() as f64,
                    "preparing text and audio",
                )
                .await;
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
            let options = params.options;
            let mut source = json!({
                "recording_id": recording_id,
                "title": recording.title,
                "transcription_revision": self.model.revision,
            });
            // Alignment is CPU work that can take a while on a long book.
            let mut samples = match params.text_source {
                TextSource::Ebook => {
                    let book_id = recording.book_id.ok_or_else(|| {
                        JobError::fatal(format!("link an ebook to \"{}\" first", recording.title))
                    })?;
                    let book = self
                        .db
                        .book(book_id)
                        .await
                        .map_err(fail)?
                        .ok_or_else(|| fail("the linked ebook is gone"))?;
                    let mut sections = Vec::new();
                    for chapter in self.db.book_chapters(book_id).await.map_err(fail)? {
                        let full = self
                            .db
                            .book_chapter(book_id, chapter.position)
                            .await
                            .map_err(fail)?;
                        sections.push(full.and_then(|c| c.text).unwrap_or_default());
                    }
                    let narration_only = params.narration_only;
                    let (sentences, samples, quoted) = tokio::task::spawn_blocking(move || {
                        let (sentences, samples) = segment(&sections, &spoken, options);
                        let mut quoted = Vec::new();
                        if narration_only {
                            let quotes: Vec<_> =
                                sections.iter().map(|text| find_quotes(text)).collect();
                            for (index, sample) in samples.iter().enumerate() {
                                if let Some(span) = &sample.ebook_span {
                                    let ranges = &quotes[sample.section as usize];
                                    let at = ranges
                                        .partition_point(|quote| quote.span.end <= span.start);
                                    if ranges
                                        .get(at)
                                        .is_some_and(|quote| quote.span.start < span.end)
                                    {
                                        quoted.push(index);
                                    }
                                }
                            }
                        }
                        (sentences, samples, quoted)
                    })
                    .await
                    .map_err(fail)?;
                    quoted_rows.extend(quoted.into_iter().map(|index| rows.len() + index));
                    source["book_id"] = json!(book_id);
                    source["book_sha256"] = json!(book.sha256);
                    source["sentences"] = json!(sentences.len());
                    source["sentences_found"] =
                        json!(sentences.iter().filter(|s| s.time.is_some()).count());
                    samples
                }
                TextSource::Transcript => tokio::task::spawn_blocking(move || {
                    spoken
                        .chunk_by(|a, b| a.chapter == b.chapter)
                        .flat_map(|chapter| segment_transcript(chapter, options))
                        .collect()
                })
                .await
                .map_err(fail)?,
            };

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

            let files = self.db.recording_files(recording_id).await.map_err(fail)?;
            source["audio_sha256"] = json!(files.iter().map(|f| &f.sha256).collect::<Vec<_>>());
            sources.push(source);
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
            return Err(fail(match params.text_source {
                TextSource::Ebook => {
                    "no sentence of the book was found in the audio; check that the right ebook is linked"
                }
                TextSource::Transcript => "the transcript holds no sentences",
            }));
        }
        let held = validation_chapters(&chapter_keys);
        for row in &mut rows {
            if held.contains(&(row.recording_id, row.chapter)) {
                row.split = "validation".into();
            }
        }
        for index in quoted_rows {
            let row = &mut rows[index];
            if row.included && row.split == "train" {
                row.included = false;
                row.rejection = Some("quoted_training".into());
            }
        }
        let included = rows.iter().filter(|r| r.included).count();
        let mut options = serde_json::to_value(params.options).map_err(fail)?;
        if params.narration_only {
            options["narration_only"] = json!(true);
        }
        let dataset = Dataset {
            id: dataset_id,
            name: params.name,
            narrator: Some(narrator.clone()),
            text_source: params.text_source.as_str().into(),
            options,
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
            "narrator": narrator,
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
        let mut written = 0_u32;
        let parallel = std::thread::available_parallelism()
            .map_or(4, std::num::NonZeroUsize::get)
            .min(MAX_PARALLEL_CLIPS);
        loop {
            let batch = self
                .db
                .samples(dataset_id, SampleFilter::Included, false, offset, 200)
                .await
                .map_err(fail)?;
            if batch.is_empty() {
                break;
            }
            offset += batch.len() as u32;
            for sample in &batch {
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
            }
            // Each cut owns what it needs, so several can run at once.
            let mut cuts = Vec::with_capacity(batch.len());
            for sample in batch {
                let source = files[&sample.recording_id]
                    .get(sample.file_position as usize)
                    .ok_or_else(|| fail("a sample refers to a missing file"))?;
                let source = PathBuf::from(source);
                let name = format!("audio/{:06}.flac", sample.position);
                let target = staging.join(&name);
                let (tools, cancel) = (tools.clone(), context.cancel.clone());
                cuts.push(async move {
                    tools
                        .extract_clip(
                            &source,
                            sample.start_secs,
                            sample.end_secs,
                            &target,
                            &cancel,
                        )
                        .await
                        .map_err(audio_error)?;
                    Ok::<_, JobError>((name, sample))
                });
            }
            // Several at once, but finished in order, so the manifests do not depend on timing.
            let mut cuts = stream::iter(cuts).buffered(parallel);
            while let Some((name, sample)) = cuts.try_next().await? {
                let line = json!({
                    "audio": name,
                    "text": sample.corrected.as_deref().unwrap_or(&sample.text),
                    "duration": sample.end_secs - sample.start_secs,
                });
                let split = usize::from(sample.split == "validation");
                manifests[split].push_str(&format!(
                    "{line}
"
                ));
                counts[split] += 1;
                written += 1;
                context
                    .progress(
                        f64::from(written) / dataset.included.max(1) as f64,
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
            "narrator": dataset.narrator,
            "text_source": dataset.text_source,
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
        let dataset = self
            .db
            .require_dataset(params.dataset_id)
            .await
            .map_err(fail)?;
        let target = export_dir(&self.datasets_dir, &dataset);
        // Written beside the target and swapped in, so a failure keeps the previous export.
        let mut staging = target.clone().into_os_string();
        staging.push(".partial");
        let staging = PathBuf::from(staging);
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
    fn narrator_names_become_single_safe_folders() {
        assert_eq!(folder_name("Ada MacKenna"), "Ada MacKenna");
        assert_eq!(folder_name("Zoë O'Brien, Jr."), "Zoë O'Brien, Jr");
        assert_eq!(folder_name("../..\\etc"), "_.._etc");
        assert_eq!(folder_name(".."), "unnamed");
        assert_eq!(folder_name("CON"), "_CON");
        assert_eq!(folder_name("com1.txt"), "_com1.txt");
        assert_eq!(folder_name("Conrad"), "Conrad");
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
