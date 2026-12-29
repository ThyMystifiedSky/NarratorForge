//! Extracts standalone character dialogue from ebook-aligned training samples.

use std::collections::{BTreeMap, HashMap, HashSet};

use nf_characters::{Delivery, Quote, find_quotes, tagged_speaker};
use nf_core::{now_ms, verify::token_spans};
use nf_database::{Character, CharacterReference, Dataset, QuoteRow, SampleRow};
use nf_providers::TimedWord;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::app::{App, AppError};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReferenceSearch {
    book_id: Uuid,
    dataset_ids: Vec<Uuid>,
    consent: bool,
}

#[derive(Serialize)]
pub(crate) struct ReferenceSearchResult {
    dataset_id: Option<Uuid>,
    total_quotes: usize,
    named_quotes: usize,
    speakers: usize,
    with_reference: usize,
    references_added: usize,
    added: Vec<String>,
}

fn invalid(message: &str) -> AppError {
    AppError::Invalid(message.into())
}

fn words(text: &str) -> Vec<String> {
    token_spans(text)
        .into_iter()
        .map(|(word, _)| word)
        .collect()
}

struct Cut {
    start: f64,
    end: f64,
    heard: String,
    room: f64,
}

/// Find an exact, unique transcript match in the alignment window, with a gap to both
/// neighbouring words. An anchor can contain surrounding narration, which stays outside the cut.
fn isolate(needle: &[String], anchor: &SampleRow, spoken: &[TimedWord]) -> Option<Cut> {
    let window_start = anchor.start_secs - 0.3;
    let window_end = anchor.end_secs + 0.3;
    let start_index = spoken.partition_point(|w| w.start_secs < window_start - 1.0);
    let mut tokens = Vec::new();
    for (index, word) in (start_index..).zip(&spoken[start_index..]) {
        if word.start_secs >= window_end {
            break;
        }
        if word.end_secs > window_start {
            tokens.extend(words(&word.text).into_iter().map(|text| (text, index)));
        }
    }
    let mut hits = tokens
        .windows(needle.len())
        .enumerate()
        .filter(|(_, part)| part.iter().map(|(word, _)| word).eq(needle));
    let (index, hit) = hits.next()?;
    if hits.next().is_some() {
        return None;
    }
    let first = hit.first()?.1;
    let last = hit.last()?.1;
    if (index > 0 && tokens[index - 1].1 == first)
        || tokens
            .get(index + hit.len())
            .is_some_and(|token| token.1 == last)
    {
        return None;
    }
    let start = spoken[first].start_secs;
    let end = spoken[last].end_secs;
    let before = start - first.checked_sub(1).map_or(0.0, |i| spoken[i].end_secs);
    let after = spoken
        .get(last + 1)
        .map_or(0.3, |word| word.start_secs - end);
    let room = before.min(after);
    if !(2.5..=14.0).contains(&(end - start)) || room < 0.08 {
        return None;
    }
    let heard = spoken[first..=last]
        .iter()
        .map(|word| word.text.trim())
        .collect::<Vec<_>>()
        .join(" ");
    (words(&heard) == needle).then_some(Cut {
        start: start - 0.04,
        end: end + 0.03,
        heard,
        room,
    })
}

fn find_candidate(
    quote: &str,
    anchors: &[SampleRow],
    transcripts: &HashMap<i64, Vec<TimedWord>>,
) -> Option<(SampleRow, f64)> {
    let needle = words(quote);
    if !(6..=52).contains(&needle.len()) {
        return None;
    }
    anchors
        .iter()
        .filter_map(|anchor| {
            let text = words(&anchor.text);
            if !text.windows(needle.len()).any(|part| part == needle) {
                return None;
            }
            let cut = isolate(&needle, anchor, transcripts.get(&anchor.chapter)?)?;
            // Prefer breathing room up to half a second and a clip near six seconds.
            let score = cut.room.min(0.5) * 4.0 - (cut.end - cut.start - 6.0).abs() / 8.0;
            Some((
                SampleRow {
                    start_secs: cut.start,
                    end_secs: cut.end,
                    text: quote.to_string(),
                    heard: cut.heard,
                    corrected: None,
                    differences: json!([]),
                    confidence: 1.0,
                    rejection: Some("character_reference".into()),
                    included: false,
                    ..anchor.clone()
                },
                score,
            ))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

fn speaker_for<'a>(
    text: &'a str,
    quote: &Quote,
    saved: &HashMap<i64, &QuoteRow>,
    names: &'a HashMap<Uuid, String>,
) -> Option<&'a str> {
    match saved.get(&(quote.span.start as i64)) {
        Some(row) => names.get(&row.character_id?).map(String::as_str),
        None => tagged_speaker(text, quote),
    }
}

fn canonical<'a>(name: &'a str, cast: &'a [Character]) -> &'a str {
    cast.iter()
        .find(|character| character.name.eq_ignore_ascii_case(name))
        .or_else(|| {
            let mut aliases = cast.iter().filter(|character| {
                character
                    .aliases
                    .iter()
                    .any(|alias| alias.eq_ignore_ascii_case(name))
            });
            let candidate = aliases.next()?;
            aliases.next().is_none().then_some(candidate)
        })
        .map_or(name, |character| character.name.as_str())
}

impl App {
    async fn covered_deliveries(
        &self,
        cast: &[Character],
    ) -> Result<HashMap<String, HashSet<String>>, AppError> {
        let mut covered = HashMap::new();
        for character in cast {
            let mut deliveries: HashSet<_> = character.reference_variants.keys().cloned().collect();
            if let Some(id) = character.reference_sample_id
                && let Some(sample) = self.db.sample(id).await?
            {
                deliveries.insert(Delivery::of(&sample.text).key().into());
            }
            if !deliveries.is_empty() {
                covered.insert(character.name.to_lowercase(), deliveries);
            }
        }
        Ok(covered)
    }

    async fn reference_sections(
        &self,
        book: Uuid,
    ) -> Result<Vec<(i64, String, Vec<QuoteRow>)>, AppError> {
        let mut sections = Vec::new();
        for section in self.db.book_chapters(book).await? {
            let text = self
                .db
                .book_chapter(book, section.position)
                .await?
                .and_then(|chapter| chapter.text)
                .unwrap_or_default();
            let saved = self
                .db
                .quotes(book, Some(section.position), false, 0, u32::MAX)
                .await?;
            sections.push((section.position, text, saved));
        }
        Ok(sections)
    }

    pub(crate) async fn find_character_references(
        &self,
        series: Uuid,
        request: ReferenceSearch,
    ) -> Result<ReferenceSearchResult, AppError> {
        if !request.consent {
            return Err(invalid(
                "confirm the rights and narrator's consent for these recordings",
            ));
        }
        if request.dataset_ids.is_empty() || request.dataset_ids.len() > 20 {
            return Err(invalid("choose between one and twenty source datasets"));
        }
        let show = self
            .db
            .series(series)
            .await?
            .ok_or_else(|| invalid("no such series"))?;
        let book = self
            .db
            .book(request.book_id)
            .await?
            .filter(|book| book.series_id == Some(series))
            .ok_or_else(|| invalid("choose a book from this series"))?;
        let cast = self.db.characters(series).await?;
        let names: HashMap<_, _> = cast.iter().map(|c| (c.id, c.name.clone())).collect();
        let covered = self.covered_deliveries(&cast).await?;
        let mut target = HashSet::new();
        let mut named_quotes = 0;
        let mut total_quotes = 0;
        for (_, text, rows) in self.reference_sections(book.id).await? {
            let saved = rows.iter().map(|row| (row.start_byte, row)).collect();
            for quote in find_quotes(&text) {
                total_quotes += 1;
                if let Some(name) = speaker_for(&text, &quote, &saved, &names) {
                    named_quotes += 1;
                    target.insert(canonical(name, &cast).to_lowercase());
                }
            }
        }

        let mut best = Candidates::new();
        let mut read = HashSet::new();
        let mut sources = Vec::<Value>::new();
        for dataset_id in request.dataset_ids {
            let dataset = self.db.require_dataset(dataset_id).await?;
            if dataset.text_source != "ebook" {
                return Err(invalid("choose ebook-aligned datasets"));
            }
            for source in dataset.sources.as_array().into_iter().flatten() {
                let Some(recording_id) = source["recording_id"]
                    .as_str()
                    .and_then(|id| id.parse().ok())
                else {
                    continue;
                };
                if !read.insert((dataset_id, recording_id)) {
                    continue;
                }
                let Some(recording) = self.db.recording(recording_id).await? else {
                    continue;
                };
                let Some(source_book_id) = recording.book_id.filter(|id| *id != book.id) else {
                    continue;
                };
                if self
                    .db
                    .book(source_book_id)
                    .await?
                    .and_then(|book| book.series_id)
                    != Some(series)
                {
                    continue;
                }
                if source["book_id"]
                    .as_str()
                    .and_then(|id| id.parse::<Uuid>().ok())
                    != Some(source_book_id)
                {
                    continue;
                }
                let sections = self.reference_sections(source_book_id).await?;
                let anchors = self.db.reference_anchors(dataset_id, recording_id).await?;
                let transcripts = self
                    .db
                    .transcripts(recording_id, self.transcription_model.revision)
                    .await?;
                let found = tokio::task::spawn_blocking({
                    let names = names.clone();
                    let cast = cast.clone();
                    let target = target.clone();
                    let covered = covered.clone();
                    move || {
                        scan_recording(
                            sections,
                            anchors,
                            transcripts,
                            &target,
                            &covered,
                            &cast,
                            &names,
                        )
                    }
                })
                .await
                .map_err(|e| invalid(&e.to_string()))??;
                if !found.is_empty() {
                    sources.push(source.clone());
                }
                for (key, candidate) in found {
                    if best.get(&key).is_none_or(|old| candidate.2 > old.2) {
                        best.insert(key, candidate);
                    }
                }
            }
        }
        // A concurrent scan may have filled some of the same slots while this one ran.
        let _queueing = self.queueing.lock().await;
        let covered = self
            .covered_deliveries(&self.db.characters(series).await?)
            .await?;
        best.retain(|(name, delivery), _| {
            !covered
                .get(name)
                .is_some_and(|slots| slots.contains(delivery.key()))
        });
        let added: Vec<_> = best
            .iter()
            .filter(|((key, _), _)| !covered.contains_key(key))
            .map(|(_, (name, _, _))| name)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect();
        let mut result = ReferenceSearchResult {
            dataset_id: None,
            total_quotes,
            named_quotes,
            speakers: target.len(),
            with_reference: target
                .iter()
                .filter(|name| covered.contains_key(*name))
                .count()
                + added.len(),
            references_added: best.len(),
            added,
        };
        if best.is_empty() {
            return Ok(result);
        }
        let dataset_id = Uuid::now_v7();
        let samples: Vec<_> = (0_i64..)
            .zip(best)
            .map(|(position, ((_, delivery), (name, mut sample, _)))| {
                sample.id = Uuid::now_v7();
                sample.dataset_id = dataset_id;
                sample.position = position;
                (name, delivery, sample)
            })
            .collect();
        let speakers = samples
            .iter()
            .map(|(name, delivery, sample)| CharacterReference {
                name: name.clone(),
                delivery: delivery.key(),
                sample: sample.id,
            })
            .collect::<Vec<_>>();
        let rows = samples
            .into_iter()
            .map(|(_, _, sample)| sample)
            .collect::<Vec<_>>();
        let dataset = Dataset {
            id: dataset_id,
            name: format!("{} – character voice references", show.name),
            narrator: None,
            text_source: "ebook".into(),
            options: json!({"character_references": true, "for_book": book.id}),
            sources: json!(sources),
            created_at: now_ms(),
            exported_at: None,
            samples: 0,
            included: 0,
            included_secs: 0.0,
            validation_secs: 0.0,
        };
        self.db
            .insert_character_reference_dataset(&dataset, &rows, series, &speakers)
            .await?;
        result.dataset_id = Some(dataset_id);
        Ok(result)
    }
}

type Candidates = BTreeMap<(String, Delivery), (String, SampleRow, f64)>;

fn scan_recording(
    sections: Vec<(i64, String, Vec<QuoteRow>)>,
    anchors: Vec<SampleRow>,
    transcripts: Vec<(i64, String)>,
    target: &HashSet<String>,
    covered: &HashMap<String, HashSet<String>>,
    cast: &[Character],
    names: &HashMap<Uuid, String>,
) -> Result<Candidates, AppError> {
    let transcripts: HashMap<_, _> = transcripts
        .into_iter()
        .map(|(chapter, text)| serde_json::from_str(&text).map(|words| (chapter, words)))
        .collect::<Result<_, _>>()
        .map_err(|e| invalid(&e.to_string()))?;
    let mut groups = HashMap::<i64, Vec<SampleRow>>::new();
    for anchor in anchors {
        groups.entry(anchor.section).or_default().push(anchor);
    }
    let mut found = Candidates::new();
    for (section, (_, text, rows)) in (0_i64..).zip(sections) {
        let Some(anchors) = groups.get(&section) else {
            continue;
        };
        let saved: HashMap<_, _> = rows.iter().map(|row| (row.start_byte, row)).collect();
        for quote in find_quotes(&text) {
            // A recorded reference needs an explicit tag or a speaker confirmed by a reader.
            // Inferred labels are still used to find which characters speak in the target book.
            let speaker = match saved.get(&(quote.span.start as i64)) {
                Some(row) if row.source == "user" => row
                    .character_id
                    .and_then(|id| names.get(&id))
                    .map(String::as_str),
                _ => tagged_speaker(&text, &quote),
            };
            let Some(name) = speaker else {
                continue;
            };
            let name = canonical(name, cast);
            let line = &text[quote.span];
            let delivery = Delivery::of(line);
            let key = (name.to_lowercase(), delivery);
            if target.contains(&key.0)
                && !covered
                    .get(&key.0)
                    .is_some_and(|slots| slots.contains(delivery.key()))
                && let Some((sample, score)) = find_candidate(line, anchors, &transcripts)
                && found.get(&key).is_none_or(|old| score > old.2)
            {
                found.insert(key, (name.to_string(), sample, score));
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolates_a_quote_inside_a_longer_alignment() {
        let text = "Before the rain let us cross the wide river safely";
        let mut time = 0.0;
        let spoken: Vec<_> = text
            .split_whitespace()
            .map(|word| {
                let word = TimedWord {
                    text: word.into(),
                    start_secs: time,
                    end_secs: time + 0.5,
                    confidence: Some(1.0),
                };
                time += 0.7;
                word
            })
            .collect();
        let anchor = SampleRow {
            id: Uuid::nil(),
            dataset_id: Uuid::nil(),
            position: 0,
            recording_id: Uuid::nil(),
            section: 0,
            chapter: 0,
            file_position: 0,
            start_secs: 0.0,
            end_secs: time,
            text: text.into(),
            heard: text.into(),
            corrected: None,
            differences: json!([]),
            confidence: 1.0,
            rejection: None,
            included: true,
            split: "train".into(),
        };
        let phrase = "let us cross the wide river";
        let cut = isolate(&words(phrase), &anchor, &spoken);
        assert!(
            cut.as_ref()
                .is_some_and(|cut| cut.heard == phrase && cut.start > 2.0 && cut.end < 6.3)
        );
        let mut overlapping = spoken;
        overlapping[2].end_secs = overlapping[3].start_secs + 0.1;
        assert!(isolate(&words(phrase), &anchor, &overlapping).is_none());
    }
}
