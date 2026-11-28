//! Dividing a chapter among voices: each voiced character's quotes, and the narration between.

use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece<T> {
    /// Byte range in the chapter text.
    pub span: Range<usize>,
    /// `None` is the narrator.
    pub speaker: Option<T>,
    /// A paragraph break follows.
    pub ends_paragraph: bool,
}

/// Cuts `text` around the voiced quotes, which must be in order and not overlap; any that are
/// out of range or off a character boundary are read by the narrator. Stretches holding no
/// letters or digits have nothing to say and are left out; every word is in exactly one piece.
pub fn voiced_pieces<T: Clone>(text: &str, voiced: &[(Range<usize>, T)]) -> Vec<Piece<T>> {
    let mut cuts: Vec<(Range<usize>, Option<T>)> = Vec::new();
    let mut at = 0;
    for (span, speaker) in voiced {
        if span.start < at || text.get(span.clone()).is_none() {
            continue;
        }
        cuts.push((at..span.start, None));
        cuts.push((span.clone(), Some(speaker.clone())));
        at = span.end;
    }
    cuts.push((at..text.len(), None));
    cuts.retain(|(span, _)| text[span.clone()].chars().any(char::is_alphanumeric));

    let starts: Vec<usize> = cuts.iter().map(|(span, _)| span.start).collect();
    cuts.into_iter()
        .enumerate()
        .map(|(index, (span, speaker))| {
            // The break may lie inside this stretch's trailing space or in what was left out.
            let spoken_end = span.start + text[span.clone()].trim_end().len();
            let next = starts.get(index + 1).map_or(text.len(), |&n| {
                n + (text[n..].len() - text[n..].trim_start().len())
            });
            let gap = &text[spoken_end..next.max(spoken_end)];
            Piece {
                ends_paragraph: index + 1 == starts.len() || gap.contains("\n\n"),
                span,
                speaker,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::find_quotes;

    const TEXT: &str = "\u{201c}Who goes?\u{201d} said Mara.\n\n\
\u{201c}Me.\u{201d}\n\n\u{201c}Come in,\u{201d} she said, \u{201c}quickly.\u{201d}";

    fn read(pieces: &[Piece<&'static str>]) -> Vec<(&'static str, Option<&'static str>, bool)> {
        pieces
            .iter()
            .map(|p| (TEXT[p.span.clone()].trim(), p.speaker, p.ends_paragraph))
            .collect()
    }

    #[test]
    fn quotes_and_narration_alternate_without_losing_a_word() {
        let quotes = find_quotes(TEXT);
        // The second and third quotes have no voice of their own except the third.
        let voiced = [
            (quotes[0].span.clone(), "Mara"),
            (quotes[2].span.clone(), "Mara"),
        ];
        assert_eq!(
            read(&voiced_pieces(TEXT, &voiced)),
            [
                ("\u{201c}Who goes?\u{201d}", Some("Mara"), false),
                ("said Mara.\n\n\u{201c}Me.\u{201d}", None, true),
                ("\u{201c}Come in,\u{201d}", Some("Mara"), false),
                ("she said, \u{201c}quickly.\u{201d}", None, true),
            ]
        );
    }

    #[test]
    fn breaks_between_adjacent_voices_are_kept_and_bad_ranges_ignored() {
        let quotes = find_quotes(TEXT);
        let voiced = [
            (quotes[1].span.clone(), "Tom"),
            (quotes[2].span.clone(), "Mara"),
            (0..1, "overlapping"),
            (quotes[3].span.start + 1..TEXT.len(), "not on a boundary"),
        ];
        let pieces = voiced_pieces(TEXT, &voiced);
        assert_eq!(read(&pieces)[1], ("\u{201c}Me.\u{201d}", Some("Tom"), true));
        assert!(pieces.iter().all(|p| p.speaker != Some("overlapping")));
        let words = |text: &str| {
            text.split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>()
        };
        let spoken: Vec<String> = pieces
            .iter()
            .flat_map(|p| words(&TEXT[p.span.clone()]))
            .collect();
        assert_eq!(spoken.join(""), words(TEXT).join(""));
    }

    #[test]
    fn plain_text_is_one_narrated_piece() {
        let pieces = voiced_pieces::<&str>("Rain fell.", &[]);
        assert_eq!(pieces.len(), 1);
        assert_eq!((pieces[0].speaker, pieces[0].ends_paragraph), (None, true));
    }
}
