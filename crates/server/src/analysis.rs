//! Series, characters and dialogue attribution by a language model.

use std::sync::Arc;

use async_trait::async_trait;
use nf_characters::{
    KnownCharacter, Roster, find_quotes, parse_reply, reply_schema, resolve, speaker_name,
    system_prompt, tagged_speaker, user_prompt, windows,
};
use nf_core::speech::MAX_VOICE_DESCRIPTION_CHARS;
use nf_core::{Job, JobKind, ResourceRequirements, RuntimeSettings, now_ms};
use nf_database::{Character, Db, LibraryBook, NewJob, QuoteRow, Series};
use nf_providers::{
    LiteraryAnalyzer, LlmError, OpenAiCompatible, SpeechProvider, Transcriber, is_this_machine,
};
use nf_scheduler::{JobContext, JobError, JobHandler};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::app::{App, AppError, clean_name};

/// Enough surrounding text to follow who is talking, small enough for a modest model.
const WINDOW_CHARS: usize = 4_000;
/// A model sometimes returns something unusable once and not the next time.
const ATTEMPTS: u32 = 2;
const KEY_VARIABLE: &str = "NARRATORFORGE_LLM_API_KEY";
const MAX_ALIASES: usize = 40;

#[derive(Debug, Serialize, Deserialize)]
pub struct AnalysisParams {
    pub book_id: Uuid,
    #[serde(default)]
    pub chapters: Option<Vec<i64>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterChange {
    pub name: Option<String>,
    pub aliases: Option<Vec<String>>,
    pub description: Option<String>,
    pub voice_description: Option<String>,
}

/// The server the settings point at, refusing to send text elsewhere without permission.
fn client(settings: &RuntimeSettings) -> Result<OpenAiCompatible, String> {
    if !settings.llm_allow_remote && !is_this_machine(&settings.llm_url) {
        return Err(format!(
            "{} is not this computer; allow sending book text to it in Settings first",
            settings.llm_url
        ));
    }
    OpenAiCompatible::new(
        &settings.llm_url,
        &settings.llm_model,
        std::env::var(KEY_VARIABLE).ok(),
    )
    .map_err(|e| e.to_string())
}

fn fail(error: impl std::fmt::Display) -> JobError {
    JobError::fatal(error.to_string())
}

fn roster(characters: &[Character]) -> Roster {
    Roster::new(characters.iter().map(|c| {
        (
            KnownCharacter {
                name: c.name.clone(),
                aliases: c.aliases.clone(),
            },
            c.description.clone(),
        )
    }))
}

pub struct CharacterAnalysis {
    pub db: Db,
    pub providers: Vec<Arc<dyn SpeechProvider>>,
    pub transcriber: Arc<dyn Transcriber>,
}

impl CharacterAnalysis {
    async fn ask(
        llm: &OpenAiCompatible,
        window: &nf_characters::Window,
        known: &[KnownCharacter],
        cancel: &CancellationToken,
    ) -> Result<nf_characters::Reply, JobError> {
        let prompt = user_prompt(window, known);
        let mut attempt = 1;
        loop {
            let outcome = llm
                .analyze(system_prompt(), &prompt, &reply_schema(), cancel)
                .await
                .and_then(|reply| parse_reply(&reply, window).map_err(LlmError::BadReply));
            match outcome {
                Ok(reply) => return Ok(reply),
                Err(LlmError::Cancelled) => return Err(JobError::Cancelled),
                Err(LlmError::BadReply(reason)) if attempt < ATTEMPTS => {
                    tracing::warn!(%reason, "asking the language model again");
                    attempt += 1;
                }
                Err(error) => {
                    return Err(JobError::Failed {
                        retryable: error.is_retryable(),
                        message: error.to_string(),
                    });
                }
            }
        }
    }

    /// Stores new and altered members, returning every member's character id.
    async fn store(
        &self,
        series: Uuid,
        roster: &Roster,
        existing: &[Character],
    ) -> Result<Vec<Uuid>, JobError> {
        let mut ids = Vec::with_capacity(roster.members.len());
        for (index, member) in roster.members.iter().enumerate() {
            let old = existing.get(index);
            let character = Character {
                id: old.map_or_else(Uuid::now_v7, |c| c.id),
                series_id: series,
                name: member.known.name.clone(),
                aliases: member.known.aliases.clone(),
                description: member.description.clone(),
                voice_description: old.map(|c| c.voice_description.clone()).unwrap_or_default(),
                reference_sample_id: old.and_then(|c| c.reference_sample_id),
                reference_variants: old
                    .map(|c| c.reference_variants.clone())
                    .unwrap_or_default(),
                created_at: old.map_or_else(now_ms, |c| c.created_at),
                quotes: 0,
            };
            ids.push(character.id);
            if !member.changed {
                continue;
            }
            let stored = match old {
                Some(_) => self.db.update_character(&character).await,
                None => self.db.insert_character(&character).await,
            }
            .map_err(fail)?;
            if !stored {
                return Err(fail(format!(
                    "the series already has a character named {}",
                    character.name
                )));
            }
        }
        Ok(ids)
    }

    async fn chapter(
        &self,
        context: &JobContext,
        llm: &OpenAiCompatible,
        book: &LibraryBook,
        series: Uuid,
        position: i64,
        progress: (f64, f64, &str),
    ) -> Result<Vec<QuoteRow>, JobError> {
        let text = self
            .db
            .book_chapter(book.id, position)
            .await
            .map_err(fail)?
            .and_then(|c| c.text)
            .unwrap_or_default();
        let quotes = find_quotes(&text);
        let mut rows: Vec<QuoteRow> = (0_i64..)
            .zip(&quotes)
            .map(|(index, quote)| QuoteRow {
                id: Uuid::now_v7(),
                book_id: book.id,
                chapter: position,
                position: index,
                start_byte: quote.span.start as i64,
                end_byte: quote.span.end as i64,
                text: text[quote.span.clone()].to_string(),
                character_id: None,
                confidence: 0.0,
                source: "model".into(),
            })
            .collect();
        let (base, share, label) = progress;
        for window in windows(&text, &quotes, WINDOW_CHARS) {
            if context.cancel.is_cancelled() {
                return Err(JobError::Cancelled);
            }
            let done = window.quotes.start as f64 / quotes.len().max(1) as f64;
            context.progress(base + share * done, label).await;
            let known = roster(&self.db.characters(series).await.map_err(fail)?).known();
            let mut reply = Self::ask(llm, &window, &known, &context.cancel).await?;
            // Read again: the model may take a minute, and edits made meanwhile must stand.
            let existing = self.db.characters(series).await.map_err(fail)?;
            let mut roster = roster(&existing);
            let known = roster.known();
            for attribution in &mut reply.attributions {
                if let Some(name) = quotes
                    .get(attribution.quote)
                    .and_then(|quote| tagged_speaker(&text, quote))
                    && let Some(index) = resolve(name, &known)
                {
                    attribution.speaker = Some(known[index].name.clone());
                    attribution.confidence = 1.0;
                }
            }
            let speakers = roster.absorb(&reply);
            let ids = self.store(series, &roster, &existing).await?;
            for speaker in speakers {
                if let Some(row) = rows.get_mut(speaker.quote) {
                    row.character_id = speaker.member.and_then(|m| ids.get(m).copied());
                    row.confidence = speaker.confidence;
                }
            }
        }
        Ok(rows)
    }
}

#[async_trait]
impl JobHandler for CharacterAnalysis {
    fn kind(&self) -> JobKind {
        JobKind::CharacterAnalysis
    }

    async fn requirements(&self, _job: &Job) -> ResourceRequirements {
        // A model on this computer shares the GPU. Its size belongs to its server, which
        // spills to the CPU when short, so no free memory is demanded.
        let local = self
            .db
            .runtime_settings()
            .await
            .map_or(true, |s| is_this_machine(&s.llm_url));
        ResourceRequirements {
            gpu: local,
            vram_mib: 0,
        }
    }

    async fn run(&self, context: JobContext) -> Result<Value, JobError> {
        let params: AnalysisParams = serde_json::from_value(context.job.params.clone())
            .map_err(|e| JobError::fatal(format!("invalid job parameters: {e}")))?;
        let settings = self.db.runtime_settings().await.map_err(fail)?;
        let llm = client(&settings).map_err(fail)?;
        let book = self
            .db
            .book(params.book_id)
            .await
            .map_err(fail)?
            .ok_or_else(|| fail("the book is no longer in the library"))?;
        let series = book
            .series_id
            .ok_or_else(|| fail("the book is no longer in a series"))?;
        if is_this_machine(&settings.llm_url) {
            // Make room for the language model.
            for provider in &self.providers {
                provider.unload().await;
            }
            self.transcriber.unload().await;
        }

        let chapters: Vec<_> = self
            .db
            .book_chapters(book.id)
            .await
            .map_err(fail)?
            .into_iter()
            .filter(|chapter| {
                params
                    .chapters
                    .as_ref()
                    .is_none_or(|selected| selected.contains(&chapter.position))
            })
            .collect();
        let done = self.db.analyzed_chapters(book.id).await.map_err(fail)?;
        let total: i64 = chapters.iter().map(|c| c.words).sum();
        let mut finished = 0_i64;
        for (index, chapter) in chapters.iter().enumerate() {
            if !done.contains(&chapter.position) {
                let label = format!("reading chapter {} of {}", index + 1, chapters.len());
                let progress = (
                    finished as f64 / total.max(1) as f64,
                    chapter.words as f64 / total.max(1) as f64,
                    label.as_str(),
                );
                let rows = self
                    .chapter(&context, &llm, &book, series, chapter.position, progress)
                    .await?;
                self.db
                    .save_chapter_quotes(book.id, chapter.position, &settings.llm_model, &rows)
                    .await
                    .map_err(fail)?;
            }
            finished += chapter.words;
        }
        let counts = self.db.quote_counts(book.id).await.map_err(fail)?;
        Ok(json!({
            "book_id": book.id,
            "model": settings.llm_model,
            "quotes": counts.total,
            "unknown": counts.unknown,
            "characters": self.db.characters(series).await.map_err(fail)?.len(),
        }))
    }
}

fn invalid(message: &str) -> AppError {
    AppError::Invalid(message.into())
}

fn clean_aliases(aliases: &[String], name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for alias in aliases.iter().filter_map(|a| speaker_name(a)) {
        let known = |other: &str| other.to_lowercase() == alias.to_lowercase();
        if !known(name) && !out.iter().any(|a| known(a)) && out.len() < MAX_ALIASES {
            out.push(alias);
        }
    }
    out
}

impl App {
    pub async fn create_series(&self, name: &str) -> Result<Series, AppError> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err(invalid("give the series a name"));
        }
        let id = Uuid::now_v7();
        if !self.db.create_series(id, &name).await? {
            return Err(invalid("there is already a series of that name"));
        }
        self.db
            .series(id)
            .await?
            .ok_or_else(|| invalid("the series was removed"))
    }

    /// Refuses while a book of the series is being analyzed, which would be using its cast.
    async fn require_idle_series(&self, series: Uuid) -> Result<(), AppError> {
        for book in self.db.books().await? {
            if book.series_id == Some(series)
                && self
                    .db
                    .unfinished_job(JobKind::CharacterAnalysis, "book_id", book.id)
                    .await?
                    .is_some()
            {
                return Err(invalid(
                    "a book of this series is being analyzed; wait for it or cancel it",
                ));
            }
        }
        Ok(())
    }

    pub async fn delete_series(&self, id: Uuid) -> Result<bool, AppError> {
        let _queueing = self.queueing.lock().await;
        self.require_idle_series(id).await?;
        Ok(self.db.delete_series(id).await?)
    }

    pub async fn set_book_series(
        &self,
        book: Uuid,
        series: Option<Uuid>,
        number: Option<f64>,
    ) -> Result<bool, AppError> {
        if self.db.book(book).await?.is_none() {
            return Ok(false);
        }
        if let Some(series) = series
            && self.db.series(series).await?.is_none()
        {
            return Err(invalid("no such series"));
        }
        if number.is_some_and(|n| !(0.0..=10_000.0).contains(&n)) {
            return Err(invalid("the number in the series is out of range"));
        }
        let _queueing = self.queueing.lock().await;
        if self
            .db
            .unfinished_job(JobKind::CharacterAnalysis, "book_id", book)
            .await?
            .is_some()
        {
            return Err(invalid("this book is being analyzed; wait or cancel it"));
        }
        if !self.db.set_book_series(book, series, number).await? {
            return Err(invalid(
                "this book's dialogue is assigned to the series' characters; move it to another series instead",
            ));
        }
        Ok(true)
    }

    pub async fn add_character(&self, series: Uuid, name: &str) -> Result<Character, AppError> {
        self.db
            .series(series)
            .await?
            .ok_or_else(|| invalid("no such series"))?;
        let name = speaker_name(name).ok_or_else(|| invalid("give the character a name"))?;
        let character = Character {
            id: Uuid::now_v7(),
            series_id: series,
            name,
            aliases: Vec::new(),
            description: String::new(),
            voice_description: String::new(),
            reference_sample_id: None,
            reference_variants: Default::default(),
            created_at: now_ms(),
            quotes: 0,
        };
        if !self.db.insert_character(&character).await? {
            return Err(invalid("the series already has a character of that name"));
        }
        Ok(character)
    }

    pub async fn change_character(
        &self,
        id: Uuid,
        change: CharacterChange,
    ) -> Result<Option<Character>, AppError> {
        let Some(mut character) = self.db.character(id).await? else {
            return Ok(None);
        };
        if let Some(name) = change.name {
            let name = speaker_name(&name).ok_or_else(|| invalid("give the character a name"))?;
            // The old name stays known, so a later analysis still finds this character.
            if name.to_lowercase() != character.name.to_lowercase() {
                character.aliases.push(character.name.clone());
            }
            character.name = name;
        }
        if let Some(aliases) = change.aliases {
            character.aliases = aliases;
        }
        character.aliases = clean_aliases(&character.aliases, &character.name);
        if let Some(description) = change.description {
            character.description = clean_name(&description);
        }
        if let Some(voice) = change.voice_description {
            let voice = clean_name(&voice);
            // The speech model reads the description inside parentheses.
            if voice.chars().count() > MAX_VOICE_DESCRIPTION_CHARS || voice.contains(['(', ')']) {
                return Err(AppError::Invalid(format!(
                    "a voice description is at most {MAX_VOICE_DESCRIPTION_CHARS} characters, \
                     without parentheses"
                )));
            }
            character.voice_description = voice;
        }
        if !self.db.update_character(&character).await? {
            return Err(invalid("the series already has a character of that name"));
        }
        Ok(Some(character))
    }

    pub async fn set_character_reference(
        &self,
        id: Uuid,
        sample: Option<Uuid>,
        consent: bool,
    ) -> Result<Option<Character>, AppError> {
        let _queueing = self.queueing.lock().await;
        let Some(character) = self.db.character(id).await? else {
            return Ok(None);
        };
        if let Some(sample) = sample {
            if !consent {
                return Err(invalid(
                    "confirm the rights and narrator's consent for this reference",
                ));
            }
            self.character_reference_sample(sample, character.series_id)
                .await?;
        }
        self.db.set_character_reference(id, sample).await?;
        self.db.character(id).await.map_err(Into::into)
    }

    pub(crate) async fn character_reference_sample(
        &self,
        sample_id: Uuid,
        series: Uuid,
    ) -> Result<nf_database::SampleRow, AppError> {
        let sample = self
            .db
            .sample(sample_id)
            .await?
            .ok_or_else(|| invalid("no such reference sample"))?;
        let recording = self.db.recording(sample.recording_id).await?;
        if let Some(book_id) = recording.and_then(|r| r.book_id)
            && self.db.book(book_id).await?.and_then(|b| b.series_id) == Some(series)
        {
            return Ok(sample);
        }
        Err(invalid(
            "choose a sample from a recording linked to an ebook in this series",
        ))
    }

    /// Makes two characters one: `into` takes `from`'s dialogue and names.
    pub async fn merge_characters(&self, from: Uuid, into: Uuid) -> Result<Character, AppError> {
        let _queueing = self.queueing.lock().await;
        let (Some(old), Some(kept)) = (
            self.db.character(from).await?,
            self.db.character(into).await?,
        ) else {
            return Err(invalid("no such character"));
        };
        if old.id == kept.id || old.series_id != kept.series_id {
            return Err(invalid("choose another character of the same series"));
        }
        self.require_idle_series(kept.series_id).await?;
        let mut aliases = kept.aliases.clone();
        aliases.push(old.name);
        aliases.extend(old.aliases);
        self.db
            .merge_characters(from, into, &clean_aliases(&aliases, &kept.name))
            .await?;
        self.db
            .character(into)
            .await?
            .ok_or_else(|| invalid("no such character"))
    }

    pub async fn delete_character(&self, id: Uuid) -> Result<bool, AppError> {
        let _queueing = self.queueing.lock().await;
        let Some(character) = self.db.character(id).await? else {
            return Ok(false);
        };
        self.require_idle_series(character.series_id).await?;
        Ok(self.db.delete_character(id).await?)
    }

    /// Records who speaks a quote, or that nobody knows.
    pub async fn correct_quote(
        &self,
        quote: Uuid,
        character: Option<Uuid>,
    ) -> Result<Option<QuoteRow>, AppError> {
        let Some(found) = self.db.quote(quote).await? else {
            return Ok(None);
        };
        if let Some(character) = character {
            let series = self.db.book(found.book_id).await?.and_then(|b| b.series_id);
            let belongs = self
                .db
                .character(character)
                .await?
                .is_some_and(|c| Some(c.series_id) == series);
            if !belongs {
                return Err(invalid("that character is not in this book's series"));
            }
        }
        self.db.correct_quote(quote, character).await?;
        Ok(self.db.quote(quote).await?)
    }

    /// Queues dialogue attribution. A book outside any series gets one of its own title.
    /// `restart` reads every chapter again; corrections are kept either way.
    pub async fn submit_analysis(&self, book_id: Uuid, restart: bool) -> Result<Job, AppError> {
        self.submit_analysis_for_chapters(book_id, restart, None)
            .await
    }

    pub async fn submit_analysis_for_chapters(
        &self,
        book_id: Uuid,
        restart: bool,
        mut chapters: Option<Vec<i64>>,
    ) -> Result<Job, AppError> {
        let book = self
            .db
            .book(book_id)
            .await?
            .ok_or_else(|| invalid("no such ebook"))?;
        if let Some(selected) = &mut chapters {
            selected.sort_unstable();
            selected.dedup();
            let available = self.db.book_chapters(book_id).await?;
            if selected.is_empty()
                || selected
                    .iter()
                    .any(|p| !available.iter().any(|c| c.position == *p))
            {
                return Err(invalid("choose chapters from this ebook"));
            }
        }
        let settings = self.db.runtime_settings().await?;
        if settings.llm_model.is_empty() {
            return Err(invalid("choose a language model in Settings first"));
        }
        client(&settings).map_err(AppError::Invalid)?;
        let _queueing = self.queueing.lock().await;
        if let Some(job) = self
            .db
            .unfinished_job(JobKind::CharacterAnalysis, "book_id", book_id)
            .await?
        {
            if job.params["chapters"] != serde_json::json!(chapters) {
                return Err(invalid(
                    "a dialogue analysis for different chapters is already running",
                ));
            }
            return Ok(job);
        }
        if book.series_id.is_none() {
            let name = clean_name(&book.title);
            self.db.create_series(Uuid::now_v7(), &name).await?;
            let series = self
                .db
                .series_named(&name)
                .await?
                .ok_or_else(|| invalid("could not make a series for this book"))?;
            self.db
                .set_book_series(book_id, Some(series.id), book.series_number)
                .await?;
        }
        if restart {
            self.db
                .forget_analysis(book_id, chapters.as_deref())
                .await?;
        }
        let params = serde_json::to_value(AnalysisParams { book_id, chapters })
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        // Finished chapters are kept, so a retry continues.
        let job = NewJob {
            max_attempts: 2,
            ..NewJob::new(JobKind::CharacterAnalysis, params)
        };
        Ok(self.scheduler.submit(job).await?)
    }

    /// Whether the configured language model server answers, and what it offers.
    pub async fn llm_status(&self) -> Result<Value, AppError> {
        let settings = self.db.runtime_settings().await?;
        let local = is_this_machine(&settings.llm_url);
        let found = match client(&settings) {
            Ok(llm) => llm.models().await.map_err(|e| e.to_string()),
            Err(reason) => Err(reason),
        };
        let (models, error) = match found {
            Ok(models) => (models, None),
            Err(reason) => (Vec::new(), Some(reason)),
        };
        Ok(json!({
            "url": settings.llm_url,
            "model": settings.llm_model,
            "this_machine": local,
            "reachable": error.is_none(),
            "models": models,
            "error": error,
        }))
    }
}
