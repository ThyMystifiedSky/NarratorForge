//! How the narrator said a word in their own audiobooks, from the aligned dataset samples.
//! Hearing the real reading is the surest guide to a respelling.

use std::collections::{HashMap, HashSet};

use nf_core::hearing::{HeardWord, Occurrence, locate};
use nf_core::narration::mentions;
use serde::Serialize;
use uuid::Uuid;

use crate::app::{App, AppError};

/// Readings offered for one word.
const MAX_READINGS: usize = 6;

#[derive(Debug, Serialize)]
pub struct NarratorReading {
    pub sample_id: Uuid,
    pub dataset: String,
    pub text: String,
    /// Where the word is, in seconds from the start of the sample's audio.
    pub occurrence: Option<Occurrence>,
}

impl App {
    /// Up to six dataset samples in which the production's narrator says `word`, most
    /// confidently aligned first. Datasets of other narrators are used only when none of
    /// this narrator's mention it.
    pub async fn narrator_says(
        &self,
        production: Uuid,
        word: &str,
    ) -> Result<Vec<NarratorReading>, AppError> {
        let production = self.require_production(production).await?;
        let word = word.trim();
        if word.is_empty() || !word.chars().any(char::is_alphanumeric) {
            return Err(AppError::Invalid("give a word".into()));
        }
        let datasets = self.db.datasets().await?;
        let names: HashMap<Uuid, String> =
            datasets.iter().map(|d| (d.id, d.name.clone())).collect();
        let mut found = Vec::new();
        for narrator in [Some(production.narrator.as_str()), None] {
            found = self
                .db
                .samples_mentioning(word, narrator, 200)
                .await?
                .into_iter()
                .filter(|s| mentions(s.corrected.as_deref().unwrap_or(&s.text), word))
                .collect();
            if !found.is_empty() {
                break;
            }
        }
        let mut seen = HashSet::new();
        found.retain(|s| {
            seen.insert((
                s.recording_id,
                s.file_position,
                (s.start_secs * 10.0) as i64,
            ))
        });
        found.truncate(MAX_READINGS);
        let mut readings = Vec::new();
        for sample in found {
            let words: Vec<HeardWord> = self
                .sample_words(&sample)
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|w| w.end_secs > sample.start_secs && w.start_secs < sample.end_secs)
                .map(|w| HeardWord {
                    text: w.text,
                    start_secs: (w.start_secs - sample.start_secs).max(0.0),
                    end_secs: w.end_secs - sample.start_secs,
                })
                .collect();
            let text = sample
                .corrected
                .clone()
                .unwrap_or_else(|| sample.text.clone());
            readings.push(NarratorReading {
                sample_id: sample.id,
                dataset: names.get(&sample.dataset_id).cloned().unwrap_or_default(),
                occurrence: locate(&text, word, &words).into_iter().next(),
                text,
            });
        }
        Ok(readings)
    }
}
