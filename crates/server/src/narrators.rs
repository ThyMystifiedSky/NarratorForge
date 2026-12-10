//! Narrator profiles: whose voice the library holds, notes on how it should sound, and the
//! recorded consent without which no model is adapted to it.
//!
//! Recordings, datasets, training runs and productions name their narrator as text, so a
//! profile gathers them by name, ignoring case. Training folders are named after the narrator,
//! which is why a profile cannot be renamed.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use nf_core::now_ms;
use nf_database::{Consent, Dataset, Narrator, NewConsent, Recording, TrainingRun};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::api::Body;
use crate::app::{App, AppError, clean_name};
use crate::error::ApiError;

const MAX_NOTES: usize = 5_000;
const MAX_CONSENT_TEXT: usize = 2_000;
const DAY_MS: i64 = 86_400_000;

/// Names compare the way SQLite's `NOCASE` does, so profiles and lists agree.
fn key(name: &str) -> String {
    name.trim().to_ascii_lowercase()
}

/// Days since 1970-01-01 for a valid `YYYY-MM-DD`.
fn day_number(date: &str) -> Option<i64> {
    let mut parts = date.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return None;
    }
    let (year, month, day): (i64, i64, i64) =
        (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if !(1900..=9999).contains(&year) || !(1..=days_in_month).contains(&day) {
        return None;
    }
    // Days from the civil calendar (proleptic Gregorian), counted from 1970-01-01.
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    Some(era * 146_097 + day_of_era - 719_468)
}

#[derive(Debug, Default, Serialize)]
pub struct NarratorSummary {
    pub name: String,
    /// `None` for a narrator the library names who has no profile yet.
    pub profile: Option<Narrator>,
    pub consent: Option<Consent>,
    pub recordings: usize,
    pub recorded_secs: f64,
    pub datasets: usize,
    pub voices: usize,
    pub productions: usize,
}

#[derive(Debug, Serialize)]
pub struct SeriesVoice {
    pub series_id: Uuid,
    pub series: String,
    pub step: u32,
}

#[derive(Debug, Serialize)]
pub struct Voice {
    #[serde(flatten)]
    pub run: TrainingRun,
    /// The newest checkpoint saved, if any.
    pub latest_step: Option<u32>,
    /// Series that read with this voice.
    pub series: Vec<SeriesVoice>,
}

#[derive(Debug, Serialize)]
pub struct ProductionRef {
    pub id: Uuid,
    pub title: String,
    pub created_at: i64,
}

#[derive(Debug, Serialize)]
pub struct NarratorDetail {
    pub profile: Narrator,
    pub consent: Option<Consent>,
    /// Every grant and withdrawal, newest first.
    pub history: Vec<Consent>,
    pub recordings: Vec<Recording>,
    pub datasets: Vec<Dataset>,
    pub voices: Vec<Voice>,
    pub productions: Vec<ProductionRef>,
}

impl App {
    /// Every narrator with a profile or named by a recording, dataset or voice.
    pub async fn narrator_summaries(&self) -> Result<Vec<NarratorSummary>, AppError> {
        let mut found: BTreeMap<String, NarratorSummary> = BTreeMap::new();
        fn entry<'a>(
            found: &'a mut BTreeMap<String, NarratorSummary>,
            name: &str,
        ) -> &'a mut NarratorSummary {
            found.entry(key(name)).or_insert_with(|| NarratorSummary {
                name: name.trim().to_string(),
                ..NarratorSummary::default()
            })
        }
        for profile in self.db.narrators().await? {
            let summary = entry(&mut found, &profile.name);
            summary.name.clone_from(&profile.name);
            summary.consent = self.db.active_consent(profile.id).await?;
            summary.profile = Some(profile);
        }
        for recording in self.db.recordings().await? {
            if let Some(name) = recording
                .narrator
                .as_deref()
                .filter(|n| !n.trim().is_empty())
            {
                let summary = entry(&mut found, name);
                summary.recordings += 1;
                summary.recorded_secs += recording.duration_secs;
            }
        }
        for dataset in self.db.datasets().await? {
            if let Some(name) = dataset.narrator.as_deref().filter(|n| !n.trim().is_empty()) {
                entry(&mut found, name).datasets += 1;
            }
        }
        for run in self.db.training_runs().await? {
            entry(&mut found, &run.narrator).voices += 1;
        }
        // A production's narrator is only a credit ("Synthetic voice" by default), so it adds
        // to a narrator found elsewhere but never lists one by itself.
        for production in self.db.productions().await? {
            if let Some(summary) = found.get_mut(&key(&production.narrator)) {
                summary.productions += 1;
            }
        }
        let mut list: Vec<NarratorSummary> = found.into_values().collect();
        list.sort_by_key(|s| key(&s.name));
        Ok(list)
    }

    pub async fn narrator_detail(&self, id: Uuid) -> Result<Option<NarratorDetail>, AppError> {
        let Some(profile) = self.db.narrator(id).await? else {
            return Ok(None);
        };
        let name = key(&profile.name);
        let same = |other: Option<&str>| other.is_some_and(|o| key(o) == name);
        let recordings = self
            .db
            .recordings()
            .await?
            .into_iter()
            .filter(|r| same(r.narrator.as_deref()))
            .collect();
        let datasets = self
            .db
            .datasets()
            .await?
            .into_iter()
            .filter(|d| same(d.narrator.as_deref()))
            .collect();
        let series = self.db.all_series().await?;
        let series_voices = self.db.series_voices().await?;
        let voices = self
            .db
            .training_runs()
            .await?
            .into_iter()
            .filter(|r| same(Some(&r.narrator)))
            .map(|run| Voice {
                latest_step: self.training_checkpoints(&run).first().map(|c| c.step),
                series: series_voices
                    .iter()
                    .filter(|(_, voice, _)| *voice == run.id)
                    .filter_map(|(id, _, step)| {
                        let named = series.iter().find(|s| s.id == *id)?;
                        Some(SeriesVoice {
                            series_id: *id,
                            series: named.name.clone(),
                            step: *step,
                        })
                    })
                    .collect(),
                run,
            })
            .collect();
        let productions = self
            .db
            .productions()
            .await?
            .into_iter()
            .filter(|p| same(Some(&p.narrator)))
            .map(|p| ProductionRef {
                id: p.id,
                title: p.title,
                created_at: p.created_at,
            })
            .collect();
        Ok(Some(NarratorDetail {
            consent: self.db.active_consent(id).await?,
            history: self.db.consents(id).await?,
            profile,
            recordings,
            datasets,
            voices,
            productions,
        }))
    }

    pub async fn create_narrator(&self, name: &str, notes: &str) -> Result<Narrator, AppError> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err(AppError::Invalid("give the narrator a name".into()));
        }
        let notes = notes_text(notes)?;
        self.db
            .create_narrator(&name, &notes)
            .await?
            .ok_or_else(|| AppError::Invalid(format!("{name} already has a profile")))
    }

    pub async fn set_narrator_notes(&self, id: Uuid, notes: &str) -> Result<bool, AppError> {
        Ok(self.db.set_narrator_notes(id, &notes_text(notes)?).await?)
    }

    /// Refuses once consent has been recorded: the profile is then the record of it.
    pub async fn delete_narrator(&self, id: Uuid) -> Result<bool, AppError> {
        if !self.db.consents(id).await?.is_empty() {
            return Err(AppError::Invalid(
                "this profile holds a consent record, so it is kept; withdraw consent instead"
                    .into(),
            ));
        }
        Ok(self.db.delete_narrator(id).await?)
    }

    pub async fn record_consent(
        &self,
        id: Uuid,
        grant: NewConsent,
    ) -> Result<Option<Consent>, AppError> {
        let invalid = |message: &str| AppError::Invalid(message.into());
        if self.db.narrator(id).await?.is_none() {
            return Ok(None);
        }
        let granted_by = clean_name(&grant.granted_by);
        if granted_by.is_empty() {
            return Err(invalid("say who gave consent"));
        }
        let granted_on = grant.granted_on.trim().to_string();
        let day = day_number(&granted_on)
            .ok_or_else(|| invalid("give the date consent was given as YYYY-MM-DD"))?;
        // A day of slack covers time zones ahead of UTC.
        if day > now_ms().div_euclid(DAY_MS) + 1 {
            return Err(invalid("the consent date is in the future"));
        }
        let scope = consent_text(&grant.scope, "say what was agreed to")?;
        let evidence = consent_text(&grant.evidence, "say where the written consent is kept")?;
        let grant = NewConsent {
            granted_by,
            granted_on,
            scope,
            evidence,
        };
        Ok(Some(self.db.record_consent(id, &grant).await?))
    }

    /// Training adapts a model to a voice, so it needs that narrator's consent on record.
    pub(crate) async fn require_consent(&self, narrator: &str) -> Result<(), AppError> {
        let consent = match self.db.narrator_named(narrator).await? {
            Some(profile) => self.db.active_consent(profile.id).await?,
            None => None,
        };
        consent.map(|_| ()).ok_or_else(|| {
            AppError::Invalid(format!(
                "record {narrator}'s consent to voice adaptation on the Narrators page before \
                 training this voice"
            ))
        })
    }
}

fn notes_text(notes: &str) -> Result<String, AppError> {
    let notes = notes.trim();
    if notes.chars().count() > MAX_NOTES {
        return Err(AppError::Invalid(format!(
            "notes are limited to {MAX_NOTES} characters"
        )));
    }
    Ok(notes.to_string())
}

fn consent_text(text: &str, missing: &str) -> Result<String, AppError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(AppError::Invalid(missing.into()));
    }
    if text.chars().count() > MAX_CONSENT_TEXT {
        return Err(AppError::Invalid(format!(
            "consent details are limited to {MAX_CONSENT_TEXT} characters"
        )));
    }
    Ok(text.to_string())
}

type Shared = State<Arc<App>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewNarrator {
    name: String,
    #[serde(default)]
    notes: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Notes {
    notes: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Grant {
    granted_by: String,
    granted_on: String,
    scope: String,
    evidence: String,
}

pub(crate) async fn list(State(app): Shared) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "narrators": app.narrator_summaries().await? }),
    ))
}

pub(crate) async fn create(
    State(app): Shared,
    Body(request): Body<NewNarrator>,
) -> Result<(StatusCode, Json<Narrator>), ApiError> {
    let created = app.create_narrator(&request.name, &request.notes).await?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub(crate) async fn get(
    State(app): Shared,
    Path(id): Path<Uuid>,
) -> Result<Json<NarratorDetail>, ApiError> {
    app.narrator_detail(id)
        .await?
        .map(Json)
        .ok_or_else(ApiError::not_found)
}

pub(crate) async fn update(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(request): Body<Notes>,
) -> Result<Json<NarratorDetail>, ApiError> {
    if !app.set_narrator_notes(id, &request.notes).await? {
        return Err(ApiError::not_found());
    }
    get(State(app), Path(id)).await
}

pub(crate) async fn delete(
    State(app): Shared,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    if !app.delete_narrator(id).await? {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({ "ok": true })))
}

pub(crate) async fn consent(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(grant): Body<Grant>,
) -> Result<(StatusCode, Json<Consent>), ApiError> {
    let grant = NewConsent {
        granted_by: grant.granted_by,
        granted_on: grant.granted_on,
        scope: grant.scope,
        evidence: grant.evidence,
    };
    let recorded = app
        .record_consent(id, grant)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok((StatusCode::CREATED, Json(recorded)))
}

pub(crate) async fn withdraw(
    State(app): Shared,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    if app.db.narrator(id).await?.is_none() {
        return Err(ApiError::not_found());
    }
    let withdrawn = app.db.withdraw_consent(id).await?;
    Ok(Json(json!({ "withdrawn": withdrawn })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_count_days_from_1970() {
        assert_eq!(day_number("1970-01-01"), Some(0));
        assert_eq!(day_number("2000-03-01"), Some(11_017));
        assert_eq!(day_number("2024-02-29"), Some(19_782));
        assert_eq!(day_number("2023-02-29"), None);
        assert_eq!(day_number("2024-13-01"), None);
        assert_eq!(day_number("2024-1-01"), None);
        assert_eq!(day_number("01/02/2024"), None);
        assert_eq!(day_number("2024-01-01-01"), None);
    }

    #[test]
    fn names_match_ignoring_case_and_edges() {
        assert_eq!(key(" Ana Reyes "), key("ana reyes"));
        assert_ne!(key("Ana Reyes"), key("Ana Reyez"));
    }
}
