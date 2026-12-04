use nf_core::{Job, JobId, JobKind, JobStatus, now_ms};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use crate::{Db, DbError, Result, parse_json, parse_uuid};

#[derive(Debug, Clone)]
pub struct NewJob {
    pub kind: JobKind,
    pub params: serde_json::Value,
    pub priority: i64,
    pub max_attempts: i64,
    pub depends_on: Vec<JobId>,
}

impl NewJob {
    pub fn new(kind: JobKind, params: serde_json::Value) -> Self {
        Self {
            kind,
            params,
            priority: 0,
            max_attempts: 1,
            depends_on: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct JobTransition {
    pub from_status: Option<String>,
    pub to_status: String,
    pub note: Option<String>,
    pub at: i64,
}

/// What a transition writes besides the status itself.
#[derive(Debug, Default)]
pub struct TransitionData<'a> {
    pub result: Option<&'a serde_json::Value>,
    pub error: Option<&'a str>,
    pub message: Option<&'a str>,
}

fn job_from_row(row: &SqliteRow) -> Result<Job> {
    let kind: String = row.try_get("kind")?;
    let status: String = row.try_get("status")?;
    let id: String = row.try_get("id")?;
    let params: String = row.try_get("params")?;
    let result: Option<String> = row.try_get("result")?;
    Ok(Job {
        id: parse_uuid(&id)?,
        kind: kind.parse().map_err(DbError::Corrupt)?,
        status: status.parse().map_err(DbError::Corrupt)?,
        priority: row.try_get("priority")?,
        params: parse_json(&params)?,
        result: result.as_deref().map(parse_json).transpose()?,
        error: row.try_get("error")?,
        progress: row.try_get("progress")?,
        message: row.try_get("message")?,
        attempts: row.try_get("attempts")?,
        max_attempts: row.try_get("max_attempts")?,
        cancel_requested: row.try_get::<i64, _>("cancel_requested")? != 0,
        created_at: row.try_get("created_at")?,
        started_at: row.try_get("started_at")?,
        finished_at: row.try_get("finished_at")?,
    })
}

async fn record(
    conn: &mut SqliteConnection,
    id: JobId,
    from: Option<JobStatus>,
    to: JobStatus,
    note: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO job_transitions (job_id, from_status, to_status, note, at) \
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(from.map(JobStatus::as_str))
    .bind(to.as_str())
    .bind(note)
    .bind(now_ms())
    .execute(conn)
    .await?;
    Ok(())
}

impl Db {
    pub async fn create_job(&self, new: NewJob) -> Result<Job> {
        let mut tx = self.pool.begin().await?;
        let id = Self::insert_job(&mut tx, new).await?;
        tx.commit().await?;
        self.job(id).await
    }

    pub(crate) async fn insert_job(conn: &mut SqliteConnection, new: NewJob) -> Result<JobId> {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO jobs (id, kind, status, priority, params, max_attempts, created_at) \
             VALUES (?, ?, 'queued', ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(new.kind.as_str())
        .bind(new.priority)
        .bind(new.params.to_string())
        .bind(new.max_attempts.max(1))
        .bind(now_ms())
        .execute(&mut *conn)
        .await?;
        for dependency in &new.depends_on {
            sqlx::query("INSERT INTO job_dependencies (job_id, depends_on) VALUES (?, ?)")
                .bind(id.to_string())
                .bind(dependency.to_string())
                .execute(&mut *conn)
                .await?;
        }
        record(conn, id, None, JobStatus::Queued, None).await?;
        Ok(id)
    }

    pub async fn job(&self, id: JobId) -> Result<Job> {
        let row = sqlx::query("SELECT * FROM jobs WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?
            .ok_or(DbError::NotFound(id))?;
        job_from_row(&row)
    }

    pub async fn recent_jobs(&self, limit: u32) -> Result<Vec<Job>> {
        let rows = sqlx::query("SELECT * FROM jobs ORDER BY created_at DESC, id DESC LIMIT ?")
            .bind(limit)
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(job_from_row).collect()
    }

    /// Queued jobs whose dependencies all succeeded, best first.
    pub async fn ready_jobs(&self) -> Result<Vec<Job>> {
        let rows = sqlx::query(
            "SELECT j.* FROM jobs j WHERE j.status = 'queued' AND NOT EXISTS ( \
               SELECT 1 FROM job_dependencies d JOIN jobs p ON p.id = d.depends_on \
               WHERE d.job_id = j.id AND p.status <> 'succeeded') \
             ORDER BY j.priority DESC, j.created_at, j.id LIMIT 64",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(job_from_row).collect()
    }

    /// Queued jobs that can never run because a dependency failed or was cancelled.
    pub async fn blocked_jobs(&self) -> Result<Vec<JobId>> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT j.id FROM jobs j \
             JOIN job_dependencies d ON d.job_id = j.id JOIN jobs p ON p.id = d.depends_on \
             WHERE j.status = 'queued' AND p.status IN ('failed', 'cancelled')",
        )
        .fetch_all(&self.pool)
        .await?;
        ids.iter().map(|id| parse_uuid(id)).collect()
    }

    /// Atomically takes a queued job. `None` means someone else changed it first.
    pub async fn claim_job(&self, id: JobId) -> Result<Option<Job>> {
        // IMMEDIATE takes the write lock up front, so two claimers serialize cleanly.
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let claimed = sqlx::query(
            "UPDATE jobs SET status = 'running', attempts = attempts + 1, started_at = ?, \
             finished_at = NULL, progress = 0, message = NULL, error = NULL \
             WHERE id = ? AND status = 'queued'",
        )
        .bind(now_ms())
        .bind(id.to_string())
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if claimed == 0 {
            return Ok(None);
        }
        record(
            &mut tx,
            id,
            Some(JobStatus::Queued),
            JobStatus::Running,
            None,
        )
        .await?;
        tx.commit().await?;
        Ok(Some(self.job(id).await?))
    }

    /// Moves a job from `from` to `to`, enforcing the state machine against concurrent changes.
    pub async fn transition(
        &self,
        id: JobId,
        from: JobStatus,
        to: JobStatus,
        data: TransitionData<'_>,
    ) -> Result<Job> {
        if !from.can_transition_to(to) {
            return Err(DbError::InvalidTransition { from, to });
        }
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let changed = sqlx::query(
            "UPDATE jobs SET status = ?, result = ?, error = ?, message = ?, finished_at = ?, \
             progress = COALESCE(?, progress), \
             cancel_requested = CASE WHEN ? = 'queued' THEN 0 ELSE cancel_requested END \
             WHERE id = ? AND status = ?",
        )
        .bind(to.as_str())
        .bind(data.result.map(ToString::to_string))
        .bind(data.error)
        .bind(data.message)
        .bind(to.is_terminal().then(now_ms))
        .bind((to == JobStatus::Succeeded).then_some(1.0_f64))
        .bind(to.as_str())
        .bind(id.to_string())
        .bind(from.as_str())
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if changed == 0 {
            drop(tx);
            let current = self.job(id).await?.status;
            return Err(DbError::InvalidTransition { from: current, to });
        }
        record(&mut tx, id, Some(from), to, data.error.or(data.message)).await?;
        tx.commit().await?;
        self.job(id).await
    }

    /// A manual retry grants a fresh attempt budget.
    pub async fn reset_attempts(&self, id: JobId) -> Result<()> {
        sqlx::query("UPDATE jobs SET attempts = 0 WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_progress(
        &self,
        id: JobId,
        progress: f64,
        message: Option<&str>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE jobs SET progress = ?, message = ? WHERE id = ? AND status = 'running'",
        )
        .bind(progress.clamp(0.0, 1.0))
        .bind(message)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Records why a queued job is waiting. Returns true only when the text changed.
    pub async fn set_waiting_message(&self, id: JobId, message: &str) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE jobs SET message = ? \
             WHERE id = ? AND status = 'queued' AND message IS NOT ?",
        )
        .bind(message)
        .bind(id.to_string())
        .bind(message)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    pub async fn request_cancel(&self, id: JobId) -> Result<()> {
        sqlx::query("UPDATE jobs SET cancel_requested = 1 WHERE id = ? AND status = 'running'")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Run once at startup: anything still `running` belonged to a process that died.
    /// Such jobs are never silently re-executed.
    pub async fn recover_interrupted(&self) -> Result<Vec<JobId>> {
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM jobs WHERE status = 'running'")
            .fetch_all(&self.pool)
            .await?;
        let mut recovered = Vec::with_capacity(ids.len());
        for id in ids {
            let id = parse_uuid(&id)?;
            let data = TransitionData {
                error: Some("NarratorForge stopped while this job was running"),
                ..Default::default()
            };
            self.transition(id, JobStatus::Running, JobStatus::Interrupted, data)
                .await?;
            recovered.push(id);
        }
        Ok(recovered)
    }

    pub async fn job_history(&self, id: JobId) -> Result<Vec<JobTransition>> {
        let rows = sqlx::query(
            "SELECT from_status, to_status, note, at FROM job_transitions \
             WHERE job_id = ? ORDER BY seq",
        )
        .bind(id.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|r| {
                Ok(JobTransition {
                    from_status: r.try_get("from_status")?,
                    to_status: r.try_get("to_status")?,
                    note: r.try_get("note")?,
                    at: r.try_get("at")?,
                })
            })
            .collect()
    }

    /// A job of this kind whose parameter `field` is `id` and that has not finished yet.
    pub async fn unfinished_job(
        &self,
        kind: JobKind,
        field: &str,
        id: impl std::fmt::Display,
    ) -> Result<Option<Job>> {
        let kind =
            serde_json::to_value(kind).map_err(|e| crate::DbError::Corrupt(e.to_string()))?;
        let row = sqlx::query(
            "SELECT * FROM jobs WHERE kind = ? AND status IN ('queued', 'running') \
             AND cancel_requested = 0 AND json_extract(params, '$.' || ?) = ? LIMIT 1",
        )
        .bind(kind.as_str().unwrap_or_default().to_string())
        .bind(field)
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(job_from_row).transpose()
    }

    pub async fn count_jobs(&self, status: JobStatus) -> Result<i64> {
        Ok(
            sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE status = ?")
                .bind(status.as_str())
                .fetch_one(&self.pool)
                .await?,
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn db() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("t.db")).await.unwrap();
        (dir, db)
    }

    fn new_job() -> NewJob {
        NewJob::new(JobKind::ModelVerify, json!({}))
    }

    #[tokio::test]
    async fn migrates_into_wal_mode_and_reopens() {
        let (dir, db) = db().await;
        assert_eq!(db.journal_mode().await.unwrap(), "wal");
        let job = db.create_job(new_job()).await.unwrap();
        db.close().await;
        let reopened = Db::open(&dir.path().join("t.db")).await.unwrap();
        assert_eq!(
            reopened.job(job.id).await.unwrap().status,
            JobStatus::Queued
        );
    }

    #[tokio::test]
    async fn a_job_can_only_be_claimed_once() {
        let (_dir, db) = db().await;
        let job = db.create_job(new_job()).await.unwrap();
        let (a, b) = tokio::join!(db.claim_job(job.id), db.claim_job(job.id));
        let winners = [a, b]
            .into_iter()
            .filter(|r| matches!(r, Ok(Some(_))))
            .count();
        assert_eq!(winners, 1);
        assert_eq!(db.job(job.id).await.unwrap().attempts, 1);
    }

    #[tokio::test]
    async fn illegal_and_stale_transitions_are_rejected() {
        let (_dir, db) = db().await;
        let job = db.create_job(new_job()).await.unwrap();
        let illegal = db
            .transition(
                job.id,
                JobStatus::Queued,
                JobStatus::Succeeded,
                Default::default(),
            )
            .await;
        assert!(matches!(illegal, Err(DbError::InvalidTransition { .. })));
        let stale = db
            .transition(
                job.id,
                JobStatus::Running,
                JobStatus::Failed,
                Default::default(),
            )
            .await;
        assert!(matches!(stale, Err(DbError::InvalidTransition { .. })));
    }

    #[tokio::test]
    async fn running_jobs_become_interrupted_after_a_restart() {
        let (_dir, db) = db().await;
        let job = db.create_job(new_job()).await.unwrap();
        db.claim_job(job.id).await.unwrap();
        assert_eq!(db.recover_interrupted().await.unwrap(), vec![job.id]);
        assert_eq!(db.job(job.id).await.unwrap().status, JobStatus::Interrupted);
        assert!(db.ready_jobs().await.unwrap().is_empty());
        let history: Vec<_> = db
            .job_history(job.id)
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.to_status)
            .collect();
        assert_eq!(history, ["queued", "running", "interrupted"]);
    }

    #[tokio::test]
    async fn dependencies_gate_readiness() {
        let (_dir, db) = db().await;
        let first = db.create_job(new_job()).await.unwrap();
        let second = db
            .create_job(NewJob {
                depends_on: vec![first.id],
                ..new_job()
            })
            .await
            .unwrap();
        let ready: Vec<_> = db
            .ready_jobs()
            .await
            .unwrap()
            .into_iter()
            .map(|j| j.id)
            .collect();
        assert_eq!(ready, [first.id]);
        db.claim_job(first.id).await.unwrap();
        db.transition(
            first.id,
            JobStatus::Running,
            JobStatus::Failed,
            Default::default(),
        )
        .await
        .unwrap();
        assert_eq!(db.blocked_jobs().await.unwrap(), vec![second.id]);
    }
}
