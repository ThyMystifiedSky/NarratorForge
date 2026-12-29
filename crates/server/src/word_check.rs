//! Checking one word by ear across an audiobook.
//!
//! The word check settles whether a passage says its words; it cannot tell a name said
//! well from one said badly. Here a recognizer that is not told the name hears every
//! passage that says the word, readings are grouped so a person can judge each group from
//! a few short clips, and passages that still sound wrong get new takes, round after round.

use std::collections::{BTreeMap, HashMap};

use nf_core::hearing::{Occurrence, reading_key};
use nf_core::narration::{mentions, respell};
use nf_core::{Job, JobKind};
use nf_database::{NewJob, Segment, WordHearing};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::app::{App, AppError, production_settings};

/// Most rounds of new takes one run may ask for.
pub const MAX_RETAKE_ROUNDS: u32 = 30;
const MAX_WORD_CHARS: usize = 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordCheckParams {
    pub word: String,
    /// Rounds of new takes for the passages where the word sounds wrong; 0 only listens.
    #[serde(default)]
    pub rounds: u32,
}

/// Whether the current take says the word right: a person's verdict on that take, otherwise
/// whether every reading heard is one counted right. `None` until the take has been heard.
pub(crate) fn sounds_right(
    hearing: Option<&WordHearing>,
    segment: &Segment,
    accepted: &[String],
) -> Option<bool> {
    let hearing = hearing.filter(|h| h.takes_asked == segment.takes_asked)?;
    segment.audio.as_ref()?;
    Some(match hearing.verdict.as_deref() {
        Some("right") => true,
        Some("wrong") => false,
        _ => hearing
            .occurrences
            .iter()
            .all(|o| accepted.contains(&reading_key(&o.heard))),
    })
}

/// Whether the passage's first word is `word`.
pub(crate) fn opens_passage(text: &str, word: &str) -> bool {
    let first = text.trim_start_matches(|c: char| !c.is_alphanumeric());
    first
        .get(..word.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(word))
        && first[word.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric())
}

/// The book's spelling and the respelling, as readings that start out counted right.
fn first_accepted(word: &str, spoken: &str) -> Vec<String> {
    let mut accepted: Vec<String> = [reading_key(word), reading_key(spoken)]
        .into_iter()
        .filter(|k| !k.is_empty())
        .collect();
    accepted.dedup();
    accepted
}

#[derive(Debug, Serialize)]
pub struct WordCheckSummary {
    pub word: String,
    /// How the voice is told to say it, when the book's respellings change it.
    pub spoken: Option<String>,
    pub passages: usize,
    pub unheard: usize,
    pub wrong: usize,
}

/// One way the recognizer wrote the word, and how often.
#[derive(Debug, Serialize)]
pub struct Reading {
    pub key: String,
    /// The first spelling heard for it, to show.
    pub heard: String,
    pub count: usize,
    pub accepted: bool,
}

#[derive(Debug, Serialize)]
pub struct CheckedPassage {
    pub segment_id: Uuid,
    pub production_id: Uuid,
    pub position: i64,
    pub chapter_title: String,
    pub text: String,
    pub original_text: Option<String>,
    pub status: String,
    pub takes_asked: i64,
    /// Empty until the current take has been heard.
    pub occurrences: Vec<Occurrence>,
    pub verdict: Option<String>,
    /// `None` until heard; otherwise whether it counts as right.
    pub right: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct WordCheckDetail {
    pub word: String,
    pub spoken: Option<String>,
    pub accepted: Vec<String>,
    pub readings: Vec<Reading>,
    pub passages: Vec<CheckedPassage>,
    pub unheard: usize,
    pub wrong: usize,
    /// The generation job, when it is working on this word.
    pub job: Option<Job>,
}

fn clean_word(word: &str) -> Result<String, AppError> {
    let word = word.trim();
    if word.is_empty()
        || word.chars().count() > MAX_WORD_CHARS
        || word.chars().any(char::is_control)
        || !word.chars().any(char::is_alphanumeric)
    {
        return Err(AppError::Invalid(format!(
            "give one word or name of up to {MAX_WORD_CHARS} characters"
        )));
    }
    Ok(word.to_string())
}

impl App {
    async fn require_word_check(
        &self,
        id: Uuid,
        word: &str,
    ) -> Result<nf_database::WordCheck, AppError> {
        self.db
            .word_check(id, word)
            .await?
            .ok_or_else(|| AppError::Invalid(format!("\"{word}\" is not being checked")))
    }

    async fn word_detail(
        &self,
        id: Uuid,
        word: &str,
        accepted: Vec<String>,
        segments: &[Segment],
        spoken: &str,
    ) -> Result<WordCheckDetail, AppError> {
        let hearings: HashMap<Uuid, WordHearing> = self
            .db
            .word_hearings(id, word)
            .await?
            .into_iter()
            .map(|h| (h.segment_id, h))
            .collect();
        let mut readings: BTreeMap<String, Reading> = BTreeMap::new();
        let mut passages = Vec::new();
        for segment in segments.iter().filter(|s| mentions(&s.text, word)) {
            let hearing = hearings.get(&segment.id);
            let right = sounds_right(hearing, segment, &accepted);
            let current = hearing.filter(|_| right.is_some());
            let occurrences = current.map(|h| h.occurrences.clone()).unwrap_or_default();
            for occurrence in &occurrences {
                let key = reading_key(&occurrence.heard);
                readings
                    .entry(key.clone())
                    .or_insert_with(|| Reading {
                        accepted: accepted.contains(&key),
                        key,
                        heard: occurrence.heard.clone(),
                        count: 0,
                    })
                    .count += 1;
            }
            passages.push(CheckedPassage {
                segment_id: segment.id,
                production_id: id,
                position: segment.position,
                chapter_title: segment.chapter_title.clone(),
                text: segment.text.clone(),
                original_text: segment.original_text.clone(),
                status: segment.status.clone(),
                takes_asked: segment.takes_asked,
                occurrences,
                verdict: current.and_then(|h| h.verdict.clone()),
                right,
            });
        }
        let mut readings: Vec<Reading> = readings.into_values().collect();
        readings.sort_by(|a, b| b.count.cmp(&a.count).then(a.key.cmp(&b.key)));
        let production = self.require_production(id).await?;
        let job = match production.render_job {
            Some(job) => self.db.job(job).await.ok().filter(|job| {
                !job.status.is_terminal()
                    && job.params["word_check"]["word"]
                        .as_str()
                        .is_some_and(|w| w.eq_ignore_ascii_case(word))
            }),
            None => None,
        };
        Ok(WordCheckDetail {
            word: word.to_string(),
            spoken: (spoken != word).then(|| spoken.to_string()),
            accepted,
            unheard: passages.iter().filter(|p| p.right.is_none()).count(),
            wrong: passages.iter().filter(|p| p.right == Some(false)).count(),
            readings,
            passages,
            job,
        })
    }

    /// Every word being checked in a production, with how it stands.
    pub async fn word_checks(&self, id: Uuid) -> Result<Vec<WordCheckSummary>, AppError> {
        let production = self.require_production(id).await?;
        let readings = production_settings(&production)?.readings(&self.db).await?;
        let segments = self.db.segments(id, None, 0, u32::MAX).await?;
        let mut summaries = Vec::new();
        for check in self.db.word_checks(id).await? {
            let spoken = respell(&check.word, &readings);
            let detail = self
                .word_detail(id, &check.word, check.accepted, &segments, &spoken)
                .await?;
            summaries.push(WordCheckSummary {
                passages: detail.passages.len(),
                unheard: detail.unheard,
                wrong: detail.wrong,
                spoken: detail.spoken,
                word: detail.word,
            });
        }
        Ok(summaries)
    }

    pub async fn word_check(&self, id: Uuid, word: &str) -> Result<WordCheckDetail, AppError> {
        let check = self.require_word_check(id, word).await?;
        let production = self.require_production(id).await?;
        let readings = production_settings(&production)?.readings(&self.db).await?;
        let segments = self.db.segments(id, None, 0, u32::MAX).await?;
        let spoken = respell(&check.word, &readings);
        self.word_detail(id, &check.word, check.accepted, &segments, &spoken)
            .await
    }

    /// Starts listening for `word`, then gives the passages where it sounds wrong up to
    /// `rounds` rounds of new takes. The book is exported again afterwards when it changed.
    pub async fn start_word_check(
        &self,
        id: Uuid,
        word: &str,
        rounds: u32,
    ) -> Result<Job, AppError> {
        let word = clean_word(word)?;
        let rounds = rounds.min(MAX_RETAKE_ROUNDS);
        let job = {
            let _queueing = self.queueing.lock().await;
            let production = self.require_production(id).await?;
            if self
                .unfinished_for(JobKind::ProductionRender, id)
                .await?
                .is_some()
            {
                return Err(AppError::Invalid(
                    "this audiobook is still being generated; check the word when it is done"
                        .into(),
                ));
            }
            self.speech_provider(production.settings["provider"].as_str())?;
            let readings = production_settings(&production)?.readings(&self.db).await?;
            let segments = self.db.segments(id, None, 0, u32::MAX).await?;
            if !segments.iter().any(|s| mentions(&s.text, &word)) {
                return Err(AppError::Invalid(format!("no passage says \"{word}\"")));
            }
            let spoken = respell(&word, &readings);
            self.db
                .save_word_check(id, &word, &first_accepted(&word, &spoken), false)
                .await?;
            // The spelling the check was first saved with.
            let word = self.require_word_check(id, &word).await?.word;
            self.db.retry_failed_segments(id).await?;
            let job = NewJob {
                max_attempts: 2,
                ..NewJob::new(
                    JobKind::ProductionRender,
                    serde_json::json!({
                        "production_id": id,
                        "word_check": WordCheckParams { word, rounds },
                    }),
                )
            };
            let job = self.scheduler.submit(job).await?;
            self.db.set_render_job(id, job.id).await?;
            job
        };
        if rounds > 0 {
            self.export_after(id, job.id).await?;
        }
        Ok(job)
    }

    /// Replaces the readings that count as right.
    pub async fn set_word_accepted(
        &self,
        id: Uuid,
        word: &str,
        accepted: Vec<String>,
    ) -> Result<WordCheckDetail, AppError> {
        let check = self.require_word_check(id, word).await?;
        let mut keys: Vec<String> = accepted.iter().map(|k| reading_key(k)).collect();
        keys.retain(|k| !k.is_empty());
        keys.sort();
        keys.dedup();
        self.db
            .save_word_check(id, &check.word, &keys, true)
            .await?;
        self.word_check(id, &check.word).await
    }

    /// Records a person's verdict on the take of a passage they heard: `right`, `wrong`, or
    /// `None` to go by its reading again.
    pub async fn set_word_verdict(
        &self,
        id: Uuid,
        word: &str,
        segment: Uuid,
        takes_asked: i64,
        verdict: Option<&str>,
    ) -> Result<(), AppError> {
        if verdict.is_some_and(|v| v != "right" && v != "wrong") {
            return Err(AppError::Invalid("verdict is right, wrong or null".into()));
        }
        let check = self.require_word_check(id, word).await?;
        let belongs = self
            .db
            .segment(segment)
            .await?
            .is_some_and(|s| s.production_id == id);
        if !belongs
            || !self
                .db
                .set_word_verdict(segment, &check.word, takes_asked, verdict)
                .await?
        {
            return Err(AppError::Invalid(
                "that take of the passage has not been heard; it may have been replaced".into(),
            ));
        }
        Ok(())
    }

    pub async fn delete_word_check(&self, id: Uuid, word: &str) -> Result<bool, AppError> {
        let check = self.require_word_check(id, word).await?;
        Ok(self.db.delete_word_check(id, &check.word).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passage(text: &str, takes: i64) -> Segment {
        Segment {
            id: Uuid::nil(),
            production_id: Uuid::nil(),
            position: 0,
            chapter: 0,
            chapter_title: "One".into(),
            ends_paragraph: false,
            text: text.into(),
            speaker: None,
            status: "passed".into(),
            audio: Some("000000-0.wav".into()),
            duration_secs: Some(2.0),
            heard: None,
            error: None,
            takes_asked: takes,
            review_note: None,
            quality_issue: None,
            original_text: None,
        }
    }

    fn hearing(takes: i64, heard: &[&str], verdict: Option<&str>) -> WordHearing {
        WordHearing {
            segment_id: Uuid::nil(),
            takes_asked: takes,
            occurrences: heard
                .iter()
                .map(|h| Occurrence {
                    heard: (*h).into(),
                    start_secs: 0.0,
                    end_secs: 0.5,
                })
                .collect(),
            verdict: verdict.map(String::from),
        }
    }

    #[test]
    fn a_take_is_right_when_every_reading_is_accepted_unless_a_person_said_otherwise() {
        let accepted = vec!["tarvel".to_string()];
        let segment = passage("Tarvel and Tarvel.", 1);
        let both = hearing(1, &["Tarvel", "Tarvel's"], None);
        let one_off = hearing(1, &["Tarvel", "Tar ville"], None);
        assert_eq!(sounds_right(Some(&both), &segment, &accepted), Some(true));
        assert_eq!(
            sounds_right(Some(&one_off), &segment, &accepted),
            Some(false)
        );
        let overruled = hearing(1, &["Tar ville"], Some("right"));
        assert_eq!(
            sounds_right(Some(&overruled), &segment, &accepted),
            Some(true)
        );
        let doubted = hearing(1, &["Tarvel"], Some("wrong"));
        assert_eq!(
            sounds_right(Some(&doubted), &segment, &accepted),
            Some(false)
        );
    }

    #[test]
    fn an_older_take_has_not_been_heard() {
        let segment = passage("Tarvel.", 2);
        let old = hearing(1, &["Tarvel"], Some("right"));
        assert_eq!(sounds_right(Some(&old), &segment, &[]), None);
        assert_eq!(sounds_right(None, &segment, &[]), None);
    }

    #[test]
    fn a_passage_opening_with_the_word_is_recognized() {
        assert!(opens_passage("Tarvel's blade fell.", "Tarvel"));
        assert!(opens_passage("\u{201c}Tarvel!\u{201d}", "tarvel"));
        assert!(!opens_passage("Tarveling on.", "Tarvel"));
        assert!(!opens_passage("Then Tarvel.", "Tarvel"));
    }

    #[test]
    fn the_spelling_and_respelling_start_out_accepted() {
        assert_eq!(first_accepted("Tarvel", "Tarvel"), ["tarvel"]);
        assert_eq!(first_accepted("Tarvel", "Tar-vell"), ["tarvel", "tarvell"]);
        assert!(clean_word("  ").is_err());
        assert!(clean_word("--").is_err());
        assert_eq!(clean_word(" Tarvel ").ok().as_deref(), Some("Tarvel"));
    }
}
