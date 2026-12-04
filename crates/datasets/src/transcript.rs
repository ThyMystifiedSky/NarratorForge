//! Samples from a transcript alone, for narration whose ebook is not available. The text is
//! what the recognizer heard, so nothing checks it: a sample with any doubtful word is held
//! back.

use crate::echo::merge_echoes;
use crate::{Rejection, Sample, SegmentOptions, SpokenWord, segment};

/// A word the recognizer was less sure of than this holds its sample back.
pub const MIN_WORD_PROBABILITY: f64 = 0.5;

/// `words` must belong to one audio chapter. A sample's `confidence` is the probability of
/// its least certain word.
pub fn segment_transcript(words: &[SpokenWord], options: SegmentOptions) -> Vec<Sample> {
    // Merged before the text is taken from the words, or an echo would be written into it.
    let words = &merge_echoes(words)[..];
    let text = words
        .iter()
        .map(|w| w.text.trim())
        .collect::<Vec<_>>()
        .join(" ");
    let (_, mut samples) = segment(&[text], words, options);
    for sample in &mut samples {
        sample.ebook_span = None;
        let inside = |w: &&SpokenWord| {
            w.start_secs >= sample.speech_start_secs - 1e-6
                && w.end_secs <= sample.speech_end_secs + 1e-6
        };
        sample.confidence = words
            .iter()
            .filter(inside)
            .map(|w| w.confidence.unwrap_or(0.0))
            .fold(1.0, f64::min);
        if sample.confidence < MIN_WORD_PROBABILITY {
            sample.rejection.get_or_insert(Rejection::LowConfidence);
        }
    }
    samples
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(script: &[(&str, f64)]) -> Vec<SpokenWord> {
        script
            .iter()
            .enumerate()
            .map(|(i, &(text, probability))| SpokenWord {
                text: text.into(),
                file: 0,
                chapter: 0,
                start_secs: i as f64 * 0.8,
                end_secs: i as f64 * 0.8 + 0.7,
                confidence: Some(probability),
            })
            .collect()
    }

    #[test]
    fn text_is_what_was_heard_and_doubtful_words_hold_a_sample_back() {
        let spoken = words(&[
            ("The", 0.99),
            ("ferry", 0.98),
            ("left", 0.97),
            ("at", 0.99),
            ("dawn.", 0.96),
            ("Torvalen", 0.31),
            ("watched", 0.99),
            ("it", 0.99),
            ("go", 0.98),
            ("quietly.", 0.97),
        ]);
        let samples = segment_transcript(&spoken, SegmentOptions::default());
        assert_eq!(samples.len(), 2, "{samples:#?}");
        assert_eq!(samples[0].text, "The ferry left at dawn.");
        assert_eq!(samples[0].rejection, None);
        assert!((samples[0].confidence - 0.96).abs() < 1e-9);
        assert_eq!(samples[1].text, "Torvalen watched it go quietly.");
        assert_eq!(samples[1].rejection, Some(Rejection::LowConfidence));
        assert!(samples.iter().all(|s| s.differences.is_empty()));
    }
}
