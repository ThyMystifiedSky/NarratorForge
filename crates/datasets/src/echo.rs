//! Whisper sometimes reports a word twice: a copy that begins exactly where the first ends and
//! is too short, or too improbable, to have been spoken.

use crate::SpokenWord;

/// A copy starting later than this after the word is a separate word.
const CONTIGUOUS_SECS: f64 = 0.02;

fn letters(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn is_echo(word: &SpokenWord, next: &SpokenWord) -> bool {
    let length = next.end_secs - next.start_secs;
    let probability = next.confidence.unwrap_or(1.0);
    word.file == next.file
        && word.chapter == next.chapter
        && next.start_secs - word.end_secs <= CONTIGUOUS_SECS
        && (length < 0.15 || (length < 0.35 && probability < 0.7) || probability < 0.05)
        && !letters(&next.text).is_empty()
        && letters(&word.text) == letters(&next.text)
}

/// Folds each echo into the word it copies, which keeps the later end time and any
/// punctuation only the echo carried.
pub(crate) fn merge_echoes(words: &[SpokenWord]) -> Vec<SpokenWord> {
    let mut out: Vec<SpokenWord> = Vec::with_capacity(words.len());
    for next in words {
        match out.last_mut() {
            Some(word) if is_echo(word, next) => {
                word.end_secs = word.end_secs.max(next.end_secs);
                let ends_marked = |t: &str| t.trim_end().ends_with(['.', '?', '!', ',', ';', ':']);
                if ends_marked(&next.text) && !ends_marked(&word.text) {
                    word.text.clone_from(&next.text);
                }
            }
            _ => out.push(next.clone()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start_secs: f64, end_secs: f64, probability: f64) -> SpokenWord {
        SpokenWord {
            text: text.into(),
            file: 0,
            chapter: 0,
            start_secs,
            end_secs,
            confidence: Some(probability),
        }
    }

    fn texts(words: &[SpokenWord]) -> Vec<&str> {
        words.iter().map(|w| w.text.as_str()).collect()
    }

    // Timings and probabilities as measured on a real narration.
    #[test]
    fn recognizer_echoes_are_folded_into_the_word_they_copy() {
        for (first, echo) in [
            // Short and improbable.
            ((94.18, 94.62, 0.998), (94.62, 94.86, 0.10)),
            // Too short to say, however sure the recognizer was.
            ((47.78, 48.06, 1.0), (48.06, 48.14, 0.92)),
            // Long, but the recognizer all but rejected it.
            ((184.64, 185.04, 0.999), (185.04, 185.64, 0.0002)),
        ] {
            let merged = merge_echoes(&[
                word("all", first.0 - 0.4, first.0, 0.99),
                word("directions", first.0, first.1, first.2),
                word("directions.", echo.0, echo.1, echo.2),
            ]);
            assert_eq!(texts(&merged), ["all", "directions."]);
            assert!((merged[1].end_secs - echo.1).abs() < 1e-9);
        }
    }

    #[test]
    fn words_a_narrator_really_repeats_are_kept() {
        // Spoken at length, with confidence.
        let said_twice = [word("no,", 1.0, 1.3, 0.99), word("no.", 1.3, 1.7, 0.97)];
        assert_eq!(merge_echoes(&said_twice).len(), 2);
        // Apart in time, even though short.
        let apart = [word("go", 1.0, 1.1, 0.99), word("go", 1.5, 1.6, 0.4)];
        assert_eq!(merge_echoes(&apart).len(), 2);
        // Different words.
        let different = [word("a", 1.0, 1.1, 0.99), word("an", 1.1, 1.2, 0.1)];
        assert_eq!(merge_echoes(&different).len(), 2);
        // Never across audio chapters.
        let mut chapters = [word("end", 1.0, 1.3, 0.99), word("end", 1.3, 1.4, 0.1)];
        chapters[1].chapter = 1;
        assert_eq!(merge_echoes(&chapters).len(), 2);
    }
}
