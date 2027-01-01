//! Quality review: settling the passages the word check flagged with as little listening
//! as possible, and keeping the exported book up to date afterwards.

use std::collections::{HashMap, HashSet};

use nf_core::narration::{NameList, Pronunciation, mentions, proper_names};
use nf_core::verify::{Part, compare, diff};
use nf_core::{Job, JobKind, JobStatus};
use nf_database::{NewJob, Segment, SegmentCounts};
use serde::Serialize;
use uuid::Uuid;

use crate::app::{App, AppError, production_settings};

/// Most respellings one production keeps.
const MAX_PRONUNCIATIONS: usize = 500;
/// Names listed for the person to check.
const NAMES_SHOWN: usize = 200;

/// A flagged passage as the review page shows it.
#[derive(Debug, Serialize)]
pub struct Flagged {
    #[serde(flatten)]
    pub segment: Segment,
    /// What the voice was given, when it differs from the text.
    pub spoken: Option<String>,
    /// The spoken text marked against what was heard.
    pub parts: Vec<Part>,
    /// Words wrong, missing or added: the worst come first.
    pub errors: usize,
}

#[derive(Debug, Serialize)]
pub struct BookName {
    pub name: String,
    pub count: usize,
    /// How it is said, when it has a respelling.
    pub spoken: Option<String>,
    /// A short passage with audio that says it, to hear how it came out.
    pub example: Option<Example>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Example {
    pub segment_id: Uuid,
    pub takes_asked: i64,
}

/// Passages up to this long make good examples; longer ones are used only when needed.
const SHORT_EXAMPLE_CHARS: usize = 160;

/// For each name, the first short passage with audio that mentions it.
fn examples(names: &[(String, usize)], segments: &[Segment]) -> HashMap<String, Example> {
    let list = NameList::new(names.iter().map(|(name, _)| name.clone()));
    let mut found: HashMap<String, (bool, Example)> = HashMap::new();
    for segment in segments.iter().filter(|s| s.audio.is_some()) {
        let short = segment.text.chars().count() <= SHORT_EXAMPLE_CHARS;
        for name in list.found_in(&segment.text) {
            let example = Example {
                segment_id: segment.id,
                takes_asked: segment.takes_asked,
            };
            match found.get(&name) {
                Some((true, _)) => {}
                Some((false, _)) if !short => {}
                _ => {
                    found.insert(name, (short, example));
                }
            }
        }
    }
    found
        .into_iter()
        .map(|(name, (_, example))| (name, example))
        .collect()
}

#[derive(Debug, Serialize)]
pub struct Review {
    pub counts: SegmentCounts,
    pub flagged: Vec<Flagged>,
    pub outdated_readings: usize,
    /// Passages settled by a person, by a check that knew the names, or edited.
    pub kept: usize,
    pub settled_by_names: usize,
    pub edited: usize,
    pub names: Vec<BookName>,
    pub pronunciations: Vec<Pronunciation>,
    pub render_job: Option<Job>,
    pub export_job: Option<Job>,
}

/// Older productions can contain audio generated before the current reading rules.
/// Only suggest replacing a passed take when the saved transcript provides evidence.
pub(crate) fn outdated_reading(segment: &Segment, pronunciations: &[Pronunciation]) -> bool {
    if segment.status != "passed"
        || segment.review_note.as_deref() == Some("kept")
        || segment.original_text.is_some()
        || segment.audio.is_none()
    {
        return false;
    }
    let Some(heard) = segment.heard.as_deref() else {
        return false;
    };
    let text = &segment.text;
    let level = nf_core::narration::contains_level(text);
    let expansions = crate::quality::expansions(text, pronunciations);
    let stretched = text
        .as_bytes()
        .windows(3)
        .any(|w| w[0].is_ascii_alphabetic() && w[0] == w[1] && w[1] == w[2]);
    let single = text.split_whitespace().count() == 1;
    let heading = crate::quality::heading(segment);
    let numeric = text.chars().any(|c| c.is_ascii_digit());
    if !heading
        && !numeric
        && !single
        && expansions.is_empty()
        && !level
        && !stretched
        && !text.contains('/')
        && !nf_core::narration::contains_link(text)
    {
        return false;
    }
    let spoken = crate::quality::prompt(segment, pronunciations);
    if crate::quality::missing_expansion(&expansions, &spoken, heard)
        || nf_core::verify::wrong_level(&spoken, heard)
        || heading && compare(&spoken, heard).errors() > 0
        || numeric && nf_core::verify::wrong_count(&spoken, heard)
    {
        return true;
    }
    (single || spoken != *text) && !compare(&spoken, heard).passed
}

/// One entry per written form, ignoring case, with the last one given winning.
fn unique(entries: Vec<Pronunciation>) -> Result<Vec<Pronunciation>, AppError> {
    let mut seen = HashSet::new();
    let mut kept: Vec<Pronunciation> = Vec::new();
    for entry in entries.into_iter().rev() {
        let entry = entry.cleaned().ok_or_else(|| {
            AppError::Invalid(
                "each respelling needs a word and how to say it, and they must differ".into(),
            )
        })?;
        if seen.insert(entry.written.to_lowercase()) {
            kept.push(entry);
        }
    }
    kept.reverse();
    if kept.len() > MAX_PRONUNCIATIONS {
        return Err(AppError::Invalid(format!(
            "at most {MAX_PRONUNCIATIONS} respellings per book"
        )));
    }
    Ok(kept)
}

/// The written forms whose respelling was added, changed or removed.
fn changed_words(old: &[Pronunciation], new: &[Pronunciation]) -> Vec<String> {
    let key = |p: &Pronunciation| p.written.to_lowercase();
    let mut changed: Vec<String> = Vec::new();
    for entry in new {
        if !old
            .iter()
            .any(|o| key(o) == key(entry) && o.spoken == entry.spoken)
        {
            changed.push(entry.written.clone());
        }
    }
    for entry in old {
        if !new.iter().any(|n| key(n) == key(entry)) {
            changed.push(entry.written.clone());
        }
    }
    changed
}

impl App {
    pub async fn set_series_acronyms(
        &self,
        id: Uuid,
        entries: Vec<Pronunciation>,
    ) -> Result<Option<Vec<Pronunciation>>, AppError> {
        let count = entries.len();
        let rules = unique(entries)?;
        if rules.len() != count
            || rules.len() > 100
            || rules.iter().any(|p| {
                (p.written != "???"
                    && (!p.written.bytes().all(|b| b.is_ascii_alphanumeric())
                        || !p.written.bytes().any(|b| b.is_ascii_alphabetic())))
                    || p.written.eq_ignore_ascii_case(&p.spoken)
                    || !p.spoken.chars().any(char::is_alphabetic)
            })
        {
            return Err(AppError::Invalid("Use up to 100 distinct acronyms with letters and optional digits, or the ??? marker. Each needs a different spoken form.".into()));
        }
        Ok(self
            .db
            .set_series_acronyms(id, &rules)
            .await?
            .then_some(rules))
    }

    /// The respellings of the most recent production in a series.
    pub(crate) async fn series_pronunciations(
        &self,
        series: Uuid,
    ) -> Result<Vec<Pronunciation>, AppError> {
        for production in self.db.productions().await? {
            let Ok(settings) = production_settings(&production) else {
                continue;
            };
            if settings.series_id == Some(series) && !settings.pronunciations.is_empty() {
                return Ok(settings.pronunciations);
            }
        }
        Ok(Vec::new())
    }

    pub async fn review(&self, id: Uuid) -> Result<Review, AppError> {
        let production = self.require_production(id).await?;
        let settings = production_settings(&production)?;
        let readings = settings.readings(&self.db).await?;
        let all = self.db.segments(id, None, 0, u32::MAX).await?;
        let mut flagged: Vec<Flagged> = all
            .iter()
            .filter(|s| s.status == "needs_review")
            .map(|segment| {
                let spoken = crate::quality::prompt(segment, &readings);
                let heard = segment.heard.as_deref().unwrap_or_default();
                Flagged {
                    parts: diff(&spoken, heard),
                    errors: compare(&spoken, heard).errors(),
                    spoken: (spoken != segment.text).then_some(spoken),
                    segment: segment.clone(),
                }
            })
            .collect();
        flagged.sort_by(|a, b| {
            b.errors
                .cmp(&a.errors)
                .then(a.segment.position.cmp(&b.segment.position))
        });
        let count = |note: &str| {
            all.iter()
                .filter(|s| s.review_note.as_deref() == Some(note))
                .count()
        };
        let found: Vec<(String, usize)> = proper_names(all.iter().map(|s| s.text.as_str()))
            .into_iter()
            .take(NAMES_SHOWN)
            .collect();
        let mut heard_in = examples(&found, &all);
        let names = found
            .into_iter()
            .map(|(name, count)| BookName {
                example: heard_in.remove(&name),
                spoken: readings
                    .iter()
                    .find(|p| p.written.to_lowercase() == name.to_lowercase())
                    .map(|p| p.spoken.clone()),
                name,
                count,
            })
            .collect();
        let job = |id: Option<Uuid>| async move {
            match id {
                Some(id) => self.db.job(id).await.ok(),
                None => None,
            }
        };
        Ok(Review {
            counts: self.db.segment_counts(id).await?,
            outdated_readings: all
                .iter()
                .filter(|s| outdated_reading(s, &readings))
                .count(),
            kept: count("kept"),
            settled_by_names: count("names"),
            edited: all.iter().filter(|s| s.original_text.is_some()).count(),
            flagged,
            names,
            pronunciations: settings.pronunciations,
            render_job: job(production.render_job).await,
            export_job: job(production.export_job).await,
        })
    }

    /// Accepts a flagged passage as it sounds. `None` if there is no such passage.
    pub async fn keep_segment(
        &self,
        production: Uuid,
        segment: Uuid,
    ) -> Result<Option<Segment>, AppError> {
        let Some(found) = self
            .db
            .segment(segment)
            .await?
            .filter(|s| s.production_id == production)
        else {
            return Ok(None);
        };
        if !self.db.keep_segment(production, segment).await? {
            return Err(AppError::Invalid(format!(
                "this passage is {}, not waiting for review",
                found.status.replace('_', " ")
            )));
        }
        Ok(self.db.segment(segment).await?)
    }

    /// Settles what it can of the flagged passages without a person: each is heard again
    /// with the book's names in mind, and the rest get new takes. The book is exported
    /// again afterwards.
    pub async fn fix_flagged(&self, id: Uuid, include_outdated: bool) -> Result<Job, AppError> {
        let job = {
            let _queueing = self.queueing.lock().await;
            let production = self.require_production(id).await?;
            if self
                .unfinished_for(JobKind::ProductionRender, id)
                .await?
                .is_some()
            {
                return Err(AppError::Invalid(
                    "this audiobook is still being generated; fix its flags when it is done".into(),
                ));
            }
            self.speech_provider(production.settings["provider"].as_str())?;
            let settings = production_settings(&production)?;
            let readings = settings.readings(&self.db).await?;
            let flagged: Vec<(Uuid, i64)> = self
                .db
                .segments(
                    id,
                    (!include_outdated).then_some("needs_review"),
                    0,
                    u32::MAX,
                )
                .await?
                .into_iter()
                .filter(|s| {
                    s.status == "needs_review"
                        || (include_outdated && outdated_reading(s, &readings))
                })
                .map(|s| (s.id, s.takes_asked))
                .collect();
            if flagged.is_empty() {
                return Err(AppError::Invalid("no passages are flagged".into()));
            }
            self.db.retry_failed_segments(id).await?;
            let job = NewJob {
                max_attempts: 2,
                ..NewJob::new(
                    JobKind::ProductionRender,
                    serde_json::json!({ "production_id": id, "fix": flagged }),
                )
            };
            let job = self.scheduler.submit(job).await?;
            self.db.set_render_job(id, job.id).await?;
            job
        };
        self.export_after(id, job.id).await?;
        Ok(job)
    }

    /// Replaces the book's respellings and regenerates every passage whose wording they
    /// change. Returns how many passages will be generated again.
    pub async fn set_pronunciations(
        &self,
        id: Uuid,
        entries: Vec<Pronunciation>,
    ) -> Result<usize, AppError> {
        let entries = unique(entries)?;
        let redone = {
            let _queueing = self.queueing.lock().await;
            let production = self.require_production(id).await?;
            let mut settings = production_settings(&production)?;
            let changed = changed_words(&settings.pronunciations, &entries);
            settings.pronunciations = entries;
            let value =
                serde_json::to_value(&settings).map_err(|e| AppError::Invalid(e.to_string()))?;
            self.db.set_production_settings(id, &value).await?;
            let affected: Vec<Uuid> = self
                .db
                .segments(id, None, 0, u32::MAX)
                .await?
                .into_iter()
                .filter(|s| s.status != "pending")
                .filter(|s| changed.iter().any(|word| mentions(&s.text, word)))
                .map(|s| s.id)
                .collect();
            let folder = self.production_folder(id).join("segments");
            for audio in self.db.redo_segments(id, &affected).await? {
                let _ = tokio::fs::remove_file(folder.join(audio)).await;
            }
            affected.len()
        };
        if redone > 0 {
            self.queue_update(id).await?;
        }
        Ok(redone)
    }

    /// Generates the passages that have no audio and then exports the book again in the
    /// format it was last exported in. Does nothing while generation is paused, so a pause
    /// is never undone behind the person's back.
    pub(crate) async fn queue_update(&self, id: Uuid) -> Result<Option<Job>, AppError> {
        let production = self.require_production(id).await?;
        if let Some(previous) = production.render_job
            && let Ok(job) = self.db.job(previous).await
            && job.status == JobStatus::Interrupted
        {
            return Ok(None);
        }
        let render = match self.unfinished_for(JobKind::ProductionRender, id).await? {
            Some(job) => job,
            None => {
                let counts = self.db.segment_counts(id).await?;
                if counts.pending + counts.failed == 0 {
                    return Ok(None);
                }
                self.queue_render(id, false).await?
            }
        };
        self.export_after(id, render.id).await?;
        Ok(Some(render))
    }

    /// Queues an export to follow `render`, if the book was exported before and no export
    /// is waiting already.
    pub(crate) async fn export_after(&self, id: Uuid, render: Uuid) -> Result<(), AppError> {
        let _queueing = self.queueing.lock().await;
        let production = self.require_production(id).await?;
        let Some(previous) = production.export_job else {
            return Ok(());
        };
        if self
            .unfinished_for(JobKind::ProductionExport, id)
            .await?
            .is_some()
        {
            return Ok(());
        }
        let format = self
            .db
            .job(previous)
            .await
            .ok()
            .and_then(|job| job.params["format"].as_str().map(String::from))
            .unwrap_or_else(|| "m4b".into());
        let job = NewJob {
            depends_on: vec![render],
            ..NewJob::new(
                JobKind::ProductionExport,
                serde_json::json!({ "production_id": id, "format": format }),
            )
        };
        let job = self.scheduler.submit(job).await?;
        self.db.set_export_job(id, job.id).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(written: &str, spoken: &str) -> Pronunciation {
        Pronunciation {
            written: written.into(),
            spoken: spoken.into(),
        }
    }

    #[test]
    fn the_last_respelling_of_a_word_wins() {
        let kept = unique(vec![
            say("K'vesh", "Kvesh"),
            say("Tor", "Torr"),
            say("k'vesh", "Kay-vesh"),
        ])
        .ok();
        assert_eq!(
            kept,
            Some(vec![say("Tor", "Torr"), say("k'vesh", "Kay-vesh")])
        );
        assert!(unique(vec![say("x", " ")]).is_err());
    }

    #[test]
    fn only_added_changed_and_removed_respellings_count_as_changes() {
        let old = [
            say("K'vesh", "Kay-vesh"),
            say("Tor", "Torr"),
            say("Zor", "Zore"),
        ];
        let new = [
            say("k'vesh", "Kay-vesh"),
            say("Tor", "Tore"),
            say("Vel", "Vell"),
        ];
        let mut changed = changed_words(&old, &new);
        changed.sort();
        assert_eq!(changed, ["Tor", "Vel", "Zor"]);
    }
}
