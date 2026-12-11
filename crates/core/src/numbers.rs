//! Writes English numbers as digits, so that "one hundred" and "100" compare as the same word.
//! Both sides of a comparison go through this, so a word wrongly read as a number still
//! matches itself.

use std::ops::Range;

const UNITS: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const UNIT_ORDINALS: [&str; 20] = [
    "zeroth",
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
    "sixth",
    "seventh",
    "eighth",
    "ninth",
    "tenth",
    "eleventh",
    "twelfth",
    "thirteenth",
    "fourteenth",
    "fifteenth",
    "sixteenth",
    "seventeenth",
    "eighteenth",
    "nineteenth",
];
const TENS: [&str; 8] = [
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const TENS_ORDINALS: [&str; 8] = [
    "twentieth",
    "thirtieth",
    "fortieth",
    "fiftieth",
    "sixtieth",
    "seventieth",
    "eightieth",
    "ninetieth",
];

#[derive(Clone, Copy)]
enum Part {
    /// Below one hundred.
    Small(u64),
    Hundred,
    /// A thousand, million or billion.
    Scale(u64),
}

/// The part a word plays in a number, and whether it ends it as an ordinal.
fn part(word: &str) -> Option<(Part, bool)> {
    let position = |list: &[&str]| list.iter().position(|w| *w == word).map(|i| i as u64);
    if let Some(value) = position(&UNITS) {
        return Some((Part::Small(value), false));
    }
    if let Some(value) = position(&UNIT_ORDINALS) {
        return Some((Part::Small(value), true));
    }
    if let Some(index) = position(&TENS) {
        return Some((Part::Small(20 + 10 * index), false));
    }
    if let Some(index) = position(&TENS_ORDINALS) {
        return Some((Part::Small(20 + 10 * index), true));
    }
    let (cardinal, ordinal) = match word.strip_suffix("th") {
        Some(stem) => (stem, true),
        None => (word, false),
    };
    let found = match cardinal {
        "hundred" => Part::Hundred,
        "thousand" => Part::Scale(1_000),
        "million" => Part::Scale(1_000_000),
        "billion" => Part::Scale(1_000_000_000),
        _ => return None,
    };
    Some((found, ordinal))
}

#[derive(Default)]
struct Number {
    /// Completed thousands, millions and billions.
    total: u64,
    /// The group below one thousand being read.
    group: u64,
    smallest_scale: Option<u64>,
    /// Written in digits, so only "hundred" or a scale may extend it.
    digits: bool,
}

impl Number {
    /// Adds one part, or returns false if it cannot belong to this number.
    fn take(&mut self, part: Part) -> bool {
        match part {
            Part::Small(value) => {
                let tail = self.group % 100;
                let after_tens = tail >= 20 && tail.is_multiple_of(10) && (1..10).contains(&value);
                let fresh = tail == 0 && value > 0 && (self.group > 0 || self.total > 0);
                if self.digits || !(after_tens || fresh) {
                    return false;
                }
                self.group += value;
            }
            Part::Hundred => {
                if !(1..100).contains(&self.group) {
                    return false;
                }
                self.group *= 100;
                self.digits = false;
            }
            Part::Scale(scale) => {
                if self.group == 0 || self.smallest_scale.is_some_and(|s| scale >= s) {
                    return false;
                }
                self.total = self.total.saturating_add(self.group.saturating_mul(scale));
                self.group = 0;
                self.smallest_scale = Some(scale);
                self.digits = false;
            }
        }
        true
    }

    fn written(&self, ordinal: bool) -> String {
        let value = self.total.saturating_add(self.group);
        let suffix = match (ordinal, value % 100, value % 10) {
            (false, ..) => "",
            (true, 11..=13, _) => "th",
            (true, _, 1) => "st",
            (true, _, 2) => "nd",
            (true, _, 3) => "rd",
            _ => "th",
        };
        format!("{value}{suffix}")
    }
}

/// Removes the commas that group digits, which would otherwise split a number into words.
pub(crate) fn join_digit_groups(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    chars
        .iter()
        .enumerate()
        .filter(|&(i, &c)| {
            let grouping = c == ','
                && i > 0
                && digit(i - 1)
                && digit(i + 1)
                && digit(i + 2)
                && digit(i + 3)
                && !digit(i + 4);
            !grouping
        })
        .map(|(_, &c)| c)
        .collect()
}

/// Replaces each run of number words in lower-case words with one token of digits.
pub(crate) fn as_digits(words: Vec<String>) -> Vec<String> {
    number_token_spans(&words)
        .into_iter()
        .map(|(word, _)| word)
        .collect()
}

/// Normalizes whole numbers, retaining the source token range for each result.
pub fn number_token_spans(words: &[String]) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::with_capacity(words.len());
    let mut at = 0;
    while at < words.len() {
        let start = at;
        let word = words[at].as_str();
        let followed_by_large = words
            .get(at + 1)
            .and_then(|w| part(w))
            .is_some_and(|(p, _)| !matches!(p, Part::Small(_)));
        let (mut number, mut ordinal) = if word.bytes().all(|b| b.is_ascii_digit()) {
            match word.parse() {
                Ok(group) => (
                    Number {
                        group,
                        digits: true,
                        ..Number::default()
                    },
                    false,
                ),
                Err(_) => {
                    out.push((words[at].clone(), start..start + 1));
                    at += 1;
                    continue;
                }
            }
        } else if word == "a" && followed_by_large {
            // "a hundred" is one hundred.
            (
                Number {
                    group: 1,
                    ..Number::default()
                },
                false,
            )
        } else if let Some((Part::Small(group), ordinal)) = part(word) {
            (
                Number {
                    group,
                    ..Number::default()
                },
                ordinal,
            )
        } else {
            out.push((words[at].clone(), start..start + 1));
            at += 1;
            continue;
        };
        at += 1;
        // An ordinal ends a number.
        while !ordinal && at < words.len() {
            // "two hundred and six": "and" belongs only after a hundred or a scale.
            let joined = words[at] == "and"
                && number.group.is_multiple_of(100)
                && (number.group > 0 || number.total > 0);
            let next = at + usize::from(joined);
            let Some((found, ends)) = words.get(next).and_then(|w| part(w)) else {
                break;
            };
            if (joined && !matches!(found, Part::Small(_))) || !number.take(found) {
                break;
            }
            ordinal = ends;
            at = next + 1;
        }
        out.push((number.written(ordinal), start..at));
    }
    out
}
