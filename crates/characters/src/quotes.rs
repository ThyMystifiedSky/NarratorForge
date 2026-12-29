use std::ops::Range;

/// One stretch of quoted text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    pub paragraph: usize,
    /// Byte range in the chapter text, including the quotation marks.
    pub span: Range<usize>,
}

/// Byte ranges of paragraphs; blank lines separate them.
pub(crate) fn paragraphs(text: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut open: Option<Range<usize>> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let end = at + line.trim_end().len();
        if line.trim().is_empty() {
            out.extend(open.take());
        } else {
            open.get_or_insert(at..end).end = end;
        }
        at += line.len();
    }
    out.extend(open);
    out
}

/// Whether a `\u{2019}` after `previous` closes speech rather than being an apostrophe.
fn closes_single(previous: Option<char>, next: Option<char>) -> bool {
    previous.is_some_and(|c| ",.!?;:-\u{2014}\u{2026}".contains(c))
        && !next.is_some_and(char::is_alphanumeric)
}

/// Quoted passages in reading order. A speech running over several paragraphs gives one quote
/// per paragraph.
pub fn find_quotes(text: &str) -> Vec<Quote> {
    let count = |wanted: &[char]| text.chars().filter(|c| wanted.contains(c)).count();
    // British typesetting marks speech with single quotes and nests double ones.
    let single = count(&['\u{2018}']) > count(&['\u{201c}', '"']);
    let mut out = Vec::new();
    for (index, paragraph) in paragraphs(text).into_iter().enumerate() {
        let body = &text[paragraph.clone()];
        let mut push = |from: usize, to: usize| {
            if body[from..to].chars().any(char::is_alphanumeric) {
                out.push(Quote {
                    paragraph: index,
                    span: paragraph.start + from..paragraph.start + to,
                });
            }
        };
        let mut open: Option<usize> = None;
        let mut previous = None;
        let mut chars = body.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            let closes = match (single, c) {
                (false, '\u{201d}') => true,
                (false, '"') => open.is_some(),
                (true, '\u{2019}') => closes_single(previous, chars.peek().map(|&(_, n)| n)),
                _ => false,
            };
            if closes {
                if let Some(from) = open.take() {
                    push(from, at + c.len_utf8());
                }
            } else if open.is_none()
                && matches!((single, c), (false, '\u{201c}' | '"') | (true, '\u{2018}'))
            {
                open = Some(at);
            }
            previous = Some(c);
        }
        if let Some(from) = open {
            push(from, body.len());
        }
    }
    out
}

fn named_tag(clause: &str) -> Option<&str> {
    const VERBS: &[&str] = &[
        "said",
        "asked",
        "answered",
        "replied",
        "whispered",
        "muttered",
        "shouted",
        "added",
        "continued",
        "murmured",
        "growled",
        "called",
        "snapped",
        "hissed",
        "exclaimed",
        "sighed",
        "roared",
        "demanded",
        "yelled",
        "responded",
    ];
    let words: Vec<_> = clause.split_whitespace().collect();
    let verb = words.iter().position(|word| VERBS.contains(word))?;
    let is_name = |word: &str| {
        word.starts_with(char::is_uppercase)
            && word
                .chars()
                .all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '’'))
    };
    let (parts, remaining) = if verb == 0 {
        let count = words[1..].iter().take_while(|word| is_name(word)).count();
        (&words[1..1 + count], &words[1 + count..])
    } else {
        (&words[..verb], &words[verb + 1..])
    };
    if !(1..=3).contains(&parts.len()) || !parts.iter().all(|word| is_name(word)) {
        return None;
    }
    if let Some(word) = remaining.first()
        && !(word.ends_with("ly")
            || ["to", "with", "as", "at", "through", "in", "after", "from"].contains(word))
    {
        return None;
    }
    let name = clause.get(clause.find(parts[0])?..)?;
    let mut end = 0;
    for word in parts {
        end += name[end..].find(word)? + word.len();
    }
    let name = &name[..end];
    const NON_NAMES: &[&str] = &[
        "he",
        "she",
        "it",
        "they",
        "i",
        "we",
        "you",
        "the man",
        "the woman",
        "someone",
        "nobody",
        "everyone",
        "somebody",
        "anyone",
        "everybody",
        "voice",
        "a voice",
    ];
    (!NON_NAMES
        .iter()
        .any(|pronoun| name.eq_ignore_ascii_case(pronoun)))
    .then_some(name)
}

/// A directly named speaker in a dialogue tag beside a closed quote. A conflicting tag
/// or a tag crossing a paragraph boundary leaves the speaker unknown.
pub fn tagged_speaker<'a>(text: &'a str, quote: &Quote) -> Option<&'a str> {
    let quoted = text.get(quote.span.clone())?;
    if !quoted.ends_with(['"', '\u{201d}', '\u{2019}']) {
        return None;
    }
    let tail = text.get(quote.span.end..)?.trim_start_matches([' ', '\t']);
    let after = tail
        .split(['.', ',', ';', ':', '!', '?', '\n'])
        .next()
        .and_then(named_tag);
    let head = text.get(..quote.span.start)?.trim_end_matches([' ', '\t']);
    let before = head
        .strip_suffix([',', ':'])
        .and_then(|text| text.rsplit(['.', '!', '?', '\n', '“', '”', '"']).next())
        .and_then(named_tag);
    match (before, after) {
        (Some(a), Some(b)) if !a.eq_ignore_ascii_case(b) => None,
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        find_quotes(text)
            .iter()
            .map(|q| &text[q.span.clone()])
            .collect()
    }

    #[test]
    fn curly_and_straight_quotes_are_found_exactly() {
        let text = "\u{201c}Who are you?\u{201d} asked Mara.\n\n\"Nobody,\" he said, \"yet.\"";
        assert_eq!(
            found(text),
            ["\u{201c}Who are you?\u{201d}", "\"Nobody,\"", "\"yet.\""]
        );
        assert_eq!(find_quotes(text)[0].paragraph, 0);
        assert_eq!(find_quotes(text)[2].paragraph, 1);
    }

    #[test]
    fn nested_quotes_stay_inside_and_a_long_speech_continues_by_paragraph() {
        let text = "\u{201c}He said \u{2018}go\u{2019} to me.\n\n\u{201c}So I went.\u{201d}\n\nNo talk here.";
        assert_eq!(
            found(text),
            [
                "\u{201c}He said \u{2018}go\u{2019} to me.",
                "\u{201c}So I went.\u{201d}"
            ]
        );
    }

    #[test]
    fn single_quoted_books_do_not_end_speech_at_an_apostrophe() {
        let text = "\u{2018}That\u{2019}s the boys\u{2019} room,\u{2019} said Tom. \u{2018}Don\u{2019}t.\u{2019}";
        assert_eq!(
            found(text),
            [
                "\u{2018}That\u{2019}s the boys\u{2019} room,\u{2019}",
                "\u{2018}Don\u{2019}t.\u{2019}"
            ]
        );
    }

    #[test]
    fn text_without_speech_or_with_empty_marks_has_no_quotes() {
        assert!(found("It rained. The boys\u{2019} boots were wet.").is_empty());
        assert!(found("A mark \"\" alone.").is_empty());
    }

    #[test]
    fn explicit_tags_keep_attribution_in_its_paragraph() {
        let text = "“One,” Mara said. “Two?” asked Tom. “Three.”\n\nMara said, “Four.”";
        let tagged: Vec<_> = find_quotes(text)
            .iter()
            .map(|q| tagged_speaker(text, q))
            .collect();
        assert_eq!(tagged, [Some("Mara"), Some("Tom"), None, Some("Mara")]);
        let text = "“Wait,” Captain Reed whispered quietly. Mara said, “Go,” said Tom.";
        let tagged: Vec<_> = find_quotes(text)
            .iter()
            .map(|q| tagged_speaker(text, q))
            .collect();
        assert_eq!(tagged, [Some("Captain Reed"), None]);
    }
}
