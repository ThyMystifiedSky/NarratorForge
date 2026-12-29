//! The alignment editor: a sample's cut shown against the words the transcript heard around
//! it, and moved by hand when the automatic cut clipped or overran a word.

use nf_database::SampleRow;
use nf_providers::TimedWord;
use serde::Serialize;
use uuid::Uuid;

use crate::app::{App, AppError};

/// Seconds of recording shown either side of a cut, at most.
pub const MAX_PAD_SECS: f64 = 10.0;
/// Shortest and longest cut accepted, in seconds.
const MIN_CUT_SECS: f64 = 0.3;
const MAX_CUT_SECS: f64 = 60.0;

#[derive(Debug, Serialize)]
pub struct AlignedWord {
    #[serde(flatten)]
    pub word: TimedWord,
    /// Wholly inside the cut.
    pub inside: bool,
}

#[derive(Debug, Serialize)]
pub struct Alignment {
    pub sample: SampleRow,
    /// The span of recording the window's audio covers, in seconds within the file.
    pub window_start: f64,
    pub window_end: f64,
    pub words: Vec<AlignedWord>,
    /// The dataset has to be exported again before training sees a changed cut.
    pub dataset_exported: bool,
}

/// Where the window starts for a cut beginning at `start`.
pub fn window_start(start: f64, pad: f64) -> f64 {
    (start - pad.clamp(0.0, MAX_PAD_SECS)).max(0.0)
}

/// The words heard wholly inside a cut, joined.
fn heard_inside(words: &[TimedWord], start: f64, end: f64) -> String {
    words
        .iter()
        .filter(|w| inside(w, start, end))
        .map(|w| w.text.trim())
        .collect::<Vec<_>>()
        .join(" ")
}

fn inside(word: &TimedWord, start: f64, end: f64) -> bool {
    // A hundredth of a second of slack: cuts snapped to a word edge are stored rounded.
    word.start_secs >= start - 0.01 && word.end_secs <= end + 0.01
}

impl App {
    async fn sample_or_invalid(&self, id: Uuid) -> Result<SampleRow, AppError> {
        self.db
            .sample(id)
            .await?
            .ok_or_else(|| AppError::Invalid("no such sample".into()))
    }

    /// The words of the transcript chapter a sample was cut from.
    pub(crate) async fn sample_words(
        &self,
        sample: &SampleRow,
    ) -> Result<Vec<TimedWord>, AppError> {
        let transcript = self
            .db
            .transcripts(sample.recording_id, self.transcription_model.revision)
            .await?
            .into_iter()
            .find(|(chapter, _)| *chapter == sample.chapter);
        match transcript {
            Some((_, words)) => serde_json::from_str(&words)
                .map_err(|e| AppError::Invalid(format!("the transcript cannot be read: {e}"))),
            None => Ok(Vec::new()),
        }
    }

    pub async fn sample_alignment(&self, id: Uuid, pad: f64) -> Result<Alignment, AppError> {
        let sample = self.sample_or_invalid(id).await?;
        let dataset = self.db.require_dataset(sample.dataset_id).await?;
        let pad = pad.clamp(0.0, MAX_PAD_SECS);
        let window_start = window_start(sample.start_secs, pad);
        let window_end = sample.end_secs + pad;
        let words = self
            .sample_words(&sample)
            .await?
            .into_iter()
            .filter(|w| w.end_secs > window_start && w.start_secs < window_end)
            .map(|word| AlignedWord {
                inside: inside(&word, sample.start_secs, sample.end_secs),
                word,
            })
            .collect();
        Ok(Alignment {
            sample,
            window_start,
            window_end,
            words,
            dataset_exported: dataset.exported_at.is_some(),
        })
    }

    /// Moves a sample's cut. What the transcript heard inside it is updated to match.
    pub async fn recut_sample(
        &self,
        id: Uuid,
        start: f64,
        end: f64,
    ) -> Result<SampleRow, AppError> {
        let invalid = |message: String| AppError::Invalid(message);
        if !start.is_finite() || !end.is_finite() || start < 0.0 {
            return Err(invalid(
                "a cut needs a start and an end in the recording".into(),
            ));
        }
        let length = end - start;
        if !(MIN_CUT_SECS..=MAX_CUT_SECS).contains(&length) {
            return Err(invalid(format!(
                "a cut must last between {MIN_CUT_SECS} and {MAX_CUT_SECS} seconds"
            )));
        }
        let sample = self.sample_or_invalid(id).await?;
        self.not_exporting(sample.dataset_id).await?;
        let words = self.sample_words(&sample).await?;
        let heard = if words.is_empty() {
            sample.heard.clone()
        } else {
            heard_inside(&words, start, end)
        };
        // Milliseconds are finer than any edit made by hand.
        let round = |secs: f64| (secs * 1000.0).round() / 1000.0;
        self.db
            .recut_sample(id, round(start), round(end), &heard)
            .await?;
        self.sample_or_invalid(id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start: f64, end: f64) -> TimedWord {
        TimedWord {
            text: text.into(),
            start_secs: start,
            end_secs: end,
            confidence: Some(0.9),
        }
    }

    #[test]
    fn only_words_wholly_inside_the_cut_are_heard() {
        let words = [
            word("The", 1.0, 1.2),
            word(" ferry", 1.25, 1.6),
            word("left", 1.7, 2.0),
        ];
        assert_eq!(heard_inside(&words, 1.0, 1.6), "The ferry");
        // A word cut through is not inside.
        assert_eq!(heard_inside(&words, 1.1, 1.9), "ferry");
        assert_eq!(heard_inside(&words, 0.995, 2.005), "The ferry left");
    }

    #[test]
    fn the_window_never_starts_before_the_recording() {
        assert_eq!(window_start(1.0, 2.0), 0.0);
        assert_eq!(window_start(5.0, 2.0), 3.0);
        assert_eq!(window_start(50.0, 99.0), 40.0);
    }
}
