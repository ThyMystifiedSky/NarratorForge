//! Compares what should have been said with what a transcription heard.
//!
//! The aim is to catch added, repeated, dropped and garbled passages. Transcribers spell
//! some words their own way ("17th" for "seventeenth", unfamiliar names), so an isolated
//! difference is tolerated and several in a row are not.

use std::collections::HashSet;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct QualityIssue {
    pub message: String,
    pub sample_id: Option<uuid::Uuid>,
}

use serde::{Deserialize, Serialize};

use crate::numbers::{grouping_comma, number_token_spans};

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
    tokenize(text, false)
}

fn tokenize(text: &str, group_digits: bool) -> Vec<(String, std::ops::Range<usize>)> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    let (mut start, mut end) = (0, 0);
    for (at, original) in text.char_indices() {
        if group_digits && original == ',' && grouping_comma(text, at) {
            continue;
        }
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

/// Keep the original byte ranges so the review highlights the same numbers the check scores.
fn comparison_spans(text: &str) -> Vec<(String, std::ops::Range<usize>)> {
    let mut expanded = Vec::new();
    for (word, span) in tokenize(text, true) {
        if word.bytes().all(|b| b.is_ascii_digit())
            && text[..span.start]
                .strip_suffix('.')
                .is_some_and(|prefix| prefix.ends_with(|c: char| c.is_ascii_digit()))
        {
            expanded.push(("point".to_owned(), span.start - 1..span.start));
            for (offset, digit) in word.char_indices() {
                let start = span.start + offset;
                expanded.push((digit.to_string(), start..start + 1));
            }
        } else {
            expanded.push((word, span));
        }
    }
    let (words, spans): (Vec<_>, Vec<_>) = expanded.into_iter().unzip();
    number_token_spans(&words)
        .into_iter()
        .map(|(word, range)| (word, spans[range.start].start..spans[range.end - 1].end))
        .collect()
}

fn tokens(text: &str) -> Vec<String> {
    comparison_spans(text)
        .into_iter()
        .map(|(word, _)| word)
        .collect()
}

/// Even one missing level label in a long list can mean the voice spelled it out.
pub fn wrong_level(expected: &str, heard: &str) -> bool {
    let labels = |s: &str| {
        tokenize(s, false)
            .into_iter()
            .filter_map(|(w, _)| match w.as_str() {
                "level" => Some(false),
                "levels" => Some(true),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let wanted = labels(expected);
    !wanted.is_empty() && wanted != labels(heard)
}

/// A single substitution is enough to change a rank or a count. Compare the
/// normalized values before split-word alignment can merge adjacent digits.
pub fn wrong_count(expected: &str, heard: &str) -> bool {
    let numbers = |s: &str| {
        tokens(s)
            .into_iter()
            .filter(|w| w.starts_with(|c: char| c.is_ascii_digit()))
            .collect::<Vec<_>>()
    };
    let values = numbers(expected);
    !values.is_empty() && values != numbers(heard)
}

/// Joins two neighbouring words when together they are one word of the other text, since
/// recognizers split invented compounds ("Stormwarden" heard as "storm warden").
fn join_split_words(words: Vec<String>, other: &[String]) -> Vec<String> {
    let known: HashSet<&str> = other.iter().map(String::as_str).collect();
    let mut joined = Vec::with_capacity(words.len());
    let mut at = 0;
    while at < words.len() {
        if let Some(next) = words.get(at + 1) {
            let both = format!("{}{next}", words[at]);
            let each_known = known.contains(words[at].as_str()) && known.contains(next.as_str());
            if known.contains(both.as_str()) && !each_known {
                joined.push(both);
                at += 2;
                continue;
            }
        }
        joined.push(words[at].clone());
        at += 1;
    }
    joined
}

/// Word-level edit alignment, counted by kind.
pub fn compare(expected: &str, heard: &str) -> Comparison {
    let stat_readout = crate::narration::stat_label(expected).is_some();
    let expected = tokens(expected);
    let mut heard = join_split_words(tokens(heard), &expected);
    let expected = join_split_words(expected, &heard);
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

    // A missing "unknown" or a changed maximum can otherwise fit within the
    // error allowance of a long list of counters.
    let number = |word: &str| word.as_bytes().first().is_some_and(u8::is_ascii_digit);
    let progress = expected.windows(4).any(|w| {
        number(&w[0]) && w[1] == "out" && w[2] == "of" && (number(&w[3]) || w[3] == "unknown")
    });
    let value = |word: &&String| number(word) || (progress && *word == "unknown");
    let stat_values_match =
        !(stat_readout || progress) || expected.iter().filter(value).eq(heard.iter().filter(value));
    let allowed_errors = 2.max(expected.len() * 15 / 100);
    let passed = stat_values_match
        && !expected.is_empty()
        // With one word, even a single substitution loses the entire passage.
        && (expected.len() != 1 || expected == heard)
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

/// How one piece of a passage's text compares with what was heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Same,
    /// In the text, not heard.
    Missing,
    /// Heard as something else, given in `heard`.
    Changed,
    /// Heard, not in the text; `text` is what was heard.
    Added,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Part {
    pub text: String,
    pub mark: Mark,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heard: Option<String>,
}

/// Alignments beyond this many cells are not worth showing word by word.
const MAX_DIFF_CELLS: usize = 1_000_000;

/// The text cut into pieces marked by how they compare with `heard`, for showing a person
/// where speech went wrong. Punctuation and spaces are kept as unmarked pieces.
pub fn diff(expected: &str, heard: &str) -> Vec<Part> {
    let spans = comparison_spans(expected);
    let words: Vec<String> = spans.iter().map(|(w, _)| w.clone()).collect();
    let heard_words = tokens(heard);
    let heard_words = join_split_words(heard_words, &words);
    let (n, m) = (words.len(), heard_words.len());
    let whole = || {
        vec![Part {
            text: expected.to_string(),
            mark: Mark::Same,
            heard: None,
        }]
    };
    if (n + 1) * (m + 1) > MAX_DIFF_CELLS {
        return whole();
    }

    // cost[i][j]: edits to turn the first i text words into the first j heard words.
    let width = m + 1;
    let mut cost = vec![0_u32; (n + 1) * width];
    for (j, cell) in cost.iter_mut().take(width).enumerate() {
        *cell = j as u32;
    }
    for i in 1..=n {
        cost[i * width] = i as u32;
        for j in 1..=m {
            let wrong = u32::from(words[i - 1] != heard_words[j - 1]);
            cost[i * width + j] = (cost[(i - 1) * width + j - 1] + wrong)
                .min(cost[(i - 1) * width + j] + 1)
                .min(cost[i * width + j - 1] + 1);
        }
    }
    // Walk back: for each text word its mark, and the heard words added before it.
    let mut marks = vec![(Mark::Same, None::<String>); n];
    let mut added_before: Vec<Vec<String>> = vec![Vec::new(); n + 1];
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        let here = cost[i * width + j];
        if i > 0 && j > 0 {
            let wrong = u32::from(words[i - 1] != heard_words[j - 1]);
            if here == cost[(i - 1) * width + j - 1] + wrong {
                if wrong == 1 {
                    marks[i - 1] = (Mark::Changed, Some(heard_words[j - 1].clone()));
                }
                i -= 1;
                j -= 1;
                continue;
            }
        }
        if i > 0 && here == cost[(i - 1) * width + j] + 1 {
            marks[i - 1] = (Mark::Missing, None);
            i -= 1;
        } else {
            added_before[i].insert(0, heard_words[j - 1].clone());
            j -= 1;
        }
    }

    let mut parts: Vec<Part> = Vec::new();
    let mut push = |text: &str, mark: Mark, heard: Option<String>| {
        if text.is_empty() {
            return;
        }
        if mark == Mark::Same
            && let Some(last) = parts.last_mut()
            && last.mark == Mark::Same
        {
            last.text.push_str(text);
            return;
        }
        parts.push(Part {
            text: text.to_string(),
            mark,
            heard,
        });
    };
    let mut at = 0;
    for (index, (_, span)) in spans.iter().enumerate() {
        push(&expected[at..span.start], Mark::Same, None);
        for word in &added_before[index] {
            push(word, Mark::Added, None);
        }
        let (mark, heard) = marks[index].clone();
        push(&expected[span.clone()], mark, heard);
        at = span.end;
    }
    for word in &added_before[n] {
        push(word, Mark::Added, None);
    }
    push(&expected[at..], Mark::Same, None);
    if parts.is_empty() { whole() } else { parts }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "The lamp in the window had been dark for three nights.";

    #[test]
    fn a_sound_effect_cannot_pass_as_silence_or_different_words() {
        assert!(compare("Whoosh!", "whoosh").passed);
        for heard in ["", "her", "whoosh her", "they will be able to kill her"] {
            assert!(!compare("Whoosh!", heard).passed);
        }
    }

    #[test]
    fn progress_totals_must_survive_transcription() {
        let text = crate::narration::speakable("Path 0/??? | Skill 0/500", &[]);
        assert!(
            compare(
                &text,
                "Path zero out of unknown, skill zero out of five hundred"
            )
            .passed
        );
        assert!(!compare(&text, "Path zero out of, skill zero out of five hundred").passed);
        assert!(
            !compare(
                &text,
                "Path zero out of unknown, skill zero out of six hundred"
            )
            .passed
        );
    }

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
    fn every_level_label_must_be_spoken() {
        let line = "Dodge Level 50, Block Level 12, Taunt Level 7.";
        assert!(!wrong_level(
            line,
            "Dodge level fifty, Block level twelve, Taunt level seven."
        ));
        for bad in ["L V L", "L.V.L.", "lvl", "el vee el", "", "levels"] {
            assert!(wrong_level(
                line,
                &format!("Dodge Level 50, Block {bad} 12, Taunt Level 7.")
            ));
        }
    }

    #[test]
    fn different_numbers_still_differ() {
        assert!(wrong_count(
            "Level five hundred and thirty-five",
            "level five three five"
        ));
        assert!(wrong_count(
            "Level five hundred and thirty-five",
            "level 545"
        ));
        assert!(!wrong_count(
            "Level five hundred and thirty-five",
            "level 535"
        ));
        // Counting aloud is not a sum, and a wrong number is still wrong.
        assert!(!wrong_count("five point zero five", "5.05"));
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
    fn stat_readouts_reject_incorrect_values() {
        assert!(compare("Agility: 8", "Agility, eight.").passed);
        assert!(!compare("Agility: 8", "Agility, nine.").passed);
        assert!(!compare("Health: 47/42", "Health forty-two out of forty-seven.").passed);
    }

    #[test]
    fn garbled_speech_and_silence_fail() {
        assert!(!compare(LINE, "a ramp on a widow has seen bark or free flights").passed);
        assert!(!compare(LINE, "").passed);
        assert!(!compare("", "").passed);
    }

    #[test]
    fn names_the_recognizer_splits_in_two_still_match() {
        let text = "The Stormwarden snorted and looked at Esmira.";
        let result = compare(text, "The storm warden snorted and looked at Esmira.");
        assert_eq!((result.errors(), result.passed), (0, true));
        // The other way round too.
        assert_eq!(compare("Storm Warden", "stormwarden").errors(), 0);
        // Two real words of the text are not merged.
        assert_eq!(
            compare("every one of them, everyone", "every one of them everyone").errors(),
            0
        );
    }

    #[test]
    fn review_preserves_grouped_numbers_and_marks_only_wrong_totals() {
        let text = "Path: 0 out of 1,000, next 0 out of 2,500.";
        let parts = diff(text, "Path zero out of one thousand next zero out of 2501");
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].mark, Mark::Same);
        assert_eq!(parts[1].text, "2,500");
        assert_eq!(parts[1].mark, Mark::Changed);
        assert_eq!(parts[1].heard.as_deref(), Some("2501"));
        assert_eq!(
            parts.iter().map(|p| p.text.as_str()).collect::<String>(),
            text
        );
    }

    #[test]
    fn a_diff_marks_missing_changed_and_added_words_in_the_original_text() {
        let parts = diff(
            "He looked at Esmira, then left.",
            "he looked at his mira then left quickly",
        );
        let shown: Vec<(&str, Mark, Option<&str>)> = parts
            .iter()
            .map(|p| (p.text.as_str(), p.mark, p.heard.as_deref()))
            .collect();
        assert_eq!(
            shown,
            [
                ("He looked at ", Mark::Same, None),
                ("his", Mark::Added, None),
                ("Esmira", Mark::Changed, Some("mira")),
                (", then left", Mark::Same, None),
                ("quickly", Mark::Added, None),
                (".", Mark::Same, None),
            ]
        );
        let dropped = diff("One two three.", "one three");
        assert!(
            dropped
                .iter()
                .any(|p| p.text == "two" && p.mark == Mark::Missing)
        );
        // The pieces always put the text back together, apart from added words.
        let text: String = dropped
            .iter()
            .filter(|p| p.mark != Mark::Added)
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(text, "One two three.");
    }

    #[test]
    fn unspaced_scripts_are_compared_per_character() {
        assert!(compare("今天天气很好。", "今天天气很好").passed);
        assert!(!compare("今天天气很好。", "今天天气很好今天天气很好").passed);
    }
}
