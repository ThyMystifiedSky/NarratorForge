//! From aligned words to sentences with times and differences, and from those to samples
//! of a usable length.

use std::ops::Range;

use nf_core::verify::token_spans;
use serde::{Deserialize, Serialize};

use crate::{SpokenWord, align, sentences};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SegmentOptions {
    pub min_secs: f64,
    pub max_secs: f64,
    /// Share of words that must match for a sample to be included without review.
    pub min_confidence: f64,
    /// Longest silence inside a sample.
    pub max_gap_secs: f64,
}

impl Default for SegmentOptions {
    fn default() -> Self {
        Self {
            min_secs: 3.0,
            max_secs: 15.0,
            min_confidence: 0.92,
            max_gap_secs: 2.0,
        }
    }
}

/// Where the book and the narration disagree. Neither is altered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Difference {
    pub written: String,
    pub heard: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SentenceMatch {
    pub section: u32,
    /// Exactly as written in the book.
    pub text: String,
    pub heard: String,
    pub differences: Vec<Difference>,
    /// Matched words over the longer of the written and spoken word counts.
    pub confidence: f64,
    /// Both the first and last words matched, so the times can be trusted.
    pub edges_matched: bool,
    /// Absent when not enough of the sentence was found in the audio.
    pub time: Option<(u32, u32, f64, f64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rejection {
    LowConfidence,
    UncertainBoundary,
    TooShort,
    TooLong,
}

/// A candidate training sample: one or more consecutive sentences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub section: u32,
    pub file: u32,
    pub chapter: u32,
    pub start_secs: f64,
    pub end_secs: f64,
    pub text: String,
    pub heard: String,
    pub differences: Vec<Difference>,
    pub confidence: f64,
    /// `None` means included.
    pub rejection: Option<Rejection>,
}

struct Token {
    text: String,
    section: u32,
    span: Range<usize>,
}

/// Padding kept around a sample, never reaching into a neighbouring word.
const LEAD_SECS: f64 = 0.10;
const TAIL_SECS: f64 = 0.20;

/// Aligns the whole book to the whole narration, then times each sentence.
fn match_sentences(
    sections: &[String],
    spoken: &[SpokenWord],
) -> Vec<(SentenceMatch, Range<usize>)> {
    // One spoken word can hold several tokens ("twenty-one"); all share its times.
    let mut spoken_tokens = Vec::new();
    let mut owner = Vec::new();
    for (index, word) in spoken.iter().enumerate() {
        for (token, _) in token_spans(&word.text) {
            spoken_tokens.push(token);
            owner.push(index);
        }
    }
    let mut book = Vec::new();
    let mut ranges = Vec::new();
    for (section, text) in (0_u32..).zip(sections) {
        for sentence in sentences(text) {
            let first = book.len();
            for (token, span) in token_spans(&text[sentence.span.clone()]) {
                book.push(Token {
                    text: token,
                    section,
                    span: sentence.span.start + span.start..sentence.span.start + span.end,
                });
            }
            if book.len() > first {
                ranges.push((section, sentence.span, first..book.len()));
            }
        }
    }
    let words: Vec<String> = book.iter().map(|t| t.text.clone()).collect();
    let matches = align(&words, &spoken_tokens);

    let join = |range: Range<usize>| {
        let mut previous = None;
        let mut out = Vec::new();
        for token in range {
            let word = owner[token];
            if previous != Some(word) {
                out.push(spoken[word].text.trim());
                previous = Some(word);
            }
        }
        out.join(" ")
    };

    ranges
        .into_iter()
        .map(|(section, span, tokens)| {
            let hits: Vec<(usize, usize)> = tokens
                .clone()
                .filter_map(|i| matches[i].map(|m| (i, m)))
                .collect();
            let text = sections[section as usize][span].to_string();
            let (Some(&(first_book, first)), Some(&(last_book, last))) =
                (hits.first(), hits.last())
            else {
                let unmatched = SentenceMatch {
                    section,
                    text,
                    heard: String::new(),
                    differences: Vec::new(),
                    confidence: 0.0,
                    edges_matched: false,
                    time: None,
                };
                return (unmatched, 0..0);
            };
            let heard_range = first..last + 1;
            let heard_words = heard_range.len();
            let confidence = hits.len() as f64 / tokens.len().max(heard_words) as f64;

            // Runs between consecutive matches that differ on either side.
            let mut differences = Vec::new();
            let mut previous = (tokens.start.wrapping_sub(1), first.wrapping_sub(1));
            let end = (tokens.end, last + 1);
            for &(b, s) in hits.iter().chain(std::iter::once(&end)) {
                let written_from = previous.0.wrapping_add(1);
                let heard_from = previous.1.wrapping_add(1);
                if b > written_from || s > heard_from {
                    let written = book[written_from..b]
                        .iter()
                        .map(|t| &sections[t.section as usize][t.span.clone()])
                        .collect::<Vec<_>>()
                        .join(" ");
                    differences.push(Difference {
                        written,
                        heard: join(heard_from..s),
                    });
                }
                previous = (b, s);
            }

            let start_word = &spoken[owner[first]];
            let end_word = &spoken[owner[last]];
            // A sentence split across files or audio chapters cannot be one clip.
            let same_place =
                start_word.file == end_word.file && start_word.chapter == end_word.chapter;
            let time = (same_place && confidence >= 0.5).then_some((
                start_word.file,
                start_word.chapter,
                start_word.start_secs,
                end_word.end_secs,
            ));
            let matched = SentenceMatch {
                section,
                text,
                heard: join(heard_range),
                differences,
                confidence,
                edges_matched: first_book == tokens.start && last_book + 1 == tokens.end,
                time,
            };
            (matched, owner[first]..owner[last] + 1)
        })
        .collect()
}

fn padded(spoken: &[SpokenWord], words: &Range<usize>, start: f64, end: f64) -> (f64, f64) {
    let here = &spoken[words.start];
    let neighbour = |index: Option<usize>| {
        index
            .and_then(|i| spoken.get(i))
            .filter(|w| w.file == here.file && w.chapter == here.chapter)
    };
    // Never take more than half of the silence to the neighbouring word.
    let before = neighbour(words.start.checked_sub(1)).map_or(0.0, |w| (w.end_secs + start) / 2.0);
    let after = neighbour(Some(words.end)).map_or(end + TAIL_SECS, |w| (w.start_secs + end) / 2.0);
    (
        (start - LEAD_SECS).max(before).min(start).max(0.0),
        (end + TAIL_SECS).min(after).max(end),
    )
}

/// Returns every sentence's match and the samples built from them. Rejected samples are
/// kept, with the reason, so that they can be reviewed.
pub fn segment(
    sections: &[String],
    spoken: &[SpokenWord],
    options: SegmentOptions,
) -> (Vec<SentenceMatch>, Vec<Sample>) {
    let matched = match_sentences(sections, spoken);
    let trusted = |m: &SentenceMatch| {
        m.time.is_some() && m.edges_matched && m.confidence >= options.min_confidence
    };

    let mut samples = Vec::new();
    let mut index = 0;
    while index < matched.len() {
        let (sentence, words) = &matched[index];
        let Some((file, chapter, start, mut end)) = sentence.time else {
            index += 1;
            continue;
        };
        let mut words = words.clone();
        let mut group = vec![sentence];
        let good = trusted(sentence);
        index += 1;
        // Short trusted sentences are joined until they are long enough.
        while good && end - start < options.min_secs {
            let Some((next, next_words)) = matched.get(index) else {
                break;
            };
            let joinable = trusted(next)
                && next.section == sentence.section
                && next.time.is_some_and(|(f, c, s, e)| {
                    f == file && c == chapter && s - end <= options.max_gap_secs && e - start <= options.max_secs
                })
                // Nothing unwritten may be spoken between them.
                && next_words.start <= words.end;
            if !joinable {
                break;
            }
            end = next.time.map_or(end, |t| t.3);
            words.end = next_words.end;
            group.push(next);
            index += 1;
        }

        let (start_secs, end_secs) = padded(spoken, &words, start, end);
        let length = end - start;
        let rejection = if sentence.confidence < options.min_confidence {
            Some(Rejection::LowConfidence)
        } else if !sentence.edges_matched {
            Some(Rejection::UncertainBoundary)
        } else if length > options.max_secs {
            Some(Rejection::TooLong)
        } else if length < options.min_secs {
            Some(Rejection::TooShort)
        } else {
            None
        };
        let join = |f: &dyn Fn(&SentenceMatch) -> &str| {
            group.iter().map(|m| f(m)).collect::<Vec<_>>().join(" ")
        };
        samples.push(Sample {
            section: sentence.section,
            file,
            chapter,
            start_secs,
            end_secs,
            text: join(&|m| &m.text),
            heard: join(&|m| &m.heard),
            differences: group.iter().flat_map(|m| m.differences.clone()).collect(),
            confidence: group.iter().map(|m| m.confidence).fold(1.0, f64::min),
            rejection,
        });
    }
    (matched.into_iter().map(|(m, _)| m).collect(), samples)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Words half a second long with a short gap; `|` adds a one second pause.
    fn narration(script: &str) -> Vec<SpokenWord> {
        let mut at = 0.0;
        script
            .split_whitespace()
            .filter_map(|word| {
                if word == "|" {
                    at += 1.0;
                    return None;
                }
                let start_secs = at;
                at += 0.6;
                Some(SpokenWord {
                    text: word.into(),
                    file: 0,
                    chapter: 0,
                    start_secs,
                    end_secs: start_secs + 0.5,
                    confidence: None,
                })
            })
            .collect()
    }

    fn sections(text: &[&str]) -> Vec<String> {
        text.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn skips_front_matter_and_credits_and_keeps_the_book_text_exactly() {
        let book = sections(&[
            "Copyright 2020 by A. Writer. All rights reserved.",
            "\u{201c}The lighthouse is dark,\u{201d} said Mara, quietly. Nobody on the quay answered her at all.",
        ]);
        let spoken = narration(
            "This is a recording. | the lighthouse is dark said Mara quietly. | Nobody on the quay answered her at all. | The end.",
        );
        let (sentences, samples) = segment(&book, &spoken, SegmentOptions::default());
        assert!(
            sentences[..2].iter().all(|s| s.time.is_none()),
            "unread front matter"
        );
        let included: Vec<_> = samples.iter().filter(|s| s.rejection.is_none()).collect();
        assert_eq!(included.len(), 2, "{samples:#?}");
        assert_eq!(
            included[0].text,
            "\u{201c}The lighthouse is dark,\u{201d} said Mara, quietly."
        );
        assert!(included[0].differences.is_empty());
        // Padding stays clear of the word before ("recording." ends at 2.3 s).
        assert!(included[0].start_secs > 2.3 && included[0].start_secs < spoken[4].start_secs);
        assert!(included[0].end_secs < included[1].start_secs + 1e-9);
    }

    #[test]
    fn differences_are_recorded_and_not_forced() {
        let book = sections(&["She walked slowly down to the old harbour wall at dusk."]);
        let spoken = narration("She walked down to the ancient harbour wall at dusk.");
        let (sentences, samples) = segment(&book, &spoken, SegmentOptions::default());
        assert_eq!(
            sentences[0].differences,
            [
                Difference {
                    written: "slowly".into(),
                    heard: String::new()
                },
                Difference {
                    written: "old".into(),
                    heard: "ancient".into()
                },
            ]
        );
        assert_eq!(sentences[0].text, book[0]);
        assert_eq!(samples[0].rejection, Some(Rejection::LowConfidence));
    }

    #[test]
    fn short_sentences_join_and_long_or_clipped_ones_are_held_back() {
        let book = sections(&["Yes. No. Perhaps. Come with me now.\n\nAnd then the tide came in."]);
        let spoken = narration("Yes. No. Perhaps. Come with me now. | And then the tide came in.");
        let (_, samples) = segment(&book, &spoken, SegmentOptions::default());
        assert_eq!(samples[0].text, "Yes. No. Perhaps. Come with me now.");
        assert!(samples[0].rejection.is_none());

        let tight = SegmentOptions {
            max_secs: 2.0,
            min_secs: 0.5,
            ..Default::default()
        };
        let (_, samples) = segment(&book, &spoken, tight);
        assert!(
            samples
                .iter()
                .any(|s| s.rejection == Some(Rejection::TooLong))
        );

        // The last word is missing from the audio, so the end time cannot be trusted.
        let clipped = narration("Yes. No. Perhaps. Come with me now. | And then the tide came");
        let (_, samples) = segment(&book, &clipped, SegmentOptions::default());
        let last = samples.last().unwrap();
        assert!(last.rejection.is_some(), "{last:?}");
    }

    #[test]
    fn a_sample_never_spans_two_audio_chapters() {
        let book = sections(&["It was late. The ferry had gone."]);
        let mut spoken = narration("It was late. The ferry had gone.");
        for word in &mut spoken[3..] {
            word.chapter = 1;
        }
        let (_, samples) = segment(&book, &spoken, SegmentOptions::default());
        assert_eq!(samples.len(), 2);
        assert_eq!((samples[0].chapter, samples[1].chapter), (0, 1));
    }
}
