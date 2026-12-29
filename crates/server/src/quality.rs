//! Additional checks for audiobook takes. Historical evidence comes only from
//! aligned recordings linked to earlier books, never from generated passages.
use std::collections::HashMap;

use nf_core::hearing::{HeardWord, locate, reading_key};
use nf_core::narration::{NameList, Pronunciation, narration_prompt, respell};
use nf_core::verify::{QualityIssue, compare, wrong_count};
use nf_database::Segment;
use nf_providers::Transcription;
use uuid::Uuid;

pub(crate) fn heading(s: &Segment) -> bool {
    s.speaker.is_none() && s.text.trim().eq_ignore_ascii_case(s.chapter_title.trim())
}

pub(crate) fn prompt(s: &Segment, pronunciations: &[Pronunciation]) -> String {
    narration_prompt(&s.text, pronunciations, heading(s))
}

#[derive(Default, Clone)]
struct Readings {
    // Normalized recognition -> independent examples, one playable source clip.
    forms: HashMap<String, (usize, Uuid)>,
    total: usize,
}

pub(crate) struct BookChecks {
    names: NameList,
    history: HashMap<String, Readings>,
}

fn heard_words(text: &str, name: &str) -> Vec<HeardWord> {
    let target = reading_key(name);
    let mut input = text.split_whitespace().peekable();
    let mut words = Vec::new();
    while let Some(word) = input.next() {
        if let Some(next) = input.peek() {
            let joined = format!("{}{}", reading_key(word), reading_key(next));
            if joined == target || joined.strip_suffix('s') == Some(target.as_str()) {
                input.next();
                words.push(target.clone());
                continue;
            }
        }
        words.push(word.to_owned());
    }
    words
        .into_iter()
        .map(|w| HeardWord {
            text: w,
            start_secs: 0.,
            end_secs: 0.,
        })
        .collect()
}

pub(crate) fn expansions(text: &str, rules: &[Pronunciation]) -> Vec<String> {
    rules
        .iter()
        .filter(|p| p.spoken.contains(' ') && nf_core::narration::mentions(text, &p.written))
        .map(|p| p.spoken.clone())
        .collect()
}

pub(crate) fn missing_expansion(forms: &[String], expected: &str, heard: &str) -> bool {
    fn count(text: &str, phrase: &str) -> usize {
        let words = |s: &str| {
            s.split(|c: char| !c.is_alphanumeric())
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase)
                .collect::<Vec<_>>()
        };
        let phrase = words(phrase);
        words(text)
            .windows(phrase.len().max(1))
            .filter(|w| *w == phrase)
            .count()
    }
    forms
        .iter()
        .any(|form| count(expected, form) > count(heard, form))
}

impl BookChecks {
    pub fn new(names: NameList, samples: Vec<(Uuid, String, String)>) -> Self {
        let mut history = HashMap::<String, Readings>::new();
        for (sample, written, heard) in samples {
            for name in names.found_in(&written) {
                let readings = history.entry(name.clone()).or_default();
                if readings.total >= 40 {
                    continue;
                }
                let Some(first) = locate(&written, &name, &heard_words(&heard, &name))
                    .into_iter()
                    .next()
                else {
                    continue;
                };
                let key = reading_key(&first.heard);
                if key.is_empty() || first.heard.split_whitespace().count() > 3 {
                    continue;
                }
                readings.forms.entry(key).or_insert((0, sample)).0 += 1;
                readings.total += 1;
            }
        }
        history.retain(|_, v| {
            v.total >= 3
                && v.forms
                    .values()
                    .filter(|(n, _)| *n >= 2)
                    .map(|(n, _)| *n)
                    .sum::<usize>()
                    * 2
                    >= v.total
        });
        Self { names, history }
    }

    pub fn for_segment(&self, s: &Segment, pronunciations: &[Pronunciation]) -> ClipChecks {
        let mut checks = ClipChecks {
            heading: heading(s),
            expansions: expansions(&s.text, pronunciations),
            numeric: s.text.chars().any(|c| c.is_ascii_digit()),
            ..Default::default()
        };
        for name in self.names.found_in(&s.text) {
            let spoken = respell(&name, pronunciations);
            if let Some(history) = self.history.get(&name) {
                // A hint here would bias the recognizer towards the very name under test.
                checks.references.push((spoken, history.clone()));
            } else {
                checks.hints.push(spoken);
            }
        }
        checks
    }
}

#[derive(Default)]
pub(crate) struct ClipChecks {
    pub hints: Vec<String>,
    pub heading: bool,
    numeric: bool,
    expansions: Vec<String>,
    references: Vec<(String, Readings)>,
}

fn issue(message: &str) -> Option<QualityIssue> {
    Some(QualityIssue {
        message: message.into(),
        sample_id: None,
    })
}

// Small spelling differences are common even in human narration. Count
// insertions, deletions and substitutions without a full alignment matrix.
fn similar(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let length = a.chars().count().max(b.chars().count());
    let tolerance = (length / 3).max(1);
    if a.chars().count().abs_diff(b.chars().count()) > tolerance {
        return false;
    }
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for x in a.chars() {
        let mut prev = row[0];
        row[0] += 1;
        for (i, y) in b.chars().enumerate() {
            let cost = (prev + usize::from(x != y)).min(1 + row[i].min(row[i + 1]));
            prev = row[i + 1];
            row[i + 1] = cost;
        }
    }
    row.last().is_some_and(|v| *v <= tolerance)
}

// A recognizer can supply credible words even through a sudden whisper.
// Measure 100 ms blocks relative to this take, independent of voice and gain.
// Require several words inside a sustained drop so pauses do not count.
fn fades(audio: &std::path::Path, t: &Transcription) -> Option<bool> {
    if t.words.len() < 3 {
        return None;
    }
    let mut reader = hound::WavReader::open(audio).ok()?;
    let spec = reader.spec();
    let block = spec.sample_rate as usize * spec.channels as usize / 10;
    if block == 0 || reader.len() as usize / block > 6000 {
        return None;
    }
    fn energies<I: Iterator<Item = Result<f64, hound::Error>>>(
        samples: I,
        block: usize,
    ) -> Option<Vec<f64>> {
        let mut levels = vec![];
        let mut energy = 0.;
        for (i, sample) in samples.enumerate() {
            let x = sample.ok()?;
            energy += x * x;
            if (i + 1) % block == 0 {
                levels.push(energy);
                energy = 0.;
            }
        }
        Some(levels)
    }
    let levels = match spec.sample_format {
        hound::SampleFormat::Float => {
            energies(reader.samples::<f32>().map(|s| s.map(f64::from)), block)?
        }
        hound::SampleFormat::Int => {
            energies(reader.samples::<i32>().map(|s| s.map(f64::from)), block)?
        }
    };
    if levels.len() < 25 {
        return None;
    }
    let mut sorted = levels.clone();
    let p90 = sorted.len() * 9 / 10;
    let threshold = *sorted.select_nth_unstable_by(p90, f64::total_cmp).1 / 400.;
    let mut start = 0;
    for (i, energy) in levels.iter().enumerate() {
        if *energy >= threshold {
            start = i + 1;
        } else if i + 1 - start >= 16
            && t.words
                .iter()
                .filter(|w| {
                    let mid = (w.start_secs + w.end_secs) * 5.;
                    mid >= start as f64 && mid < (i + 1) as f64
                })
                .take(3)
                .count()
                == 3
        {
            return Some(true);
        }
    }
    Some(false)
}

impl ClipChecks {
    pub fn check_audio(
        &self,
        text: &str,
        t: &Transcription,
        audio: &std::path::Path,
    ) -> Option<QualityIssue> {
        if fades(audio, t) == Some(true) {
            return issue("The voice became much quieter across several words.");
        }
        self.assess(text, t)
    }

    pub fn assess(&self, text: &str, t: &Transcription) -> Option<QualityIssue> {
        if missing_expansion(&self.expansions, text, &t.text) {
            return issue("An expanded pronunciation was missing or read as letters.");
        }
        if self.heading && compare(text, &t.text).errors() != 0 {
            return issue("The chapter heading was not read exactly.");
        }
        if nf_core::verify::wrong_level(text, &t.text) {
            return issue("A level label was missing, changed or spelled out.");
        }
        if self.numeric && wrong_count(text, &t.text) {
            return issue("A number was dropped, changed or read as separate digits.");
        }
        if self.numeric
            && text.split_whitespace().count() <= 8
            && compare(text, &t.text).errors() != 0
        {
            return issue("The wording of a short numeric passage changed.");
        }
        if t.text.trim().is_empty()
            || t.words
                .windows(3)
                .any(|ws| ws.iter().all(|w| w.confidence.is_some_and(|p| p < 0.35)))
        {
            return issue(
                "Speech was missing or several consecutive words were hard to recognize.",
            );
        }
        let noises = |s: &str| {
            s.split_whitespace()
                .map(reading_key)
                .filter(|w| {
                    w.len() >= 3
                        && w.as_bytes().windows(2).any(|pair| pair[0] == pair[1])
                        && w.chars().all(|c| "mhpfnu".contains(c))
                })
                .count()
        };
        if noises(&t.text) >= noises(text) + 2 {
            return issue("Several unexpected humming or breath sounds replaced speech.");
        }
        for (name, reference) in &self.references {
            for occurrence in locate(text, name, &heard_words(&t.text, name)) {
                let key = reading_key(&occurrence.heard);
                let familiar = |s: &str| {
                    similar(s, &reading_key(name))
                        || reference
                            .forms
                            .iter()
                            .any(|(form, (n, _))| *n >= 2 && similar(s, form))
                };
                if familiar(&key)
                    || occurrence
                        .heard
                        .split_whitespace()
                        .any(|word| familiar(&reading_key(word)))
                {
                    continue;
                }
                let Some((_, (_, sample))) =
                    reference.forms.iter().max_by_key(|(k, (n, _))| (*n, *k))
                else {
                    continue;
                };
                let reading = if key.is_empty() {
                    "no matching word"
                } else {
                    &occurrence.heard
                };
                return Some(QualityIssue {
                    message: format!(
                        "Check {name}. Heard {reading}, which differs from recurring readings in {} earlier recording samples.",
                        reference.total
                    ),
                    sample_id: Some(*sample),
                });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn heard(text: &str) -> Transcription {
        Transcription {
            text: text.into(),
            language: "en".into(),
            duration_secs: 2.,
            transcribe_seconds: 0.,
            words: vec![],
        }
    }
    #[test]
    fn detects_a_sustained_volume_drop_under_words_only() {
        let tmp = tempfile::NamedTempFile::new().expect("temporary audio");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut out = hound::WavWriter::create(tmp.path(), spec).expect("wav");
        for i in 0..32000 {
            out.write_sample(if (8000..24000).contains(&i) {
                100i16
            } else {
                10000i16
            })
            .expect("sample");
        }
        out.finalize().expect("finish");
        let mut clip = heard("We are home");
        clip.words = (0..3)
            .map(|i| nf_providers::TimedWord {
                text: "word".into(),
                start_secs: 1.1 + i as f64 * 0.4,
                end_secs: 1.4 + i as f64 * 0.4,
                confidence: Some(0.99),
            })
            .collect();
        assert_eq!(fades(tmp.path(), &clip), Some(true));
        clip.words[0].start_secs = 0.;
        clip.words[0].end_secs = 0.5;
        assert_eq!(fades(tmp.path(), &clip), Some(false));
    }
    #[test]
    fn compares_recurring_names_with_source_audio() {
        let inputs: Vec<_> = (0..3)
            .map(|_| {
                (
                    Uuid::now_v7(),
                    "I saw Tarvel arrive".to_string(),
                    "I saw Tarville arrive".to_string(),
                )
            })
            .collect();
        let source = inputs[0].0;
        let book = BookChecks::new(NameList::new(["Tarvel".into()]), inputs);
        let check = ClipChecks {
            references: vec![("Tarvel".into(), book.history["Tarvel"].clone())],
            ..Default::default()
        };
        let line = "I saw Tarvel arrive";
        assert_eq!(heard_words("ghost hounds", "Ghosthound").len(), 1);
        assert!(check.assess(line, &heard("I saw Tarvell arrive")).is_none());
        assert!(
            check
                .assess(line, &heard("I saw Tarville arrive"))
                .is_none()
        );
        assert_eq!(
            check
                .assess(line, &heard("I saw trouble arrive"))
                .expect("unfamiliar reading")
                .sample_id,
            Some(source)
        );
    }
    #[test]
    fn rejects_unclear_words_and_changed_headings_and_counts() {
        let mut check = ClipChecks::default();
        assert!(
            check
                .assess("We are home", &heard("We mmmm phhh"))
                .is_some()
        );
        let mut clip = heard("We are home");
        clip.words = clip
            .text
            .split_whitespace()
            .map(|s| nf_providers::TimedWord {
                text: s.into(),
                start_secs: 0.,
                end_secs: 0.4,
                confidence: Some(0.15),
            })
            .collect();
        assert!(check.assess("We are home", &clip).is_some());
        check.heading = true;
        assert!(
            check
                .assess("Chapter one.", &heard("Cute terror one"))
                .is_some()
        );
        assert!(check.assess("Chapter one.", &heard("Chapter 1")).is_none());
        check.heading = false;
        check.numeric = true;
        assert!(
            check
                .assess(
                    "Block Level twelve and Dodge Level five.",
                    &heard("Block lvl 12 and Dodge level 5")
                )
                .is_some()
        );
        let line = "Level five hundred and thirty-five.";
        assert!(check.assess(line, &heard("Level 535")).is_none());
        assert!(check.assess(line, &heard("Rebel 535")).is_some());
        assert!(
            check
                .assess(line, &heard("Level five three five"))
                .is_some()
        );
    }
}
