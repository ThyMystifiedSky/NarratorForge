use nf_core::JobId;
use serde::Serialize;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::{Db, Result, parse_json, parse_uuid};

/// One piece of generated audio and everything needed to reproduce it.
#[derive(Debug, Clone, Serialize)]
pub struct Generation {
    pub id: Uuid,
    pub job_id: JobId,
    pub provider: String,
    pub model_id: String,
    pub model_revision: String,
    pub request: serde_json::Value,
    #[serde(skip)]
    pub audio_path: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_secs: f64,
    pub metrics: serde_json::Value,
    /// See `nf_core::verify::Verification`; absent for generations older than the check.
    pub verification: Option<serde_json::Value>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct GenerationStats {
    pub count: i64,
    pub total_duration_secs: f64,
}

fn from_row(row: &SqliteRow) -> Result<Generation> {
    let id: String = row.try_get("id")?;
    let job_id: String = row.try_get("job_id")?;
    let request: String = row.try_get("request")?;
    let metrics: String = row.try_get("metrics")?;
    let verification: Option<String> = row.try_get("verification")?;
    Ok(Generation {
        id: parse_uuid(&id)?,
        job_id: parse_uuid(&job_id)?,
        provider: row.try_get("provider")?,
        model_id: row.try_get("model_id")?,
        model_revision: row.try_get("model_revision")?,
        request: parse_json(&request)?,
        audio_path: row.try_get("audio_path")?,
        sample_rate: row.try_get("sample_rate")?,
        channels: row.try_get("channels")?,
        duration_secs: row.try_get("duration_secs")?,
        metrics: parse_json(&metrics)?,
        verification: verification.as_deref().map(parse_json).transpose()?,
        created_at: row.try_get("created_at")?,
    })
}

impl Db {
    pub async fn insert_generation(&self, g: &Generation) -> Result<()> {
        sqlx::query(
            "INSERT INTO generations (id, job_id, provider, model_id, model_revision, request, \
             audio_path, sample_rate, channels, duration_secs, metrics, created_at, verification) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(g.id.to_string())
        .bind(g.job_id.to_string())
        .bind(g.provider.as_str())
        .bind(g.model_id.as_str())
        .bind(g.model_revision.as_str())
        .bind(g.request.to_string())
        .bind(g.audio_path.as_str())
        .bind(g.sample_rate)
        .bind(g.channels)
        .bind(g.duration_secs)
        .bind(g.metrics.to_string())
        .bind(g.created_at)
        .bind(g.verification.as_ref().map(ToString::to_string))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn generation(&self, id: Uuid) -> Result<Option<Generation>> {
        let row = sqlx::query("SELECT * FROM generations WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(from_row).transpose()
    }

    pub async fn generation_for_job(&self, job_id: JobId) -> Result<Option<Generation>> {
        let row = sqlx::query("SELECT * FROM generations WHERE job_id = ?")
            .bind(job_id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(from_row).transpose()
    }

    pub async fn recent_generations(&self, limit: u32) -> Result<Vec<Generation>> {
        let rows =
            sqlx::query("SELECT * FROM generations ORDER BY created_at DESC, id DESC LIMIT ?")
                .bind(limit)
                .fetch_all(&self.pool)
                .await?;
        rows.iter().map(from_row).collect()
    }

    pub async fn generation_stats(&self) -> Result<GenerationStats> {
        let row =
            sqlx::query("SELECT COUNT(*) AS n, TOTAL(duration_secs) AS secs FROM generations")
                .fetch_one(&self.pool)
                .await?;
        Ok(GenerationStats {
            count: row.try_get("n")?,
            total_duration_secs: row.try_get("secs")?,
        })
    }
}
