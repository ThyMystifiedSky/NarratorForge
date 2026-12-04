use serde::Serialize;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::{Db, Result, parse_json, parse_uuid};

#[derive(Debug, Clone, Serialize)]
pub struct TrainingRun {
    pub id: Uuid,
    pub name: String,
    pub narrator: String,
    pub dataset_id: Uuid,
    pub dataset_name: String,
    pub model_revision: String,
    pub config: serde_json::Value,
    pub job_id: Option<Uuid>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrainingMetric {
    pub split: String,
    pub name: String,
    pub step: i64,
    pub value: f64,
}

fn run(row: &SqliteRow) -> Result<TrainingRun> {
    let id: String = row.try_get("id")?;
    let dataset_id: String = row.try_get("dataset_id")?;
    let config: String = row.try_get("config")?;
    let job_id: Option<String> = row.try_get("job_id")?;
    Ok(TrainingRun {
        id: parse_uuid(&id)?,
        name: row.try_get("name")?,
        narrator: row.try_get("narrator")?,
        dataset_id: parse_uuid(&dataset_id)?,
        dataset_name: row.try_get("dataset_name")?,
        model_revision: row.try_get("model_revision")?,
        config: parse_json(&config)?,
        job_id: job_id.as_deref().map(parse_uuid).transpose()?,
        created_at: row.try_get("created_at")?,
    })
}

impl Db {
    pub async fn checkpoint_guidance(
        &self,
        run: Uuid,
        step: u32,
        steps: u32,
    ) -> Result<Option<f64>> {
        Ok(sqlx::query_scalar("SELECT guidance FROM checkpoint_guidance WHERE run_id=? AND step=? AND inference_steps=?")
            .bind(run.to_string()).bind(step).bind(steps).fetch_optional(&self.pool).await?)
    }

    pub async fn set_checkpoint_guidance(
        &self,
        run: Uuid,
        step: u32,
        steps: u32,
        guidance: Option<f64>,
    ) -> Result<()> {
        if let Some(value) = guidance {
            sqlx::query("INSERT INTO checkpoint_guidance VALUES(?,?,?,?) ON CONFLICT(run_id,step,inference_steps) DO UPDATE SET guidance=excluded.guidance")
                .bind(run.to_string()).bind(step).bind(steps).bind(value).execute(&self.pool).await?;
        } else {
            sqlx::query(
                "DELETE FROM checkpoint_guidance WHERE run_id=? AND step=? AND inference_steps=?",
            )
            .bind(run.to_string())
            .bind(step)
            .bind(steps)
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    pub async fn insert_training_run(&self, run: &TrainingRun) -> Result<()> {
        sqlx::query(
            "INSERT INTO training_runs (id, name, narrator, dataset_id, dataset_name, \
             model_revision, config, job_id, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(run.id.to_string())
        .bind(run.name.as_str())
        .bind(run.narrator.as_str())
        .bind(run.dataset_id.to_string())
        .bind(run.dataset_name.as_str())
        .bind(run.model_revision.as_str())
        .bind(run.config.to_string())
        .bind(run.job_id.map(|j| j.to_string()))
        .bind(run.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn training_runs(&self) -> Result<Vec<TrainingRun>> {
        let rows = sqlx::query("SELECT * FROM training_runs ORDER BY created_at DESC, id DESC")
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(run).collect()
    }

    pub async fn training_run(&self, id: Uuid) -> Result<Option<TrainingRun>> {
        let row = sqlx::query("SELECT * FROM training_runs WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(run).transpose()
    }

    pub async fn set_training_job(&self, id: Uuid, job_id: Uuid) -> Result<()> {
        sqlx::query("UPDATE training_runs SET job_id = ? WHERE id = ?")
            .bind(job_id.to_string())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_training_run(&self, id: Uuid) -> Result<bool> {
        let changed = sqlx::query("DELETE FROM training_runs WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    /// A resumed run repeats some steps, whose values replace the earlier ones.
    pub async fn save_training_metrics(
        &self,
        run_id: Uuid,
        metrics: &[TrainingMetric],
    ) -> Result<()> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        for metric in metrics {
            sqlx::query(
                "INSERT OR REPLACE INTO training_metrics (run_id, split, name, step, value) \
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(run_id.to_string())
            .bind(metric.split.as_str())
            .bind(metric.name.as_str())
            .bind(metric.step)
            .bind(metric.value)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// The loss curves, thinned so that a very long run stays small enough to chart.
    pub async fn training_losses(&self, run_id: Uuid) -> Result<Vec<TrainingMetric>> {
        let rows = sqlx::query(
            "SELECT split, name, step, value FROM training_metrics \
             WHERE run_id = ?1 AND name LIKE 'loss/%' AND (split != 'train' OR step % \
             (SELECT MAX(1, COALESCE(MAX(step), 0) / 500) FROM training_metrics WHERE run_id = ?1) = 0) \
             ORDER BY split, name, step",
        )
        .bind(run_id.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|r| {
                Ok(TrainingMetric {
                    split: r.try_get("split")?,
                    name: r.try_get("name")?,
                    step: r.try_get("step")?,
                    value: r.try_get("value")?,
                })
            })
            .collect()
    }
}
