//! Splitting book text into sentences without changing a character of it.

use std::ops::Range;

#[derive(Debug, Clone, PartialEq)]
pub struct Sentence {
    /// Byte range in the section text.
    pub span: Range<usize>,
    /// First sentence of its paragraph.
    pub starts_paragraph: bool,
}

const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "st", "sr", "jr", "capt", "col", "gen", "lt", "sgt", "rev",
    "hon", "mt", "ft", "vs", "etc", "no",
];

fn is_closer(c: char) -> bool {
    matches!(
        c,
        '"' | '\'' | ')' | ']' | '\u{201d}' | '\u{2019}' | '\u{00bb}'
    )
}

/// Whether the sentence ends at `mark`, the byte offset of a `.`, `!`, `?` or ellipsis.
/// Returns the end of the sentence including closing quotes.
fn boundary(text: &str, mark: usize, mark_char: char) -> Option<usize> {
    let mut end = mark + mark_char.len_utf8();
    let mut rest = text[end..].chars().peekable();
    while let Some(&c) = rest.peek() {
        if matches!(c, '.' | '!' | '?' | '\u{2026}') || is_closer(c) {
            end += c.len_utf8();
            rest.next();
        } else {
            break;
        }
    }
    let after = &text[end..];
    if after.trim().is_empty() {
        return Some(end);
    }
    if !after.starts_with(char::is_whitespace) {
        return None;
    }
    // "he said." followed by a lower-case word is not the end: "Why?" she asked.
    let next = after.trim_start().chars().find(|c| c.is_alphanumeric())?;
    if next.is_lowercase() {
        return None;
    }
    if mark_char == '.' {
        let word: String = text[..mark]
            .chars()
            .rev()
            .take_while(|c| c.is_alphabetic())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let initial =
            word.chars().count() == 1 && word.chars().all(char::is_uppercase) && word != "I";
        if initial || ABBREVIATIONS.contains(&word.to_lowercase().as_str()) {
            return None;
        }
    }
    Some(end)
}

/// Paragraphs are separated by blank lines and always end a sentence.
pub fn sentences(text: &str) -> Vec<Sentence> {
    let mut out = Vec::new();
    let mut offset = 0;
    for paragraph in text.split("\n\n") {
        let mut start = 0;
        let mut first = true;
        let mut push = |from: usize, to: usize, first: &mut bool| {
            let piece = &paragraph[from..to];
            let trimmed = piece.trim();
            if trimmed.chars().any(char::is_alphanumeric) {
                let begin = offset + from + (piece.len() - piece.trim_start().len());
                out.push(Sentence {
                    span: begin..begin + trimmed.len(),
                    starts_paragraph: std::mem::replace(first, false),
                });
            }
        };
        for (at, c) in paragraph.char_indices() {
            if at >= start
                && matches!(c, '.' | '!' | '?' | '\u{2026}')
                && let Some(end) = boundary(paragraph, at, c)
            {
                push(start, end, &mut first);
                start = end;
            }
        }
        push(start, paragraph.len(), &mut first);
        offset += paragraph.len() + 2;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str) -> Vec<&str> {
        sentences(text).into_iter().map(|s| &text[s.span]).collect()
    }

    #[test]
    fn splits_on_sentence_ends_and_paragraphs() {
        assert_eq!(
            split("The tide turned. Nobody spoke!  Why?\n\nA new paragraph"),
            [
                "The tide turned.",
                "Nobody spoke!",
                "Why?",
                "A new paragraph"
            ]
        );
        let found = sentences("One. Two.\n\nThree.");
        let paragraph_starts: Vec<_> = found.iter().map(|s| s.starts_paragraph).collect();
        assert_eq!(paragraph_starts, [true, false, true]);
    }

    #[test]
    fn keeps_dialogue_tags_abbreviations_and_initials_together() {
        assert_eq!(
            split("\u{201c}Why?\u{201d} she asked. \u{201c}Because.\u{201d} He left."),
            [
                "\u{201c}Why?\u{201d} she asked.",
                "\u{201c}Because.\u{201d}",
                "He left."
            ]
        );
        assert_eq!(
            split("Mr. Ward met Dr. J. Hale at St. Anne's. It was 3.5 miles... Far."),
            [
                "Mr. Ward met Dr. J. Hale at St. Anne's.",
                "It was 3.5 miles...",
                "Far."
            ]
        );
    }

    #[test]
    fn ignores_pieces_without_words() {
        assert_eq!(split("* * *\n\n...\n\nReal text."), ["Real text."]);
        assert!(sentences("").is_empty());
    }
}
