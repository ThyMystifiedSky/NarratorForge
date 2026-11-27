//! Dividing a chapter into passages short enough to generate one at a time.

use crate::sentences;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub text: String,
    /// A longer pause belongs after this one.
    pub ends_paragraph: bool,
}

/// Cuts one over-long sentence, preferably after punctuation, otherwise between words.
fn split_long(sentence: &str, max_chars: usize) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut current = String::new();
    let mut after_break = 0;
    for word in sentence.split_whitespace() {
        let needed = current.chars().count() + word.chars().count() + 1;
        if !current.is_empty() && needed > max_chars {
            // Back up to the last punctuation if that keeps a reasonable piece.
            if after_break > current.len() / 2 {
                let rest = current.split_off(after_break);
                pieces.push(current.trim().to_string());
                current = rest.trim_start().to_string();
            } else {
                pieces.push(std::mem::take(&mut current));
            }
            after_break = 0;
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
        if word.ends_with([',', ';', ':', '\u{2014}']) {
            after_break = current.len();
        }
    }
    if !current.is_empty() {
        pieces.push(current);
    }
    pieces
}

/// Whole sentences joined up to `max_chars`, never across a paragraph. The words are kept
/// exactly; only runs of whitespace become single spaces.
pub fn chunks(chapter: &str, max_chars: usize) -> Vec<Chunk> {
    let mut out: Vec<Chunk> = Vec::new();
    let mut current = String::new();
    for sentence in sentences(chapter) {
        let text = chapter[sentence.span]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if sentence.starts_paragraph {
            if !current.is_empty() {
                out.push(Chunk {
                    text: std::mem::take(&mut current),
                    ends_paragraph: true,
                });
            } else if let Some(last) = out.last_mut() {
                last.ends_paragraph = true;
            }
        }
        let joined = current.chars().count() + 1 + text.chars().count();
        if !current.is_empty() && joined > max_chars {
            out.push(Chunk {
                text: std::mem::take(&mut current),
                ends_paragraph: false,
            });
        }
        if text.chars().count() > max_chars {
            let mut pieces = split_long(&text, max_chars);
            current = pieces.pop().unwrap_or_default();
            out.extend(pieces.into_iter().map(|text| Chunk {
                text,
                ends_paragraph: false,
            }));
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(&text);
        }
    }
    if !current.is_empty() {
        out.push(Chunk {
            text: current,
            ends_paragraph: true,
        });
    } else if let Some(last) = out.last_mut() {
        last.ends_paragraph = true;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(chunks: &[Chunk]) -> Vec<(&str, bool)> {
        chunks
            .iter()
            .map(|c| (c.text.as_str(), c.ends_paragraph))
            .collect()
    }

    #[test]
    fn joins_sentences_within_a_paragraph_up_to_the_limit() {
        let chapter = "One came. Two came.  Three came.\n\nFour left. Five left.";
        assert_eq!(
            texts(&chunks(chapter, 20)),
            [
                ("One came. Two came.", false),
                ("Three came.", true),
                ("Four left.", false),
                ("Five left.", true),
            ]
        );
        assert_eq!(chunks(chapter, 200).len(), 2);
    }

    #[test]
    fn over_long_sentences_break_at_punctuation_then_words_without_losing_any() {
        let chapter = "The ferry left the quay at dawn, and nobody on board had slept at all \
                       because the storm had not let them. Done.";
        let found = chunks(chapter, 40);
        assert!(
            found.iter().all(|c| c.text.chars().count() <= 40),
            "{found:#?}"
        );
        assert_eq!(found[0].text, "The ferry left the quay at dawn,");
        let rejoined: Vec<_> = found.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(
            rejoined.join(" "),
            chapter.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        assert!(found.last().is_some_and(|c| c.ends_paragraph));
    }

    #[test]
    fn scene_breaks_and_empty_text_make_no_passages() {
        assert!(chunks("***\n\n* * *", 100).is_empty());
        assert!(chunks("", 100).is_empty());
    }
}
