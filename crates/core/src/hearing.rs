//! Where one word is said in a generated passage and what a recognizer heard there.
//!
//! The word check proves that a passage says roughly what its text says. It cannot tell a
//! name said well from one said badly, especially when the recognizer was told the name.
//! Here the recognizer is not told; the words it heard where the name should be, with their
//! times, let a person play just that moment of every passage and judge the name by ear.

use serde::{Deserialize, Serialize};

/// A word the recognizer heard, with its time in the clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeardWord {
    pub text: String,
    pub start_secs: f64,
    pub end_secs: f64,
}

/// One place in a passage where the checked word is said.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Occurrence {
    /// What was heard there, as the recognizer wrote it; empty when nothing was.
    pub heard: String,
    pub start_secs: f64,
    pub end_secs: f64,
}

/// How long a place is assumed to last when nothing was heard there and no later word
/// bounds it.
const UNHEARD_SECS: f64 = 1.0;

/// Lower-case runs of letters and digits. Apostrophes split words, so "Tarvel's" gives
/// "tarvel" and "s" on both sides of a comparison.
fn pieces(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The form heard readings are grouped by: lower case, letters and digits only, without a
/// possessive ending. "Tarvel's," and "tarvel" are the same reading.
pub fn reading_key(heard: &str) -> String {
    let trimmed = heard
        .trim()
        .trim_end_matches(|c: char| !c.is_alphanumeric());
    let lower = trimmed.to_lowercase();
    let base = lower
        .strip_suffix("'s")
        .or_else(|| lower.strip_suffix("\u{2019}s"))
        .unwrap_or(&lower);
    base.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// For each text piece, the heard piece aligned with it (`None` when missing), and for each
/// gap before text piece `i` (and after the last), the heard pieces inserted there.
fn align(text: &[String], heard: &[String]) -> (Vec<Option<usize>>, Vec<Vec<usize>>) {
    let (n, m) = (text.len(), heard.len());
    let width = m + 1;
    let mut cost = vec![0_u32; (n + 1) * width];
    for (j, cell) in cost.iter_mut().take(width).enumerate() {
        *cell = j as u32;
    }
    for i in 1..=n {
        cost[i * width] = i as u32;
        for j in 1..=m {
            let wrong = u32::from(text[i - 1] != heard[j - 1]);
            cost[i * width + j] = (cost[(i - 1) * width + j - 1] + wrong)
                .min(cost[(i - 1) * width + j] + 1)
                .min(cost[i * width + j - 1] + 1);
        }
    }
    let mut matched = vec![None; n];
    let mut inserted = vec![Vec::new(); n + 1];
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        let here = cost[i * width + j];
        if i > 0 && j > 0 {
            let wrong = u32::from(text[i - 1] != heard[j - 1]);
            if here == cost[(i - 1) * width + j - 1] + wrong {
                matched[i - 1] = Some(j - 1);
                i -= 1;
                j -= 1;
                continue;
            }
        }
        if i > 0 && here == cost[(i - 1) * width + j] + 1 {
            i -= 1;
        } else {
            inserted[i].insert(0, j - 1);
            j -= 1;
        }
    }
    (matched, inserted)
}

/// Every place `spoken` (how the voice was told to say the word, one or more words) is said
/// in `text` (what the voice was given), with what was heard there.
pub fn locate(text: &str, spoken: &str, heard: &[HeardWord]) -> Vec<Occurrence> {
    let target = pieces(spoken);
    let text = pieces(text);
    if target.is_empty() || text.len() < target.len() {
        return Vec::new();
    }
    // Each heard piece remembers which recognized word it came from.
    let mut heard_pieces = Vec::new();
    let mut owner = Vec::new();
    for (index, word) in heard.iter().enumerate() {
        for piece in pieces(&word.text) {
            heard_pieces.push(piece);
            owner.push(index);
        }
    }
    let (matched, inserted) = align(&text, &heard_pieces);
    let mut found = Vec::new();
    let mut at = 0;
    while at + target.len() <= text.len() {
        if text[at..at + target.len()] != target[..] {
            at += 1;
            continue;
        }
        let end = at + target.len();
        // Pieces aligned with the word, and pieces heard in the gaps around and inside it,
        // since a name said badly is often heard as two words.
        let mut pieces_here: Vec<usize> = inserted[at].clone();
        for i in at..end {
            pieces_here.extend(matched[i]);
            pieces_here.extend(inserted[i + 1].iter().copied());
        }
        pieces_here.sort_unstable();
        let mut words: Vec<usize> = pieces_here.iter().map(|&p| owner[p]).collect();
        words.dedup();
        let occurrence = if let (Some(&first), Some(&last)) = (words.first(), words.last()) {
            Occurrence {
                heard: words
                    .iter()
                    .map(|&w| heard[w].text.trim())
                    .collect::<Vec<_>>()
                    .join(" ")
                    .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '\u{2019}')
                    .to_string(),
                start_secs: heard[first].start_secs,
                end_secs: heard[last].end_secs,
            }
        } else {
            // Nothing heard: the gap between the neighbouring heard words.
            let before = (0..at).rev().find_map(|i| matched[i]).map(|p| owner[p]);
            let after = (end..text.len()).find_map(|i| matched[i]).map(|p| owner[p]);
            let start = before.map_or(0.0, |w| heard[w].end_secs);
            Occurrence {
                heard: String::new(),
                start_secs: start,
                end_secs: after.map_or(start + UNHEARD_SECS, |w| heard[w].start_secs),
            }
        };
        found.push(occurrence);
        at = end;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(words: &[(&str, f64, f64)]) -> Vec<HeardWord> {
        words
            .iter()
            .map(|&(text, start_secs, end_secs)| HeardWord {
                text: text.into(),
                start_secs,
                end_secs,
            })
            .collect()
    }

    #[test]
    fn a_name_heard_right_is_found_with_its_time() {
        let words = heard(&[
            ("Then", 0.0, 0.3),
            ("Tarvel's", 0.3, 0.9),
            ("blade", 0.9, 1.2),
            ("fell.", 1.2, 1.5),
        ]);
        let found = locate("Then Tarvel's blade fell.", "Tarvel", &words);
        assert_eq!(
            found,
            vec![Occurrence {
                heard: "Tarvel's".into(),
                start_secs: 0.3,
                end_secs: 0.9
            }]
        );
        assert_eq!(reading_key(&found[0].heard), "tarvel");
    }

    #[test]
    fn a_name_heard_as_two_words_keeps_both() {
        let words = heard(&[
            ("Ask", 0.0, 0.2),
            ("Tar", 0.2, 0.5),
            ("ville", 0.5, 0.8),
            ("now.", 0.8, 1.0),
        ]);
        let found = locate("Ask Tarvel now.", "Tarvel", &words);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].heard, "Tar ville");
        assert_eq!((found[0].start_secs, found[0].end_secs), (0.2, 0.8));
        assert_eq!(reading_key(&found[0].heard), "tarville");
    }

    #[test]
    fn every_occurrence_is_found_and_an_unheard_one_spans_the_gap() {
        let words = heard(&[("Orin", 0.0, 0.4), ("met", 0.4, 0.6), ("him.", 1.4, 1.6)]);
        let found = locate("Orin met Orin him.", "Orin", &words);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].heard, "Orin");
        assert_eq!(found[1].heard, "");
        assert_eq!((found[1].start_secs, found[1].end_secs), (0.6, 1.4));
    }

    #[test]
    fn a_respelling_of_several_words_is_located() {
        let words = heard(&[("Kay", 0.1, 0.3), ("Vesh", 0.3, 0.6), ("waits.", 0.6, 1.0)]);
        let found = locate("Kay-vesh waits.", "Kay-vesh", &words);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].heard, "Kay Vesh");
        assert_eq!(reading_key(&found[0].heard), "kayvesh");
    }

    #[test]
    fn readings_group_without_case_punctuation_or_possessive() {
        assert_eq!(reading_key("Tarvel's,"), "tarvel");
        assert_eq!(reading_key("TARVEL"), "tarvel");
        assert_eq!(reading_key("Tar-ville."), "tarville");
        assert_eq!(reading_key(""), "");
    }
}
