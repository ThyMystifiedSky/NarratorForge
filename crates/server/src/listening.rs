use crate::{App, SpeechInput, api::Body, error::ApiError};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Candidate {
    run: Uuid,
    step: u32,
    #[serde(default)]
    style: String,
    #[serde(default)]
    reference: ReferenceMode,
}
#[derive(Default, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum ReferenceMode {
    #[default]
    None,
    Audio,
    Continuation,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Trial {
    sample: Uuid,
    candidates: [Candidate; 2],
    reference_sample: Option<Uuid>,
    #[serde(default)]
    consent: bool,
}

pub(crate) async fn create(
    State(app): State<Arc<App>>,
    Path(run): Path<Uuid>,
    Body(mut trial): Body<Trial>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let invalid = |msg| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request", msg);
    let owner = app
        .db
        .training_run(run)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let sample = app
        .db
        .sample(trial.sample)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if sample.dataset_id != owner.dataset_id || !sample.included || sample.split != "validation" {
        return Err(invalid(
            "Choose an included validation passage from this run's dataset.",
        ));
    }
    for c in &mut trial.candidates {
        c.style = c.style.trim().to_owned();
    }
    if trial.candidates[0] == trial.candidates[1] {
        return Err(invalid(
            "Choose different checkpoints or delivery descriptions.",
        ));
    }
    if Uuid::now_v7().as_u128() & 1 == 1 {
        trial.candidates.swap(0, 1);
    }
    let reference = if trial
        .candidates
        .iter()
        .any(|c| c.reference != ReferenceMode::None)
    {
        if !trial.consent {
            return Err(invalid(
                "Confirm recording rights and speaker consent to use a reference.",
            ));
        }
        let id = trial
            .reference_sample
            .ok_or_else(|| invalid("Choose a training clip for the reference."))?;
        let clip = app.db.sample(id).await?.ok_or_else(ApiError::not_found)?;
        if clip.dataset_id != owner.dataset_id
            || !clip.included
            || clip.split != "train"
            || (clip.recording_id == sample.recording_id && clip.chapter == sample.chapter)
        {
            return Err(invalid(
                "Choose an included training clip from a different chapter.",
            ));
        }
        let dataset = app
            .db
            .dataset(owner.dataset_id)
            .await?
            .ok_or_else(ApiError::not_found)?;
        let path = crate::datasets::export_dir(&app.config.datasets_dir(), &dataset)
            .join("audio")
            .join(format!("{:06}.flac", clip.position));
        if !path.is_file() {
            return Err(invalid(
                "The reference audio is missing from the dataset export.",
            ));
        }
        Some(nf_core::speech::ReferenceAudio {
            path,
            transcript: Some(clip.corrected.unwrap_or(clip.text)),
            consent_confirmed: true,
        })
    } else {
        None
    };
    let defaults = app.db.runtime_settings().await?;
    let mut jobs = Vec::new();
    for candidate in trial.candidates {
        let other = app
            .db
            .training_run(candidate.run)
            .await?
            .ok_or_else(ApiError::not_found)?;
        if app.db.dataset(other.dataset_id).await?.is_none()
            || app
                .db
                .chapter_in_training(other.dataset_id, sample.recording_id, sample.chapter)
                .await?
        {
            return Err(invalid(
                "Both runs need an available dataset that holds out this chapter.",
            ));
        }
        jobs.push(
            app.prepare_speech(
                SpeechInput {
                    text: sample.corrected.as_ref().unwrap_or(&sample.text).clone(),
                    voice_run: Some(candidate.run),
                    voice_step: Some(candidate.step),
                    seed: Some(1),
                    cfg_value: Some(defaults.default_cfg_value),
                    inference_timesteps: Some(defaults.default_inference_timesteps),
                    voice_description: Some(candidate.style),
                    verify: None,
                    ..Default::default()
                },
                match candidate.reference {
                    ReferenceMode::None => None,
                    ReferenceMode::Audio => reference.clone().map(|mut r| {
                        r.transcript = None;
                        r
                    }),
                    ReferenceMode::Continuation => reference.clone(),
                },
                Some(0),
            )
            .await?,
        );
    }
    let [a, b] = jobs.try_into().expect("two candidates");
    let id = app
        .db
        .create_listening_check(run, sample.id, [a, b])
        .await?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id":id}))))
}

pub(crate) async fn list(
    State(app): State<Arc<App>>,
    Path(run): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let mut checks = Vec::new();
    for check in app.db.listening_checks(run).await? {
        let sample = app
            .db
            .sample(check.sample_id)
            .await?
            .ok_or_else(ApiError::not_found)?;
        let a = app.db.job(check.job_a).await?;
        let b = app.db.job(check.job_b).await?;
        let text = a.params["request"]["text"].as_str().unwrap_or_default();
        let takes = [&a, &b].map(|job| {
            let request = &job.params["request"];
            let answer = check.choice.as_ref().map(|_| {
                let reference = &request["reference"];
                let mode = if reference.is_null() {
                    "none"
                } else if reference["transcript"].is_null() {
                    "audio"
                } else {
                    "continuation"
                };
                json!({
                    "voice": request["voice"]["name"], "step": request["voice"]["step"],
                    "style": request["voice_description"], "reference": mode
                })
            });
            let result = job.result.as_ref();
            json!({
                "status": job.status, "error": job.error, "answer": answer,
                "generation": result.map(|r| &r["generation_id"]),
                "seconds": result.map(|r| &r["duration_secs"]),
                "verification": result.map(|r| &r["verification"])
            })
        });
        checks.push(json!({
            "id": check.id, "sample": sample.id, "text": text,
            "original_words": nf_core::verify::compare(text, &sample.heard),
            "seconds": sample.end_secs - sample.start_secs,
            "choice": check.choice, "takes": takes
        }));
    }
    Ok(Json(json!({"checks":checks})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Vote {
    choice: String,
}

pub(crate) async fn vote(
    State(app): State<Arc<App>>,
    Path(id): Path<Uuid>,
    Body(vote): Body<Vote>,
) -> Result<StatusCode, ApiError> {
    if !matches!(vote.choice.as_str(), "A" | "B" | "tie") {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_request",
            "Choose A, B, or tie.",
        ));
    }
    if !app.db.vote_listening_check(id, &vote.choice).await? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "invalid_state",
            "Both takes must finish and the check must be unjudged.",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}
