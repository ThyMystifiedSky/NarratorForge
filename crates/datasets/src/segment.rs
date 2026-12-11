//! From aligned words to sentences with times and differences, and from those to samples
//! of a usable length.

use std::ops::Range;

use nf_core::{narration::stat_label, numbers::number_token_spans, verify::token_spans};
use serde::{Deserialize, Serialize};

use crate::echo::merge_echoes;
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
    /// UTF-8 byte range in the source section.
    pub ebook_span: Range<usize>,
    /// Exactly as written in the book.
    pub text: String,
    pub heard: String,
    pub differences: Vec<Difference>,
    /// Matched words over the longer of the written and spoken word counts.
    pub confidence: f64,
    /// The first and last words were found in the audio, matched or heard as something
    /// similar, so the times can be trusted.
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
    /// UTF-8 byte range in the source section when using an ebook.
    pub ebook_span: Option<Range<usize>>,
    pub file: u32,
    pub chapter: u32,
    /// Where to cut.
    pub start_secs: f64,
    pub end_secs: f64,
    /// The recognizer's estimate of where the words are; only approximate.
    pub speech_start_secs: f64,
    pub speech_end_secs: f64,
    /// A recognizer may stretch a word across the pause beside it, so the true onset can be
    /// as late as the first word's end, and the true end as early as the last word's start.
    pub first_word_end_secs: f64,
    pub last_word_start_secs: f64,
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

/// A misheard word further than this from the rest of its sentence is something else.
const EDGE_GAP_SECS: f64 = 2.0;
/// Largest share of letters that may differ for heard words to be taken as written ones.
/// Invented names are heard loosely: "Zeiffal" as "Zaefel" differs in four letters of seven.
const EDGE_DIFFERENCE: f64 = 0.6;

/// Letters to change, add or drop to turn one text into the other, over the longer length.
fn difference_share(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            let changed = diagonal + usize::from(x != y);
            row[j + 1] = changed.min(row[j] + 1).min(above + 1);
            diagonal = above;
        }
    }
    row[b.len()] as f64 / a.len().max(b.len()).max(1) as f64
}

/// A sentence's first or last words may have been heard as something else, so that none of
/// them matched. Returns how many heard tokens, taken outwards from the matched ones,
/// are those words: whole spoken words only, close in time and similar in letters.
fn edge_tokens(
    written: &str,
    written_words: usize,
    outwards: impl Iterator<Item = usize>,
    anchor: usize,
    tokens: &[String],
    owner: &[Range<usize>],
    spoken: &[SpokenWord],
) -> usize {
    let mut best: Option<(f64, usize)> = None;
    let mut taken: Vec<usize> = Vec::new();
    let mut nearer = &owner[anchor];
    let mut outwards = outwards.peekable();
    let mut words = 0;
    while let Some(index) = outwards.next() {
        let word = &owner[index];
        if word != nearer {
            let (left, right) = if word.start < nearer.start {
                (word, nearer)
            } else {
                (nearer, word)
            };
            let (a, b) = (&spoken[left.end - 1], &spoken[right.start]);
            if a.file != b.file
                || a.chapter != b.chapter
                || b.start_secs - a.end_secs > EDGE_GAP_SECS
            {
                break;
            }
        } else if word == &owner[anchor] {
            // Part of the matched word itself.
            break;
        }
        nearer = word;
        taken.push(index);
        // Only stop between spoken words.
        if outwards.peek().is_some_and(|&next| &owner[next] == word) {
            continue;
        }
        words += 1;
        let mut ordered = taken.clone();
        ordered.sort_unstable();
        let heard: String = ordered.iter().map(|&i| tokens[i].as_str()).collect();
        let share = difference_share(written, &heard);
        if share <= EDGE_DIFFERENCE && best.is_none_or(|(found, _)| share < found) {
            best = Some((share, taken.len()));
        }
        // A recognizer may divide a name into a few more words than were written.
        if words >= written_words + 2 {
            break;
        }
    }
    best.map_or(0, |(_, count)| count)
}

/// Aligns the whole book to the whole narration, then times each sentence.
fn match_sentences(
    sections: &[String],
    spoken: &[SpokenWord],
) -> Vec<(SentenceMatch, Range<usize>)> {
    // A number can span several words. Keep both ends so the audio covers the whole number.
    let mut spoken_tokens = Vec::new();
    let mut owner = Vec::new();
    let mut offset = 0;
    for group in spoken.chunk_by(|a, b| {
        a.file == b.file
            && a.chapter == b.chapter
            && b.start_secs - a.end_secs <= EDGE_GAP_SECS
            && !a
                .text
                .trim_end()
                .trim_end_matches(['"', '”', '’', ')', ']'])
                .ends_with(['.', '!', '?', '…', ',', ';', ':'])
    }) {
        let mut raw = Vec::new();
        let mut word_indices = Vec::new();
        for (index, word) in (offset..).zip(group) {
            for (token, _) in token_spans(&word.text) {
                raw.push(token);
                word_indices.push(index);
            }
        }
        for (token, span) in number_token_spans(&raw) {
            spoken_tokens.push(token);
            owner.push(word_indices[span.start]..word_indices[span.end - 1] + 1);
        }
        offset += group.len();
    }
    let mut book = Vec::new();
    let mut ranges = Vec::new();
    for (section, text) in (0_u32..).zip(sections) {
        for sentence in sentences(text) {
            let first = book.len();
            let written = &text[sentence.span.clone()];
            let mut tokens = token_spans(written);
            if let Some((_, expanded)) = stat_label(written)
                && let Some((label, _)) = tokens.first_mut()
            {
                *label = expanded.to_ascii_lowercase();
            }
            for group in tokens.chunk_by(|a, b| {
                written[a.1.end..b.1.start]
                    .chars()
                    .all(|c| c.is_whitespace() || c == '-')
            }) {
                let raw: Vec<_> = group.iter().map(|(token, _)| token.clone()).collect();
                for (token, span) in number_token_spans(&raw) {
                    book.push(Token {
                        text: token,
                        section,
                        span: sentence.span.start + group[span.start].1.start
                            ..sentence.span.start + group[span.end - 1].1.end,
                    });
                }
            }
            if book.len() > first {
                ranges.push((section, sentence.span, first..book.len()));
            }
        }
    }
    let words: Vec<String> = book.iter().map(|t| t.text.clone()).collect();
    let matches = align(&words, &spoken_tokens);

    let join = |range: Range<usize>| {
        let mut previous_end = 0;
        let mut out = Vec::new();
        for token in range {
            let words = &owner[token];
            let start = words.start.max(previous_end);
            out.extend(spoken[start..words.end].iter().map(|word| word.text.trim()));
            previous_end = words.end;
        }
        out.join(" ")
    };

    // Heard tokens before this belong to an earlier sentence.
    let mut claimed = 0;
    // Heard tokens matched to some written word, in order.
    let matched_heard: Vec<usize> = matches.iter().flatten().copied().collect();
    let squashed =
        |range: Range<usize>| -> String { book[range].iter().map(|t| t.text.as_str()).collect() };

    ranges
        .into_iter()
        .map(|(section, span, tokens)| {
            let hits: Vec<(usize, usize)> = tokens
                .clone()
                .filter_map(|i| matches[i].map(|m| (i, m)))
                .collect();
            let text = sections[section as usize][span.clone()].to_string();
            let (Some(&(first_book, first)), Some(&(last_book, last))) =
                (hits.first(), hits.last())
            else {
                let unmatched = SentenceMatch {
                    section,
                    ebook_span: span,
                    text,
                    heard: String::new(),
                    differences: Vec::new(),
                    confidence: 0.0,
                    edges_matched: false,
                    time: None,
                };
                return (unmatched, 0..0);
            };
            // Take in edge words that were heard as something else.
            let lead = if first_book > tokens.start {
                let earlier = matched_heard.partition_point(|&m| m < first);
                let floor = matched_heard[..earlier]
                    .last()
                    .map_or(0, |&m| m + 1)
                    .max(claimed);
                edge_tokens(
                    &squashed(tokens.start..first_book),
                    first_book - tokens.start,
                    (floor..first).rev(),
                    first,
                    &spoken_tokens,
                    &owner,
                    spoken,
                )
            } else {
                0
            };
            let tail = if last_book + 1 < tokens.end {
                let later = matched_heard.partition_point(|&m| m <= last);
                let ceiling = matched_heard
                    .get(later)
                    .copied()
                    .unwrap_or(spoken_tokens.len());
                edge_tokens(
                    &squashed(last_book + 1..tokens.end),
                    tokens.end - last_book - 1,
                    last + 1..ceiling,
                    last,
                    &spoken_tokens,
                    &owner,
                    spoken,
                )
            } else {
                0
            };
            let heard_range = first - lead..last + 1 + tail;
            claimed = heard_range.end;
            let edges_matched = (first_book == tokens.start || lead > 0)
                && (last_book + 1 == tokens.end || tail > 0);
            let heard_words = heard_range.len();
            // Written and heard words that a recognizer merely divided differently.
            let (mut regrouped_written, mut regrouped_heard) = (0, 0);

            // Runs between consecutive matches that differ on either side.
            let mut differences = Vec::new();
            let mut previous = (
                tokens.start.wrapping_sub(1),
                heard_range.start.wrapping_sub(1),
            );
            let end = (tokens.end, heard_range.end);
            for &(b, s) in hits.iter().chain(std::iter::once(&end)) {
                let written_from = previous.0.wrapping_add(1);
                let heard_from = previous.1.wrapping_add(1);
                let written = &book[written_from..b];
                let heard = &spoken_tokens[heard_from..s];
                let same_letters = b > written_from
                    && s > heard_from
                    && written
                        .iter()
                        .map(|t| t.text.as_str())
                        .chain(heard.iter().map(String::as_str))
                        .all(|word| !word.bytes().any(|c| c.is_ascii_digit()))
                    && written.iter().map(|t| t.text.as_str()).collect::<String>()
                        == heard.concat();
                if same_letters {
                    regrouped_written += b - written_from;
                    regrouped_heard += s - heard_from;
                } else if b > written_from || s > heard_from {
                    let written = written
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

            // "sandbar" heard as "sand bar" counts as the words that were written.
            let heard_as_written = heard_words - regrouped_heard + regrouped_written;
            let confidence =
                (hits.len() + regrouped_written) as f64 / tokens.len().max(heard_as_written) as f64;

            let words = owner[heard_range.start].start..owner[heard_range.end - 1].end;
            let start_word = &spoken[words.start];
            let end_word = &spoken[words.end - 1];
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
                ebook_span: span,
                text,
                heard: join(heard_range),
                differences,
                confidence,
                edges_matched,
                time,
            };
            (matched, words)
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

/// A stretch of silence measured in an audio file.
pub type Silence = (f64, f64);

/// Moves every cut into a measured silence, because recognizer timestamps can be off by a
/// few tenths of a second either way. `silences[file]` must be sorted. A sample with an edge
/// that has no silence near it is held back: it would be cut through speech.
pub fn snap_to_silence(samples: &mut [Sample], silences: &[Vec<Silence>]) {
    // Whisper's word times are only approximate: measured on this project's test audio they
    // run early by up to 0.6 s, and a word can swallow the whole pause beside it.
    const SLACK: f64 = 0.3;
    for sample in samples {
        let Some(here) = silences.get(sample.file as usize) else {
            continue;
        };
        // The longest pause that fits: sentence pauses outlast the gaps inside words.
        let pause = |fits: &dyn Fn(&Silence) -> bool| {
            here.iter()
                .filter(|s| fits(s))
                .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
        };
        let start = sample.speech_start_secs;
        let end = sample.speech_end_secs;
        // Speech begins where the pause before it ends, and ends where the next one begins.
        // A pause that began before the first word was said to end may outlast it further.
        let first_end = sample.first_word_end_secs;
        let before = pause(&|s: &Silence| {
            s.1 >= start - SLACK
                && (s.1 <= first_end + SLACK / 2.0 || (s.0 < first_end && s.1 <= first_end + SLACK))
        });
        let after = pause(&|s: &Silence| (sample.last_word_start_secs..=end + 0.8).contains(&s.0));

        // The very beginning of a file needs no silence before it.
        let file_start = start < LEAD_SECS;
        if let Some(&(from, to)) = before {
            sample.start_secs = (to - LEAD_SECS).max(from).max(0.0);
        }
        if let Some(&(from, to)) = after {
            sample.end_secs = (from + TAIL_SECS).min(to);
        }
        if (before.is_none() && !file_start) || after.is_none() {
            sample.rejection.get_or_insert(Rejection::UncertainBoundary);
        }
    }
}

/// Returns every sentence's match and the samples built from them. Rejected samples are
/// kept, with the reason, so that they can be reviewed.
pub fn segment(
    sections: &[String],
    spoken: &[SpokenWord],
    options: SegmentOptions,
) -> (Vec<SentenceMatch>, Vec<Sample>) {
    let spoken = &merge_echoes(spoken)[..];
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
            ebook_span: Some(
                sentence.ebook_span.start
                    ..group
                        .last()
                        .map_or(sentence.ebook_span.end, |m| m.ebook_span.end),
            ),
            file,
            chapter,
            start_secs,
            end_secs,
            speech_start_secs: start,
            speech_end_secs: end,
            first_word_end_secs: spoken[words.start].end_secs,
            last_word_start_secs: spoken[words.end - 1].start_secs,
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
    fn compound_words_split_by_the_recognizer_are_not_differences() {
        let book = sections(&["They rowed out to the sandbar today before anyone else."]);
        let spoken = narration("They rowed out to the sand -bar to day before anyone else.");
        let (sentences, samples) = segment(&book, &spoken, SegmentOptions::default());
        assert!(
            sentences[0].differences.is_empty(),
            "{:?}",
            sentences[0].differences
        );
        assert!(
            (sentences[0].confidence - 1.0).abs() < 1e-9,
            "{}",
            sentences[0].confidence
        );
        assert!(samples[0].rejection.is_none());
    }

    #[test]
    fn number_spellings_match_and_keep_the_complete_audio() {
        let book = sections(&["Chapter Two\n\nVitality: 47. Agility: 6."]);
        let spoken = narration("Chapter 2. | Vitality forty seven. Agility five.");
        let (sentences, samples) = segment(&book, &spoken, SegmentOptions::default());
        assert_eq!(sentences[0].heard, "Chapter 2.");
        assert_eq!(sentences[0].time.unwrap().3, spoken[1].end_secs);
        assert!(sentences[0].differences.is_empty());
        assert_eq!(samples[0].rejection, None);
        assert_eq!(samples[0].text, "Chapter Two Vitality: 47.");
        assert_eq!(sentences[1].heard, "Vitality forty seven.");
        assert_eq!(sentences[1].time.unwrap().3, spoken[4].end_secs);
        assert!(sentences[1].differences.is_empty());
        assert_eq!(sentences[2].differences[0].written, "6");
    }

    #[test]
    fn number_matching_keeps_adjacent_stat_values_separate() {
        let book = sections(&["The gauges showed twenty, one, and three."]);
        let spoken = narration("The gauges showed 20, 1, and 3.");
        let (sentences, _) = segment(&book, &spoken, SegmentOptions::default());
        assert!(sentences[0].differences.is_empty());

        let spoken = narration("The gauges showed twelve, and three.");
        let book = sections(&["The gauges showed 1, 2, and 3."]);
        let (sentences, _) = segment(&book, &spoken, SegmentOptions::default());
        assert!(!sentences[0].differences.is_empty());
    }

    #[test]
    fn stat_labels_match_their_spoken_names_without_hiding_a_wrong_value() {
        let book = sections(&["Vit: 6\n\nEnd: 5\n\nStr: 3\n\nAgi: 8"]);
        let spoken = narration("Vitality, six. Endurance, five. Strength, three. Agility, nine.");
        let (sentences, samples) = segment(&book, &spoken, SegmentOptions::default());
        assert!(
            sentences[..3]
                .iter()
                .all(|line| line.differences.is_empty())
        );
        assert_eq!(samples[0].text, "Vit: 6 End: 5 Str: 3");
        assert_eq!(samples[0].rejection, None);
        assert_eq!(sentences[3].differences[0].written, "8");
    }

    // As seen on a real narration: the recognizer misspells an invented name that starts or
    // ends a sentence. The word was said, so it belongs to the sentence and to its clip.
    #[test]
    fn a_misheard_first_word_stays_in_its_sentence() {
        let book = sections(&["The gate stood open. Randiply turned around."]);
        let spoken = narration("The gate stood open. | randomly turned around.");
        let (sentences, samples) = segment(&book, &spoken, SegmentOptions::default());
        assert_eq!(sentences[1].heard, "randomly turned around.");
        assert_eq!(
            sentences[1].differences,
            [Difference {
                written: "Randiply".into(),
                heard: "randomly".into()
            }]
        );
        assert_eq!(sentences[1].time.unwrap().2, spoken[4].start_secs);
        assert!(sentences[0].differences.is_empty());
        // Still too little of it matched to be used without review.
        assert_eq!(
            samples.last().unwrap().rejection,
            Some(Rejection::LowConfidence)
        );
    }

    #[test]
    fn a_long_sentence_with_misheard_edge_words_is_used_whole() {
        let text = "Peldoon could only rub both of his aching temples and quietly attempt to buy \
                    a little more time from the stern council of Zeiffal.";
        let heard = "Puldoon could only rub both of his aching temples and quietly attempt to \
                     buy a little more time from the stern council of Zaefel.";
        let mut spoken = narration(heard);
        for word in &mut spoken {
            word.start_secs += 10.0;
            word.end_secs += 10.0;
        }
        let options = SegmentOptions {
            max_secs: 30.0,
            min_confidence: 0.9,
            ..Default::default()
        };
        let (sentences, samples) = segment(&sections(&[text]), &spoken, options);
        assert!(sentences[0].edges_matched);
        assert_eq!(samples[0].rejection, None, "{samples:#?}");
        assert_eq!(samples[0].text, text);
        assert_eq!(samples[0].heard, heard);
        assert_eq!(samples[0].speech_start_secs, spoken[0].start_secs);
        assert_eq!(samples[0].speech_end_secs, spoken.last().unwrap().end_secs);
        assert_eq!(samples[0].differences.len(), 2);
    }

    #[test]
    fn a_name_heard_as_several_words_is_claimed_whole() {
        let book = sections(&["Netherbrawn surged through him again and again."]);
        let spoken = narration("Never brown surged through him again and again.");
        let (sentences, _) = segment(&book, &spoken, SegmentOptions::default());
        assert_eq!(sentences[0].heard, spoken_text(&spoken));
        assert_eq!(sentences[0].time.unwrap().2, 0.0);
    }

    #[test]
    fn unrelated_words_beside_a_sentence_are_not_taken_into_it() {
        // "Slowly" and "dusk" were never said; the credits and "goodbye" are something else.
        let book = sections(&["Slowly she walked down to the old harbour wall at dusk."]);
        let spoken =
            narration("Audible presents she walked down to the old harbour wall at goodbye");
        let (sentences, _) = segment(&book, &spoken, SegmentOptions::default());
        assert!(!sentences[0].edges_matched);
        assert_eq!(
            sentences[0].heard,
            "she walked down to the old harbour wall at"
        );

        // A similar word after a long pause belongs to something else.
        let book = sections(&["Torvalen turned around."]);
        let spoken = narration("randomly | | | turned around.");
        let (sentences, _) = segment(&book, &spoken, SegmentOptions::default());
        assert_eq!(sentences[0].heard, "turned around.");
        assert!(!sentences[0].edges_matched);
    }

    fn spoken_text(spoken: &[SpokenWord]) -> String {
        spoken
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn cuts_move_into_measured_silence() {
        let book = sections(&["Nobody on the quay answered her at all."]);
        // Estimated speech runs from 0.0 to 4.7; shift it so there is room on both sides.
        let mut spoken = narration("Nobody on the quay answered her at all.");
        for word in &mut spoken {
            word.start_secs += 10.0;
            word.end_secs += 10.0;
        }
        let (_, samples) = segment(&book, &spoken, SegmentOptions::default());
        let (start, end) = (samples[0].speech_start_secs, samples[0].speech_end_secs);

        // The real speech starts 0.55 s later and ends 0.4 s later than estimated, and a short
        // gap inside a word must not be preferred over the sentence pause.
        let mut fixed = samples.clone();
        // The first word (0.5 s long) is taken to have swallowed most of the pause before it.
        let pauses = vec![
            (start - 0.5, start + 0.55),
            (start + 0.6, start + 0.62),
            (end - 0.2, end - 0.12),
            (end + 0.4, end + 2.0),
        ];
        snap_to_silence(&mut fixed, &[pauses]);
        assert!(
            (fixed[0].start_secs - (start + 0.45)).abs() < 1e-9,
            "{}",
            fixed[0].start_secs
        );
        assert!(
            (fixed[0].end_secs - (end + 0.6)).abs() < 1e-9,
            "{}",
            fixed[0].end_secs
        );
        assert!(fixed[0].rejection.is_none());

        let mut unbroken = samples.clone();
        snap_to_silence(&mut unbroken, &[vec![(start - 1.0, start)]]);
        assert_eq!(unbroken[0].rejection, Some(Rejection::UncertainBoundary));
    }

    // As measured on a real narration: the recognizer stretches a sentence's first word back
    // over the pause before it, so the pause ends after the word is said to have ended.
    #[test]
    fn a_pause_swallowed_by_the_first_word_is_still_found() {
        let book = sections(&["There is nothing to be done said the woman."]);
        let mut spoken = narration("There is nothing to be done said the woman.");
        for word in &mut spoken {
            word.start_secs += 10.0;
            word.end_secs += 10.0;
        }
        let (_, samples) = segment(&book, &spoken, SegmentOptions::default());
        let (first_end, end) = (samples[0].first_word_end_secs, samples[0].speech_end_secs);
        let after = (end + 0.1, end + 1.0);

        // Begins inside the first word's span and ends 0.22 s after it.
        let mut found = samples.clone();
        snap_to_silence(
            &mut found,
            &[vec![(first_end - 0.5, first_end + 0.22), after]],
        );
        assert_eq!(found[0].rejection, None);
        assert!((found[0].start_secs - (first_end + 0.12)).abs() < 1e-9);

        // A pause that only begins after the first word is a gap within the sentence.
        let mut inside = samples.clone();
        snap_to_silence(
            &mut inside,
            &[vec![(first_end + 0.05, first_end + 0.3), after]],
        );
        assert_eq!(inside[0].rejection, Some(Rejection::UncertainBoundary));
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
