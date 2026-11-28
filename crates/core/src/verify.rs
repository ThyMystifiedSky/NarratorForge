//! Compares what should have been said with what a transcription heard.
//!
//! The aim is to catch added, repeated, dropped and garbled passages. Transcribers spell
//! some words their own way ("17th" for "seventeenth", unfamiliar names), so an isolated
//! difference is tolerated and several in a row are not.

use serde::{Deserialize, Serialize};

use crate::numbers::{as_digits, join_digit_groups};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    /// The kept take says what the text says.
    Passed,
    /// No take passed; the closest one was kept for a person to judge.
    NeedsReview,
    NotChecked,
}

/// One generated attempt and what was heard in it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Take {
    pub seed: u32,
    pub heard: String,
    pub comparison: Comparison,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Verification {
    pub status: VerificationStatus,
    /// Why nothing was checked.
    pub reason: Option<String>,
    pub takes: Vec<Take>,
    /// Index into `takes` of the audio that was kept.
    pub kept: usize,
}

impl Verification {
    pub fn not_checked(reason: impl Into<String>) -> Self {
        Self {
            status: VerificationStatus::NotChecked,
            reason: Some(reason.into()),
            takes: Vec::new(),
            kept: 0,
        }
    }
}

/// Texts longer than this are not compared; synthesis requests are far shorter.
const MAX_TOKENS: usize = 4_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comparison {
    pub expected_words: usize,
    pub heard_words: usize,
    pub substituted: usize,
    /// Heard but not in the text.
    pub added: usize,
    /// In the text but not heard.
    pub missing: usize,
    pub passed: bool,
}

impl Comparison {
    pub fn errors(&self) -> usize {
        self.substituted + self.added + self.missing
    }
}

/// Chinese and Japanese are written without spaces, so each such character is one token.
fn is_unspaced(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

/// Lower-case words with the byte range each came from, ignoring punctuation.
pub fn token_spans(text: &str) -> Vec<(String, std::ops::Range<usize>)> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    let (mut start, mut end) = (0, 0);
    for (at, original) in text.char_indices() {
        let after = at + original.len_utf8();
        for c in original.to_lowercase() {
            let apostrophe = matches!(c, '\'' | '\u{2019}');
            if c.is_alphanumeric() && !is_unspaced(c) {
                if word.is_empty() {
                    start = at;
                }
                word.push(c);
                end = after;
            } else if apostrophe && !word.is_empty() {
                // "don't" and "dont" are the same word.
            } else {
                if !word.is_empty() {
                    tokens.push((std::mem::take(&mut word), start..end));
                }
                if is_unspaced(c) {
                    tokens.push((c.to_string(), at..after));
                }
            }
        }
    }
    if !word.is_empty() {
        tokens.push((word, start..end));
    }
    tokens
}

/// The words of a text as they are compared: numbers count the same however they are written.
fn tokens(text: &str) -> Vec<String> {
    let words = token_spans(&join_digit_groups(text))
        .into_iter()
        .map(|(word, _)| word)
        .collect();
    as_digits(words)
}

/// Word-level edit alignment, counted by kind.
pub fn compare(expected: &str, heard: &str) -> Comparison {
    let expected = tokens(expected);
    let mut heard = tokens(heard);
    heard.truncate(MAX_TOKENS);
    let expected = &expected[..expected.len().min(MAX_TOKENS)];

    // Each cell holds (cost, substituted, added, missing) of the best alignment so far.
    type Cell = (usize, usize, usize, usize);
    let mut previous: Vec<Cell> = (0..=heard.len()).map(|j| (j, 0, j, 0)).collect();
    for (i, word) in expected.iter().enumerate() {
        let mut current: Vec<Cell> = Vec::with_capacity(heard.len() + 1);
        current.push((i + 1, 0, 0, i + 1));
        for (j, got) in heard.iter().enumerate() {
            let (cost, sub, add, miss) = previous[j];
            let wrong = usize::from(word != got);
            let diagonal = (cost + wrong, sub + wrong, add, miss);
            let (cost, sub, add, miss) = previous[j + 1];
            let dropped = (cost + 1, sub, add, miss + 1);
            let (cost, sub, add, miss) = current[j];
            let extra = (cost + 1, sub, add + 1, miss);
            // On equal cost prefer a match or substitution.
            let best = [diagonal, dropped, extra]
                .into_iter()
                .min_by_key(|cell| cell.0)
                .unwrap_or(diagonal);
            current.push(best);
        }
        previous = current;
    }
    let (_, substituted, added, missing) = previous[heard.len()];

    let allowed_errors = 2.max(expected.len() * 15 / 100);
    let passed = !expected.is_empty()
        && added < 2
        && missing < 2
        && substituted + added + missing <= allowed_errors;
    Comparison {
        expected_words: expected.len(),
        heard_words: heard.len(),
        substituted,
        added,
        missing,
        passed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "The lamp in the window had been dark for three nights.";

    #[test]
    fn exact_speech_passes_regardless_of_punctuation_and_case() {
        let result = compare(
            LINE,
            "the lamp in the window, had been DARK for three nights",
        );
        assert_eq!((result.errors(), result.passed), (0, true));
        assert!(compare("Don\u{2019}t stop.", "dont stop").passed);
    }

    // The next three are transcriptions of real defective clips from the stability run.
    #[test]
    fn a_sentence_spoken_twice_fails() {
        let result = compare(LINE, &format!("{LINE} {LINE}"));
        assert_eq!((result.added, result.passed), (11, false));
    }

    #[test]
    fn invented_trailing_words_fail() {
        for heard in ["such are my coat", "for Eda's dress"] {
            let result = compare(LINE, &format!("{LINE} {heard}"));
            assert!(!result.passed, "{heard}: {result:?}");
        }
    }

    #[test]
    fn dropped_words_fail() {
        let result = compare(LINE, "The lamp had been dark for three nights.");
        assert_eq!((result.missing, result.passed), (3, false));
    }

    #[test]
    fn transcription_spelling_habits_are_tolerated() {
        let text = "On the seventeenth step the wood sighed, and Marta stopped to listen.";
        let result = compare(
            text,
            "On the 17th step the woods sighed, and Marta stopped to listen.",
        );
        // "woods" is the one difference; "17th" is the same number.
        assert_eq!((result.substituted, result.passed), (1, true));
        // One filler word is not worth a retake.
        assert!(compare(LINE, &format!("{LINE} ah")).passed);
    }

    #[test]
    fn numbers_match_however_they_are_written() {
        for (text, heard) in [
            ("One hundred coins.", "100 coins."),
            (
                "Level two hundred and forty-six awaits.",
                "Level 246 awaits.",
            ),
            (
                "It has grown to Level 185!",
                "It has grown to level one hundred eighty five.",
            ),
            ("She paid 1,000 marks.", "She paid a thousand marks."),
            ("On the seventeenth day.", "On the 17th day."),
            ("The twenty-first gate.", "The 21st gate."),
            ("Three million, five hundred thousand.", "3,500,000"),
        ] {
            let result = compare(text, heard);
            assert_eq!(
                (result.errors(), result.passed),
                (0, true),
                "{text} / {heard}"
            );
        }
    }

    #[test]
    fn different_numbers_still_differ() {
        // Counting aloud is not a sum, and a wrong number is still wrong.
        assert_eq!(compare("one two three", "6").errors(), 3);
        assert!(compare("Take twenty and one more.", "Take twenty and one more.").passed);
        assert_eq!(compare("Level 246.", "Level 264.").errors(), 1);
        assert_eq!(compare("twenty five", "20 5").errors(), 2);
        // Words that only look like parts of a number stay words.
        assert_eq!(
            compare("a hundred and a half", "100 and a half").errors(),
            0
        );
        assert_eq!(
            compare("a half and a quarter", "a half and a quarter").errors(),
            0
        );
    }

    #[test]
    fn garbled_speech_and_silence_fail() {
        assert!(!compare(LINE, "a ramp on a widow has seen bark or free flights").passed);
        assert!(!compare(LINE, "").passed);
        assert!(!compare("", "").passed);
    }

    #[test]
    fn unspaced_scripts_are_compared_per_character() {
        assert!(compare("今天天气很好。", "今天天气很好").passed);
        assert!(!compare("今天天气很好。", "今天天气很好今天天气很好").passed);
    }
}
