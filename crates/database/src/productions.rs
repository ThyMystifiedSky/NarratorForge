use serde::Serialize;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::{Db, NewJob, Result, parse_json, parse_uuid};
use nf_core::JobKind;

#[derive(Debug, Clone, Serialize)]
pub struct Production {
    pub id: Uuid,
    pub title: String,
    pub author: Option<String>,
    pub narrator: String,
    pub settings: serde_json::Value,
    pub render_job: Option<Uuid>,
    pub export_job: Option<Uuid>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Segment {
    pub id: Uuid,
    pub production_id: Uuid,
    pub position: i64,
    pub chapter: i64,
    pub chapter_title: String,
    pub ends_paragraph: bool,
    pub text: String,
    /// The character whose voice reads it; `None` is the narrator.
    pub speaker: Option<String>,
    /// `pending`, `passed`, `needs_review`, `not_checked` or `failed`.
    pub status: String,
    pub audio: Option<String>,
    pub duration_secs: Option<f64>,
    pub heard: Option<String>,
    pub error: Option<String>,
    pub takes_asked: i64,
    /// How a flagged passage was settled: `kept` by a person, or `names` when a check that
    /// knew the book's names heard it correctly.
    pub review_note: Option<String>,
    pub quality_issue: Option<nf_core::verify::QualityIssue>,
    /// The book's wording, when the text was changed.
    pub original_text: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct SegmentCounts {
    pub total: i64,
    pub pending: i64,
    pub passed: i64,
    pub needs_review: i64,
    pub not_checked: i64,
    pub failed: i64,
    pub duration_secs: f64,
    /// Characters still to be generated.
    pub pending_chars: i64,
}

fn production(row: &SqliteRow) -> Result<Production> {
    let id: String = row.try_get("id")?;
    let settings: String = row.try_get("settings")?;
    let render: Option<String> = row.try_get("render_job")?;
    let export: Option<String> = row.try_get("export_job")?;
    Ok(Production {
        id: parse_uuid(&id)?,
        title: row.try_get("title")?,
        author: row.try_get("author")?,
        narrator: row.try_get("narrator")?,
        settings: parse_json(&settings)?,
        render_job: render.as_deref().map(parse_uuid).transpose()?,
        export_job: export.as_deref().map(parse_uuid).transpose()?,
        created_at: row.try_get("created_at")?,
    })
}

fn segment(row: &SqliteRow) -> Result<Segment> {
    let id: String = row.try_get("id")?;
    let production_id: String = row.try_get("production_id")?;
    Ok(Segment {
        id: parse_uuid(&id)?,
        production_id: parse_uuid(&production_id)?,
        position: row.try_get("position")?,
        chapter: row.try_get("chapter")?,
        chapter_title: row.try_get("chapter_title")?,
        ends_paragraph: row.try_get::<i64, _>("ends_paragraph")? != 0,
        text: row.try_get("text")?,
        speaker: row.try_get("speaker")?,
        status: row.try_get("status")?,
        audio: row.try_get("audio")?,
        duration_secs: row.try_get("duration_secs")?,
        heard: row.try_get("heard")?,
        error: row.try_get("error")?,
        takes_asked: row.try_get("takes_asked")?,
        review_note: row.try_get("review_note")?,
        quality_issue: row
            .try_get::<Option<String>, _>("quality_issue")?
            .as_deref()
            .map(parse_json)
            .transpose()?,
        original_text: row.try_get("original_text")?,
    })
}

impl Db {
    pub async fn series_narrator(&self, series: Uuid) -> Result<Option<(Uuid, u32)>> {
        let row = sqlx::query("SELECT run_id, step FROM series_narrators WHERE series_id=?")
            .bind(series.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.map(|r| Ok((parse_uuid(r.try_get("run_id")?)?, r.try_get("step")?)))
            .transpose()
    }

    pub async fn insert_production(
        &self,
        production: &mut Production,
        segments: &[Segment],
        automatic: bool,
        remember: Option<(Uuid, Uuid, u32)>,
    ) -> Result<()> {
        let id = production.id.to_string();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "INSERT INTO productions (id, title, author, narrator, settings, created_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id.as_str())
        .bind(production.title.as_str())
        .bind(production.author.as_deref())
        .bind(production.narrator.as_str())
        .bind(production.settings.to_string())
        .bind(production.created_at)
        .execute(&mut *tx)
        .await?;
        for s in segments {
            sqlx::query(
                "INSERT INTO segments (id, production_id, position, chapter, chapter_title, \
                 ends_paragraph, text, speaker, status, audio, duration_secs, heard, error,
                 takes_asked, review_note, original_text, quality_issue) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(s.id.to_string())
            .bind(id.as_str())
            .bind(s.position)
            .bind(s.chapter)
            .bind(s.chapter_title.as_str())
            .bind(i64::from(s.ends_paragraph))
            .bind(s.text.as_str())
            .bind(s.speaker.as_deref())
            .bind(&s.status)
            .bind(&s.audio)
            .bind(s.duration_secs)
            .bind(&s.heard)
            .bind(&s.error)
            .bind(s.takes_asked)
            .bind(&s.review_note)
            .bind(&s.original_text)
            .bind(
                s.quality_issue
                    .as_ref()
                    .map(|q| serde_json::json!(q).to_string()),
            )
            .execute(&mut *tx)
            .await?;
        }
        if let Some((series, run, step)) = remember {
            sqlx::query("INSERT INTO series_narrators(series_id,run_id,step) VALUES (?,?,?) ON CONFLICT(series_id) DO UPDATE SET run_id=excluded.run_id,step=excluded.step")
                .bind(series.to_string()).bind(run.to_string()).bind(step).execute(&mut *tx).await?;
        }
        if automatic {
            let render = NewJob {
                max_attempts: 2,
                ..NewJob::new(
                    JobKind::ProductionRender,
                    serde_json::json!({"production_id": id, "automatic": true}),
                )
            };
            let render_id = Self::insert_job(&mut tx, render).await?;
            let export = NewJob {
                depends_on: vec![render_id],
                ..NewJob::new(
                    JobKind::ProductionExport,
                    serde_json::json!({"production_id": id, "format": "m4b"}),
                )
            };
            let export_id = Self::insert_job(&mut tx, export).await?;
            sqlx::query("UPDATE productions SET render_job=?, export_job=? WHERE id=?")
                .bind(render_id.to_string())
                .bind(export_id.to_string())
                .bind(&id)
                .execute(&mut *tx)
                .await?;
            production.render_job = Some(render_id);
            production.export_job = Some(export_id);
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn productions(&self) -> Result<Vec<Production>> {
        let rows = sqlx::query("SELECT * FROM productions ORDER BY created_at DESC, id DESC")
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(production).collect()
    }

    pub async fn production(&self, id: Uuid) -> Result<Option<Production>> {
        let row = sqlx::query("SELECT * FROM productions WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(production).transpose()
    }

    pub async fn set_render_job(&self, id: Uuid, job: Uuid) -> Result<()> {
        sqlx::query("UPDATE productions SET render_job = ? WHERE id = ?")
            .bind(job.to_string())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_export_job(&self, id: Uuid, job: Uuid) -> Result<()> {
        sqlx::query("UPDATE productions SET export_job = ? WHERE id = ?")
            .bind(job.to_string())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_production(&self, id: Uuid) -> Result<bool> {
        let changed = sqlx::query("DELETE FROM productions WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    pub async fn segment_counts(&self, production_id: Uuid) -> Result<SegmentCounts> {
        let row = sqlx::query(
            "SELECT COUNT(*) AS total, \
             COUNT(*) FILTER (WHERE status = 'pending') AS pending, \
             COUNT(*) FILTER (WHERE status = 'passed') AS passed, \
             COUNT(*) FILTER (WHERE status = 'needs_review') AS needs_review, \
             COUNT(*) FILTER (WHERE status = 'not_checked') AS not_checked, \
             COUNT(*) FILTER (WHERE status = 'failed') AS failed, \
             TOTAL(duration_secs) AS duration_secs, \
             CAST(TOTAL(CASE WHEN status = 'pending' THEN LENGTH(text) END) AS INTEGER) AS pending_chars \
             FROM segments WHERE production_id = ?",
        )
        .bind(production_id.to_string())
        .fetch_one(&self.pool)
        .await?;
        Ok(SegmentCounts {
            total: row.try_get("total")?,
            pending: row.try_get("pending")?,
            passed: row.try_get("passed")?,
            needs_review: row.try_get("needs_review")?,
            not_checked: row.try_get("not_checked")?,
            failed: row.try_get("failed")?,
            duration_secs: row.try_get("duration_secs")?,
            pending_chars: row.try_get("pending_chars")?,
        })
    }

    /// Segments in reading order. `status` of `None` means all of them.
    pub async fn segments(
        &self,
        production_id: Uuid,
        status: Option<&str>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<Segment>> {
        let rows = sqlx::query(
            "SELECT * FROM segments WHERE production_id = ?1 AND (?2 IS NULL OR status = ?2) \
             ORDER BY position LIMIT ?3 OFFSET ?4",
        )
        .bind(production_id.to_string())
        .bind(status)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(segment).collect()
    }

    /// A short narrator passage for consistent delivery of isolated titles.
    pub async fn narrator_anchor(&self, id: Uuid, pending: bool) -> Result<Option<Segment>> {
        let row = sqlx::query(
            "SELECT * FROM segments WHERE production_id=? AND speaker IS NULL
             AND text <> chapter_title AND length(text) BETWEEN 55 AND 180
             AND ((? AND status='pending') OR (NOT ? AND status='passed'
                 AND audio IS NOT NULL AND duration_secs BETWEEN 3 AND 14))
             ORDER BY position LIMIT 1",
        )
        .bind(id.to_string())
        .bind(pending)
        .bind(pending)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(segment).transpose()
    }

    pub async fn segment(&self, id: Uuid) -> Result<Option<Segment>> {
        let row = sqlx::query("SELECT * FROM segments WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(segment).transpose()
    }

    /// Records the outcome of generating a segment, unless it was changed meanwhile.
    pub async fn finish_segment(&self, segment: &Segment) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE segments SET status = ?, audio = ?, duration_secs = ?, heard = ?, error = ?, \
             quality_issue = ?, review_note = NULL \
             WHERE id = ? AND status = 'pending' AND text = ? AND takes_asked = ?",
        )
        .bind(segment.status.as_str())
        .bind(segment.audio.as_deref())
        .bind(segment.duration_secs)
        .bind(segment.heard.as_deref())
        .bind(segment.error.as_deref())
        .bind(
            segment
                .quality_issue
                .as_ref()
                .map(|q| serde_json::json!(q).to_string()),
        )
        .bind(segment.id.to_string())
        .bind(segment.text.as_str())
        .bind(segment.takes_asked)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    /// Marks a segment to be generated again, optionally with new text. The book's wording
    /// is remembered the first time it changes and forgotten when it is restored.
    pub async fn redo_segment(&self, id: Uuid, text: Option<&str>) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE segments SET status = 'pending', text = COALESCE(?1, text), audio = NULL, \
             duration_secs = NULL, heard = NULL, error = NULL, takes_asked = takes_asked + 1, \
             quality_issue = NULL, review_note = NULL, original_text = CASE \
               WHEN ?1 IS NULL THEN original_text \
               WHEN ?1 = COALESCE(original_text, text) THEN NULL \
               ELSE COALESCE(original_text, text) END \
             WHERE id = ?2",
        )
        .bind(text)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    /// Marks several segments of one production to be generated again with their text
    /// unchanged. Returns the audio files that no longer belong to a passage.
    pub async fn redo_segments(&self, production_id: Uuid, ids: &[Uuid]) -> Result<Vec<String>> {
        // Reads before it writes: a deferred transaction would fail with SQLITE_BUSY_SNAPSHOT
        // if another connection wrote in between.
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let mut discarded = Vec::new();
        for id in ids {
            let audio: Option<Option<String>> =
                sqlx::query_scalar("SELECT audio FROM segments WHERE id = ? AND production_id = ?")
                    .bind(id.to_string())
                    .bind(production_id.to_string())
                    .fetch_optional(&mut *tx)
                    .await?;
            let Some(audio) = audio else { continue };
            sqlx::query(
                "UPDATE segments SET status = 'pending', audio = NULL, duration_secs = NULL, \
                 heard = NULL, error = NULL, takes_asked = takes_asked + 1, quality_issue = NULL, review_note = NULL \
                 WHERE id = ?",
            )
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
            discarded.extend(audio);
        }
        tx.commit().await?;
        Ok(discarded)
    }

    /// Accepts a flagged passage as it is. `false` if it was not waiting for review.
    pub async fn keep_segment(&self, production_id: Uuid, id: Uuid) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE segments SET status = 'passed', quality_issue = NULL, review_note = 'kept' \
             WHERE id = ? AND production_id = ? AND status IN ('needs_review', 'not_checked')",
        )
        .bind(id.to_string())
        .bind(production_id.to_string())
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    /// Settles a flagged passage that a check knowing the book's names heard correctly.
    pub async fn settle_by_names(&self, id: Uuid, heard: &str) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE segments SET status = 'passed', quality_issue = NULL, review_note = 'names', heard = ? \
             WHERE id = ? AND status = 'needs_review'",
        )
        .bind(heard)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    /// Every passage's text, in reading order.
    pub async fn segment_texts(&self, production_id: Uuid) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT text FROM segments WHERE production_id = ? ORDER BY position",
        )
        .bind(production_id.to_string())
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn set_production_settings(
        &self,
        production_id: Uuid,
        settings: &serde_json::Value,
    ) -> Result<()> {
        sqlx::query("UPDATE productions SET settings = ? WHERE id = ?")
            .bind(settings.to_string())
            .bind(production_id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Stores new settings and marks every passage of one speaker (`None`: the narrator) to be
    /// generated again. Returns the audio files that no longer belong to a passage.
    pub async fn redo_speaker(
        &self,
        production_id: Uuid,
        settings: &serde_json::Value,
        speaker: Option<&str>,
    ) -> Result<Vec<String>> {
        let id = production_id.to_string();
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE productions SET settings = ? WHERE id = ?")
            .bind(settings.to_string())
            .bind(id.as_str())
            .execute(&mut *tx)
            .await?;
        let discarded: Vec<String> = sqlx::query_scalar(
            "SELECT audio FROM segments \
             WHERE production_id = ? AND speaker IS ? AND audio IS NOT NULL",
        )
        .bind(id.as_str())
        .bind(speaker)
        .fetch_all(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE segments SET status = 'pending', audio = NULL, duration_secs = NULL, \
             heard = NULL, error = NULL, quality_issue = NULL, takes_asked = takes_asked + 1 \
             WHERE production_id = ? AND speaker IS ?",
        )
        .bind(id.as_str())
        .bind(speaker)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(discarded)
    }

    /// Queues every failed segment again.
    pub async fn retry_failed_segments(&self, production_id: Uuid) -> Result<u64> {
        Ok(sqlx::query(
            "UPDATE segments SET status = 'pending', error = NULL \
             WHERE production_id = ? AND status = 'failed'",
        )
        .bind(production_id.to_string())
        .execute(&self.pool)
        .await?
        .rows_affected())
    }
}
