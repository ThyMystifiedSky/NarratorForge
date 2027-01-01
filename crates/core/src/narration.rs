//! Text as a voice should read it, and the names a book uses.
//!
//! A book is written for the eye. Stretched sound effects ("WHOOOOOSH"), table symbols and
//! abbreviations make the speech model stumble or invent words, and invented names are read
//! however the model guesses. The passage text stays as the book has it; what is sent to the
//! model is [`speakable`].

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

/// Say `written` as `spoken` wherever it appears as a whole word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pronunciation {
    pub written: String,
    pub spoken: String,
}

/// Longest respelling or name accepted, in characters.
pub const MAX_WORD_CHARS: usize = 60;

impl Pronunciation {
    /// Trimmed, or `None` if either side is empty, too long or they are the same.
    pub fn cleaned(&self) -> Option<Self> {
        let written = self
            .written
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let spoken = self.spoken.split_whitespace().collect::<Vec<_>>().join(" ");
        let fits = |s: &str| !s.is_empty() && s.chars().count() <= MAX_WORD_CHARS;
        (fits(&written) && fits(&spoken) && written != spoken).then_some(Self { written, spoken })
    }
}

/// Apostrophes compare equal however they are typed.
fn fold(c: char) -> char {
    match c {
        '\u{2019}' | '\u{2018}' | '`' => '\'',
        other => other.to_lowercase().next().unwrap_or(other),
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

/// Positions in `text` where `word` starts as a whole word, ignoring case.
fn whole_word_matches(text: &[char], word: &[char]) -> Vec<usize> {
    let mut found = Vec::new();
    if word.is_empty() || word.len() > text.len() {
        return found;
    }
    let mut at = 0;
    while at + word.len() <= text.len() {
        let bounded_before = at == 0 || !is_word_char(text[at - 1]);
        let end = at + word.len();
        let bounded_after = end == text.len() || !is_word_char(text[end]);
        if bounded_before
            && bounded_after
            && text[at..end]
                .iter()
                .zip(word)
                .all(|(a, b)| fold(*a) == fold(*b))
        {
            found.push(at);
            at = end;
        } else {
            at += 1;
        }
    }
    found
}

/// Replaces every whole-word occurrence of each `written` form with its `spoken` form.
pub fn respell(text: &str, pronunciations: &[Pronunciation]) -> String {
    // Match the original text only. A spoken expansion may contain another
    // acronym, or even the same one, and must never be expanded again.
    let chars: Vec<char> = text.chars().collect();
    let mut replacements = Vec::new();
    for entry in pronunciations {
        // This series marker is handled after numeric counters in speakable.
        if entry.written == "???" {
            continue;
        }
        let written: Vec<char> = entry.written.chars().collect();
        for at in whole_word_matches(&chars, &written) {
            replacements.push((at, at + written.len(), &entry.spoken));
        }
    }
    replacements.sort_by_key(|item| item.0);
    let mut out = String::new();
    let mut cursor = 0;
    for (start, end, spoken) in replacements {
        if start >= cursor {
            out.extend(&chars[cursor..start]);
            out.push_str(spoken);
            cursor = end;
        }
    }
    out.extend(&chars[cursor..]);
    out
}

/// Whether `text` contains `written` as a whole word.
pub fn mentions(text: &str, written: &str) -> bool {
    let text: Vec<char> = text.chars().collect();
    let word: Vec<char> = written.chars().collect();
    !whole_word_matches(&text, &word).is_empty()
}

/// Shortens letters held for effect: "WHOOOOOSH" becomes "Whoosh", "Ruuuummmble" "Rumble".
fn unstretch_word(word: &str) -> String {
    // Repeated I's are significant in ranks such as III and VIII.
    if word.ends_with("III") && word.chars().all(|c| "IVXLCDM".contains(c)) {
        return word.to_owned();
    }
    let chars: Vec<char> = word.chars().collect();
    let mut out = String::with_capacity(word.len());
    let mut stretched = false;
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let mut run = 1;
        while at + run < chars.len() && fold(chars[at + run]) == fold(c) {
            run += 1;
        }
        if run >= 3 && c.is_alphabetic() {
            stretched = true;
            let at_end = at + run == chars.len();
            // "oo" and "ee" are common doubles ("whoosh", "screech"); other letters rarely are.
            let keep = if matches!(fold(c), 'o' | 'e') && !at_end {
                2
            } else {
                1
            };
            out.extend(std::iter::repeat_n(c, keep));
        } else {
            out.extend(&chars[at..at + run]);
        }
        at += run;
    }
    // A stretched effect can also have doubled consonants ("RUMMBLLLEEEE").
    // Match only known sounds so real doubles in ordinary words survive.
    if stretched {
        let mut shape: Vec<_> = out.chars().map(fold).collect();
        shape.dedup();
        let sound = match shape.iter().collect::<String>().as_str() {
            "rumble" => Some("rumble"),
            "whosh" => Some("whoosh"),
            "howl" => Some("howl"),
            "bom" => Some("boom"),
            "buz" => Some("buzz"),
            "clang" => Some("clang"),
            "ting" => Some("ting"),
            "hum" => Some("hum"),
            "hm" => Some("hmm"),
            "skre" => Some("skree"),
            "sh" => Some("shh"),
            _ => None,
        };
        if let Some(sound) = sound {
            let mut spoken = sound.to_owned();
            if word.starts_with(char::is_uppercase) {
                spoken[..1].make_ascii_uppercase();
            }
            return spoken;
        }
    }
    // A shouted sound effect would otherwise be spelled out letter by letter.
    if stretched
        && out
            .chars()
            .filter(|c| c.is_alphabetic())
            .all(char::is_uppercase)
    {
        let mut letters = out.chars();
        if let Some(first) = letters.next() {
            return first
                .to_uppercase()
                .chain(letters.flat_map(char::to_lowercase))
                .collect();
        }
    }
    out
}

/// Drops short tags in brackets, such as the rarity marks "(R)" and "(Un)" of a skill list,
/// which a voice reads as stray letters.
fn drop_tags(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        if chars[at] == '(' {
            let inner: String = chars[at + 1..]
                .iter()
                .take_while(|c| c.is_alphabetic())
                .collect();
            let len = inner.chars().count();
            let tag = matches!(
                inner.as_str(),
                "T" | "M" | "L" | "P" | "A" | "R" | "U" | "Un" | "Ru"
            ) && chars.get(at + 1 + len) == Some(&')');
            if tag {
                at += len + 2;
                continue;
            }
        }
        out.push(chars[at]);
        at += 1;
    }
    out
}

fn rate_readout(text: &str) -> Option<String> {
    // The rate belongs to the parenthesized value, not the maximum.
    for (header, stat, unit) in [
        ("Health(/R per hour):", "Health", "hour"),
        ("Mana(/R per hour):", "Mana", "hour"),
        ("Stam(/R per min):", "Stamina", "minute"),
    ] {
        if let Some(values) = text.trim().strip_prefix(header)
            && let Some((count, rate)) = values.strip_suffix(')')?.split_once('(')
            && count.contains('/')
            && rate.chars().any(|c| c.is_ascii_digit())
        {
            return Some(format!(
                "{stat}: {}. {stat} rate per {unit}: {}",
                count.trim(),
                rate.trim()
            ));
        }
    }
    None
}

/// Read progress counters without turning prose fractions, dates or URLs into stats.
fn progress_counts(text: &str) -> String {
    let readout = rate_readout(text);
    let text = readout.as_deref().unwrap_or(text);
    let list = text.contains('|');
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    for (slash, _) in text.match_indices('/') {
        let left = text[..slash].trim_end();
        let right = text[slash + 1..].trim_start();
        let numeric = |c: char| c.is_ascii_digit() || matches!(c, ',' | '.');
        let prefix = left.trim_end_matches(numeric);
        let current = &left[prefix.len()..];
        if !current.ends_with(|c: char| c.is_ascii_digit())
            || prefix.ends_with(|c: char| c.is_alphanumeric() || c == '/')
        {
            continue;
        }
        let unknown = right.starts_with("??");
        let rest = if unknown {
            right.trim_start_matches('?')
        } else {
            // A named readout, a list, or an isolated count. Leave "70/30 split" alone.
            let suffix = right.trim_start_matches(numeric);
            if !right.starts_with(|c: char| c.is_ascii_digit())
                || suffix.starts_with(['/', '%'])
                || suffix.starts_with(char::is_alphanumeric)
                || !(current == "0"
                    || prefix.trim_end().ends_with(':')
                    || list
                    || (prefix.is_empty() && suffix.trim().is_empty()))
            {
                continue;
            }
            right
        };
        out.push_str(&text[start..left.len()]);
        out.push_str(if unknown {
            " out of unknown"
        } else {
            " out of "
        });
        start = text.len() - rest.len();
    }
    out.push_str(&text[start..]);
    out
}

/// Match explicit URLs and common bare domains without treating dotted numbers,
/// initials or ordinary sentence endings as links.
static WEB_LINK: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(concat!(
        r#"(?i)\b(?:(?:https?|ftp)://|www\.|(?:[a-z0-9-]+\.)+"#,
        r#"(?:com|org|net|edu|gov|gg|io|co|uk|me|ly|to|app|dev|info|xyz|ai|tv)\b)"#,
        r#"(?:[^\s<>()\[\]{}"“”‘’]|\([^()\s]*\))*"#,
    ))
    .expect("valid web link pattern")
});

pub fn contains_link(text: &str) -> bool {
    (text.contains('.') || text.contains("://")) && WEB_LINK.is_match(text)
}

fn without_links(text: &str) -> Cow<'_, str> {
    if !contains_link(text) {
        return Cow::Borrowed(text);
    }
    let stripped = WEB_LINK.replace_all(text, |m: &regex::Captures<'_>| {
        let url = &m[0];
        url[url.trim_end_matches(['.', ',', '!', '?', ';', ':']).len()..].to_owned()
    });
    let clean = stripped
        .replace("()", "")
        .replace("[]", "")
        .replace("<>", "")
        .replace("“”", "")
        .replace("\"\"", "");
    if clean.chars().any(char::is_alphanumeric) {
        Cow::Owned(clean)
    } else {
        Cow::Borrowed("")
    }
}

pub fn link_only(text: &str) -> bool {
    !text.is_empty() && without_links(text).is_empty()
}

static LEVEL: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)\bl[.\s-]*v[.\s-]*l(s?)(?:\.?\s*([0-9])|\b)")
        .expect("level abbreviation")
});
pub fn contains_level(text: &str) -> bool {
    LEVEL.is_match(text)
        || text
            .as_bytes()
            .windows(5)
            .any(|w| w.eq_ignore_ascii_case(b"level"))
}

/// The text a voice should be given for `text`.
pub fn speakable(text: &str, pronunciations: &[Pronunciation]) -> String {
    let text = without_links(text);
    let text = match stat_label(&text) {
        Some((label, expanded)) => text.replacen(label, expanded, 1),
        None => text.to_string(),
    };
    // Join spaced or dotted abbreviations and separate attached ranks
    // before applying the production's pronunciation rules.
    let text = LEVEL.replace_all(&text, |caps: &regex::Captures<'_>| {
        let label = if caps[1].is_empty() { "Lvl" } else { "Lvls" };
        match caps.get(2) {
            Some(n) => format!("{label} {}", n.as_str()),
            None => label.to_owned(),
        }
    });
    let text = drop_tags(&respell(&text, pronunciations));
    let text = if text.contains('/') {
        progress_counts(&text)
    } else {
        text
    };
    // A series may use runs of question marks as an unreadable stat or name.
    // Leave ordinary punctuation alone unless the series opted in.
    static UNKNOWN: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\?{3,}").expect("valid unknown marker"));
    let text = if text.contains("???")
        && let Some(rule) = pronunciations.iter().find(|rule| rule.written == "???")
    {
        UNKNOWN.replace_all(&text, regex::NoExpand(&format!(" {} ", rule.spoken)))
    } else {
        Cow::Borrowed(text.as_str())
    };
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if word.is_empty() {
            return;
        }
        let spoken = match word.as_str() {
            w if w.eq_ignore_ascii_case("lvl") => "Level".to_string(),
            w if w.eq_ignore_ascii_case("lvls") => "Levels".to_string(),
            _ => unstretch_word(word),
        };
        out.push_str(&spoken);
        word.clear();
    };
    let chars: Vec<char> = text.chars().collect();
    for (at, &c) in chars.iter().enumerate() {
        if c.is_alphanumeric() {
            // "170k" is a hundred and seventy thousand.
            let next_is_word = chars.get(at + 1).is_some_and(|n| n.is_alphanumeric());
            if matches!(c, 'k' | 'K')
                && !next_is_word
                && !word.is_empty()
                && word.chars().all(|d| d.is_ascii_digit() || d == '.')
            {
                word.push_str(" thousand");
                flush(&mut word, &mut out);
                continue;
            }
            word.push(c);
            continue;
        }
        flush(&mut word, &mut out);
        match c {
            '|' => out.push(','),
            '[' | ']' | '{' | '}' | '_' | '*' | '#' | '~' => out.push(' '),
            '&' => out.push_str(" and "),
            other => out.push(other),
        }
    }
    flush(&mut word, &mut out);
    tidy_spaces(&out)
}

/// Parentheses can be interpreted as voice directions. Delay each pause until
/// the next word so an adjacent comma or sentence ending takes precedence.
fn read_asides(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pause = false;
    for c in text.chars() {
        if matches!(c, '(' | ')' | '（' | '）') {
            pause = true;
            continue;
        }
        if pause {
            if c.is_whitespace() {
                continue;
            }
            let before = out.trim_end();
            if !before.is_empty() && !matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | '”' | '’')
            {
                if before.ends_with(char::is_alphanumeric) {
                    out.push(',');
                }
                out.push(' ');
            }
            pause = false;
        }
        out.push(c);
    }
    tidy_spaces(&out)
}

/// The exact prompt shared by production, automatic retries and quality review.
/// Keep chapter metadata intact while avoiding all-caps, unpunctuated delivery.
pub fn narration_prompt(text: &str, pronunciations: &[Pronunciation], heading: bool) -> String {
    // EPUB word joiners control line wrapping, not pronunciation.
    let mut spoken = speakable(&text.replace('\u{2060}', ""), pronunciations);
    // With very little context a trailing dash invites the voice to finish
    // the sentence. Give isolated interruptions a definite stopping point.
    let line = spoken.trim_matches(['“', '”', '"']);
    if let Some(fragment) = line.strip_suffix('—')
        && fragment.split_whitespace().count() <= 2
        && fragment.chars().any(char::is_alphabetic)
        && fragment
            .chars()
            .all(|c| c.is_alphabetic() || matches!(c, ' ' | '\'' | '’'))
    {
        spoken = format!("{}.", fragment.trim_end());
    }
    if heading {
        if spoken.chars().all(|c| !c.is_lowercase()) {
            let mut chars = spoken.chars();
            if let Some(first) = chars.next() {
                spoken = format!("{first}{}", chars.as_str().to_lowercase());
            }
        }
        if !spoken.is_empty() && !spoken.ends_with(['.', '!', '?']) {
            spoken.push('.');
        }
    }
    // Parentheses are frequently skipped entirely by the voice.
    static BONUS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\(\+([0-9][0-9,]*)\)").expect("valid bonus"));
    static PERCENT: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\(([0-9]+)%\)").expect("valid progress"));
    static PLUS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\+([0-9])").expect("valid positive number"));
    let spoken = BONUS.replace_all(&spoken, ", plus $1");
    let spoken = PERCENT.replace_all(&spoken, ". Progress, $1 percent");
    let spoken = PLUS.replace_all(&spoken, " plus $1");
    static MULTIPLIER: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\(\+[xX](\d+)\)").expect("valid multiplier"));
    let spoken = MULTIPLIER.replace_all(&spoken, ", times $1");
    let spoken = read_asides(&spoken.replace(" (Tier I)", ", Tier one"));
    let expanded = crate::numbers::spoken_numbers(&spoken);
    // Never truncate a dense table to fit the provider's hard request limit.
    if expanded.chars().count() > crate::speech::MAX_TEXT_CHARS {
        spoken
    } else {
        expanded
    }
}

/// An abbreviated stat label before a numeric value. Ordinary uses of these words
/// elsewhere in prose are left alone.
pub fn stat_label(text: &str) -> Option<(&str, &'static str)> {
    let (label, value) = text.trim_start().split_once(':')?;
    if !value
        .trim_start()
        .trim_start_matches(['+', '-'])
        .starts_with(|c: char| c.is_ascii_digit())
    {
        return None;
    }
    let label = label.trim_end();
    let expanded = match label.to_ascii_lowercase().as_str() {
        "vit" | "vitality" => "Vitality",
        "end" | "endurance" => "Endurance",
        "str" | "strength" => "Strength",
        "agi" | "agility" => "Agility",
        "lvl" | "level" => "Level",
        "health" => "Health",
        "mana" => "Mana",
        "stam" | "stamina" => "Stamina",
        _ => return None,
    };
    Some((label, expanded))
}

/// One space between words and none before closing punctuation.
fn tidy_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_whitespace() {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            continue;
        }
        if matches!(c, ',' | '.' | ';' | ':' | '!' | '?') && out.ends_with(' ') {
            out.pop();
        }
        // Two commas in a row, as "Lvl 3 | (R)" can leave, read as one pause.
        if c == ',' && out.ends_with(',') {
            continue;
        }
        out.push(c);
    }
    out.trim().trim_end_matches(',').trim_end().to_string()
}

/// Words with the apostrophes inside them, and where each starts.
fn words_with_starts(text: &str) -> Vec<(usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        if !chars[at].is_alphabetic() {
            at += 1;
            continue;
        }
        let start = at;
        let mut word = String::new();
        while at < chars.len() {
            let c = chars[at];
            let joins = matches!(c, '\'' | '\u{2019}')
                && chars.get(at + 1).is_some_and(|n| n.is_alphabetic());
            if c.is_alphabetic() || joins {
                word.push(c);
                at += 1;
            } else {
                break;
            }
        }
        // "Stormwarden's" is still "Stormwarden".
        for suffix in ["'s", "\u{2019}s"] {
            if let Some(stem) = word.strip_suffix(suffix) {
                word = stem.to_string();
            }
        }
        found.push((start, word));
    }
    found
}

/// Whether a word at char index `start` begins a sentence, so its capital proves nothing.
fn starts_sentence(chars: &[char], start: usize) -> bool {
    let mut at = start;
    while at > 0 {
        let c = chars[at - 1];
        if c.is_whitespace() {
            at -= 1;
            continue;
        }
        return matches!(
            c,
            '.' | '!'
                | '?'
                | '\u{2026}'
                | ':'
                | ';'
                | '\u{201c}'
                | '"'
                | '\u{2018}'
                | '('
                | '['
                | '\u{2014}'
                | '-'
                | '|'
        );
    }
    true
}

/// Names a book uses: capitalized in mid-sentence at least twice and never written in
/// lower case. Returns each with how often it occurs, most frequent first.
pub fn proper_names<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<(String, usize)> {
    #[derive(Default)]
    struct Seen {
        mid_sentence: usize,
        lower: usize,
        total: usize,
        spellings: HashMap<String, usize>,
    }
    let mut seen: HashMap<String, Seen> = HashMap::new();
    for text in texts {
        let chars: Vec<char> = text.chars().collect();
        for (start, word) in words_with_starts(text) {
            let letters = word.chars().filter(|c| c.is_alphabetic()).count();
            // "I've" and "I'll" are capitalized for another reason.
            let contraction_of_i = word.starts_with("I'") || word.starts_with("I\u{2019}");
            if letters < 3 || contraction_of_i {
                continue;
            }
            let key: String = word.chars().map(fold).collect();
            let entry = seen.entry(key).or_default();
            entry.total += 1;
            let first_upper = word.chars().next().is_some_and(char::is_uppercase);
            let shouted = word
                .chars()
                .filter(|c| c.is_alphabetic())
                .all(char::is_uppercase);
            if !first_upper {
                entry.lower += 1;
            } else if !shouted {
                *entry.spellings.entry(word.clone()).or_default() += 1;
                if !starts_sentence(&chars, start) {
                    entry.mid_sentence += 1;
                }
            }
        }
    }
    let mut names: Vec<(String, usize)> = seen
        .into_values()
        .filter(|s| s.mid_sentence >= 2 && s.lower == 0)
        .filter_map(|s| {
            let spelling = s
                .spellings
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?
                .0;
            Some((spelling, s.total))
        })
        .collect();
    names.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    names
}

/// The book's names, looked up by passage.
#[derive(Debug, Clone, Default)]
pub struct NameList {
    by_key: HashMap<String, String>,
}

/// Hint words beyond this many per passage crowd the recognizer's prompt.
const NAMES_PER_PASSAGE: usize = 16;

impl NameList {
    pub fn new(names: impl IntoIterator<Item = String>) -> Self {
        let by_key = names
            .into_iter()
            .map(|name| (name.chars().map(fold).collect(), name))
            .collect();
        Self { by_key }
    }

    pub fn len(&self) -> usize {
        self.by_key.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }

    /// The names that appear in `text`, each once, in order of appearance.
    pub fn found_in(&self, text: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        for (_, word) in words_with_starts(text) {
            let key: String = word.chars().map(fold).collect();
            if let Some(name) = self.by_key.get(&key)
                && !found.contains(name)
            {
                found.push(name.clone());
                if found.len() == NAMES_PER_PASSAGE {
                    break;
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(written: &str, spoken: &str) -> Pronunciation {
        Pronunciation {
            written: written.into(),
            spoken: spoken.into(),
        }
    }

    #[test]
    fn respellings_apply_to_whole_words_in_any_case_and_apostrophe() {
        let list = [say("K'vesh", "Kay-vesh"), say("Tor", "Torr")];
        assert_eq!(
            respell("K\u{2019}vesh met Toruun and k'vesh's friend Tor.", &list),
            "Kay-vesh met Toruun and Kay-vesh's friend Torr."
        );
        assert!(mentions("He saw K\u{2019}vesh.", "K'vesh"));
        assert!(!mentions("Toruun", "Tor"));
    }

    #[test]
    fn acronyms_expand_once_at_word_boundaries() {
        let rules = [say("PP", "Path Points"), say("Path", "Trail")];
        assert_eq!(
            narration_prompt("PP, pp! [Pp] happy APP. Path.", &rules, false),
            "Path Points, Path Points! Path Points happy APP. Trail."
        );
        assert_eq!(
            narration_prompt("100 PP.", &rules[..1], false),
            "one hundred Path Points."
        );
    }

    #[test]
    fn stretched_sound_effects_become_words() {
        assert_eq!(speakable("WHOOOOOOSH!", &[]), "Whoosh!");
        assert_eq!(speakable("WHOOOOOOOSSSSSHHHHH!", &[]), "Whoosh!");
        assert_eq!(speakable("Whoooooooossh!", &[]), "Whoosh!");
        assert_eq!(speakable("RUMMBLLLEEEEEEE!", &[]), "Rumble!");
        assert_eq!(speakable("RUMMMMMMMMBBLLLLLLLEEEEEEEE!", &[]), "Rumble!");
        assert_eq!(speakable("HOOOOOOOWWWWWLLLLLLLLLLL!", &[]), "Howl!");
        assert_eq!(speakable("Buzzzzz! BOOOOM!", &[]), "Buzz! Boom!");
        assert_eq!(
            speakable("Hmmm. SHHHHH! Skreeeee!", &[]),
            "Hmm. Shh! Skree!"
        );
        assert_eq!(speakable("Tier III and VIII", &[]), "Tier III and VIII");
        assert_eq!(speakable("Ruuuuuummmmmbbbbllllleeeee.", &[]), "Rumble.");
        assert_eq!(speakable("Nooooo, she said.", &[]), "No, she said.");
        assert_eq!(speakable("BOOM-BOOM.", &[]), "BOOM-BOOM.");
        // Ordinary doubled letters are left alone.
        assert_eq!(
            speakable("The cook took a book.", &[]),
            "The cook took a book."
        );
    }

    #[test]
    fn links_are_silent_but_surrounding_words_survive() {
        for text in [
            "(https://discord.gg/example)",
            "DISCORD.GG/example!",
            "www.example.org",
            "<https://example.test/path?q=1#here>",
            "https://example.org/a_(b)",
        ] {
            assert!(link_only(text));
            assert_eq!(speakable(text, &[]), "");
        }
        assert_eq!(
            speakable("Join us (https://discord.gg/test) today.", &[]),
            "Join us today."
        );
        assert_eq!(
            speakable("See [the map](https://example.org). Next.", &[]),
            "See the map. Next."
        );
        assert_eq!(
            speakable("A.B. scored 3.5. Good.", &[]),
            "A.B. scored 3.5. Good."
        );
    }

    #[test]
    fn separates_layout_controls_from_interrupted_speech() {
        assert_eq!(narration_prompt("“You\u{2060}—”", &[], false), "You.");
        assert_eq!(narration_prompt("“You are—”", &[], false), "You are.");
        assert_eq!(
            narration_prompt("Wait\u{2060}—what?", &[], false),
            "Wait—what?"
        );
        assert_eq!(
            narration_prompt("“I was going to—”", &[], false),
            "“I was going to—”"
        );
    }

    #[test]
    fn reads_asides_without_voice_control_syntax() {
        for (input, expected) in [
            ("His (and also her) laugh.", "His, and also her, laugh."),
            ("Seven (and a half) people", "Seven, and a half, people"),
            (
                "He left (early), but returned.",
                "He left, early, but returned.",
            ),
            ("He left (Tuesday).", "He left, Tuesday."),
            ("(Domain) Sea (T): Waves", "Domain, Sea: Waves"),
            ("Class: Lord (+x5)", "Class: Lord, times five"),
            ("(It) worked.", "It, worked."),
            (
                "A (small (tiny) thing) fell.",
                "A, small, tiny, thing, fell.",
            ),
        ] {
            assert_eq!(narration_prompt(input, &[], false), expected);
        }
    }

    #[test]
    fn series_unknown_markers_leave_counters_and_questions_intact() {
        let rules = [Pronunciation {
            written: "???".into(),
            spoken: "unknown".into(),
        }];
        assert_eq!(
            narration_prompt("Aether II ??? | Tree ????? | Flame 0/????", &rules, false),
            "Aether II unknown, Tree unknown, Flame zero out of unknown"
        );
        assert_eq!(
            narration_prompt("Authority: ??? (Please activate)", &rules, false),
            "Authority: unknown, Please activate"
        );
        assert_eq!(
            narration_prompt("Recalculating—??? What? Why??", &rules, false),
            "Recalculating— unknown What? Why??"
        );
        assert_eq!(narration_prompt("What???", &[], false), "What???");
    }

    #[test]
    fn production_reads_counts_and_headings_as_words() {
        for (text, expected) in [
            ("LVL535", "Level five hundred and thirty-five"),
            (
                "L.V.L. 42 | L V L 3 | Lvls 10",
                "Level forty-two, Level three, Levels ten",
            ),
            ("Lvl 535", "Level five hundred and thirty-five"),
            ("Gain +535!", "Gain plus five hundred and thirty-five!"),
            (
                "Level: 63 (72%)",
                "Level: sixty-three. Progress, seventy-two percent",
            ),
            ("Path 0/???", "Path zero out of unknown"),
            (
                "Mana: 4,098.05",
                "Mana: four thousand and ninety-eight point zero five",
            ),
            (
                "Code 007, A535, 21st, 1/2, 70/30, 12:45, 1.2.3.",
                "Code 007, A535, 21st, 1/2, 70/30, 12:45, 1.2.3.",
            ),
        ] {
            assert_eq!(narration_prompt(text, &[], false), expected);
        }
        assert_eq!(
            narration_prompt("CHAPTER FIFTY-THREE", &[], true),
            "Chapter fifty-three."
        );
        assert_eq!(
            narration_prompt("Chapter 105", &[], true),
            "Chapter one hundred and five."
        );
    }

    #[test]
    fn progress_and_rates_are_read_in_order() {
        assert_eq!(
            speakable(
                "Path I 0/??? | Path III 0/500 | Path IV 25/10,000 | Path V 0/?????",
                &[]
            ),
            "Path I 0 out of unknown, Path III 0 out of 500, Path IV 25 out of 10,000, Path V 0 out of unknown"
        );
        assert_eq!(
            speakable("Influence: 1,113,002 / ????", &[]),
            "Influence: 1,113,002 out of unknown"
        );
        assert_eq!(
            speakable("Mana(/R per hour): 12,586.5/12,586.5 (3,065.75)", &[]),
            "Mana: 12,586.5 out of 12,586.5. Mana rate per hour: 3,065.75"
        );
        assert_eq!(
            speakable("Stam(/R per min): 3,990/3,999 (391)", &[]),
            "Stamina: 3,990 out of 3,999. Stamina rate per minute: 391"
        );
        assert_eq!(speakable("Stam: 42", &[]), "Stamina: 42");
        assert_eq!(
            speakable("Stam(/R per min): 10,145/10,145 (4,098.5)", &[]),
            "Stamina: 10,145 out of 10,145. Stamina rate per minute: 4,098.5"
        );
        for prose in [
            "A 70/30 split.",
            "Take 1/2 a cup.",
            "12/13/2026",
            "What???",
            "Y/N",
        ] {
            assert_eq!(speakable(prose, &[]), prose);
        }
    }

    #[test]
    fn table_symbols_and_abbreviations_are_read_aloud() {
        assert_eq!(
            speakable("Aether Detection Lvl 356 | Manipulation Lvl 302", &[]),
            "Aether Detection Level 356, Manipulation Level 302"
        );
        assert_eq!(
            speakable("[Next Tithe: 170k]", &[]),
            "Next Tithe: 170 thousand"
        );
        assert_eq!(speakable("Salt & pepper", &[]), "Salt and pepper");
        assert_eq!(
            speakable("Precise Slash (R) Lvl 209 | Wits (Ru) Lvl 402 |", &[]),
            "Precise Slash Level 209, Wits Level 402"
        );
        // Longer words in brackets are read.
        assert_eq!(speakable("He left (Tuesday).", &[]), "He left (Tuesday).");
        // Plain prose is unchanged.
        let prose = "\u{201c}Maybe another day,\u{201d} the Stormwarden said.";
        assert_eq!(speakable(prose, &[]), prose);
    }

    #[test]
    fn names_are_capitalized_mid_sentence_and_never_lower_case() {
        let book = [
            "The Stormwarden snorted. He looked at Esmira.",
            "\u{201c}Auntie,\u{201d} Toruun whispered to Esmira and the Stormwarden's friend.",
            "Esmira nodded. Toruun smiled at the Stormwarden.",
            "Then the Hound slept. A hound barked. Then Aldous left with Toruun.",
            "So I\u{2019}ve heard, and I\u{2019}ve seen it.",
        ];
        let names = proper_names(book);
        let found: Vec<&str> = names.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(found, ["Esmira", "Stormwarden", "Toruun"]);
        assert_eq!(names[0].1, 3);
        // "Hound" also appears in lower case; "Aldous" only once mid-sentence.
        assert!(!found.contains(&"Hound") && !found.contains(&"Aldous"));
    }

    #[test]
    fn a_passage_lists_only_the_names_it_uses() {
        let names = NameList::new(["Stormwarden".to_string(), "Esmira".to_string()]);
        assert_eq!(
            names.found_in("The stormwarden's eyes met Esmira's, and the Stormwarden smiled."),
            ["Stormwarden", "Esmira"]
        );
        assert!(names.found_in("Nobody here.").is_empty());
    }

    #[test]
    fn empty_or_identical_respellings_are_refused() {
        assert_eq!(
            say(" K'vesh ", " Kay  vesh ").cleaned(),
            Some(say("K'vesh", "Kay vesh"))
        );
        assert_eq!(say("x", "").cleaned(), None);
        assert_eq!(say("same", "same").cleaned(), None);
    }
}
