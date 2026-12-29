use serde::Serialize;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::{Db, DbError, Result, parse_json, parse_uuid};

#[derive(Debug, Clone, Serialize)]
pub struct Dataset {
    pub id: Uuid,
    pub name: String,
    /// Whose voice this is. Absent only on datasets built before narrators were recorded.
    pub narrator: Option<String>,
    /// `ebook` or `transcript`.
    pub text_source: String,
    pub options: serde_json::Value,
    pub sources: serde_json::Value,
    pub created_at: i64,
    pub exported_at: Option<i64>,
    pub samples: i64,
    pub included: i64,
    pub included_secs: f64,
    pub validation_secs: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SampleRow {
    pub id: Uuid,
    pub dataset_id: Uuid,
    pub position: i64,
    pub recording_id: Uuid,
    pub section: i64,
    pub chapter: i64,
    pub file_position: i64,
    pub start_secs: f64,
    pub end_secs: f64,
    pub text: String,
    pub heard: String,
    pub corrected: Option<String>,
    pub differences: serde_json::Value,
    pub confidence: f64,
    pub rejection: Option<String>,
    pub included: bool,
    pub split: String,
}

pub struct CharacterReference {
    pub name: String,
    pub delivery: &'static str,
    pub sample: Uuid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleFilter {
    All,
    Included,
    Excluded,
    Validation,
    Training,
}

const DATASETS: &str = "SELECT d.*, \
    (SELECT COUNT(*) FROM samples s WHERE s.dataset_id = d.id) AS samples, \
    (SELECT COUNT(*) FROM samples s WHERE s.dataset_id = d.id AND s.included = 1) AS included, \
    (SELECT TOTAL(end_secs - start_secs) FROM samples s \
       WHERE s.dataset_id = d.id AND s.included = 1) AS included_secs, \
    (SELECT TOTAL(end_secs - start_secs) FROM samples s \
       WHERE s.dataset_id = d.id AND s.included = 1 AND s.split = 'validation') AS validation_secs \
    FROM datasets d";

fn dataset(row: &SqliteRow) -> Result<Dataset> {
    let id: String = row.try_get("id")?;
    let options: String = row.try_get("options")?;
    let sources: String = row.try_get("sources")?;
    Ok(Dataset {
        id: parse_uuid(&id)?,
        name: row.try_get("name")?,
        narrator: row.try_get("narrator")?,
        text_source: row.try_get("text_source")?,
        options: parse_json(&options)?,
        sources: parse_json(&sources)?,
        created_at: row.try_get("created_at")?,
        exported_at: row.try_get("exported_at")?,
        samples: row.try_get("samples")?,
        included: row.try_get("included")?,
        included_secs: row.try_get("included_secs")?,
        validation_secs: row.try_get("validation_secs")?,
    })
}

fn sample(row: &SqliteRow) -> Result<SampleRow> {
    let id: String = row.try_get("id")?;
    let dataset_id: String = row.try_get("dataset_id")?;
    let recording_id: String = row.try_get("recording_id")?;
    let differences: String = row.try_get("differences")?;
    Ok(SampleRow {
        id: parse_uuid(&id)?,
        dataset_id: parse_uuid(&dataset_id)?,
        position: row.try_get("position")?,
        recording_id: parse_uuid(&recording_id)?,
        section: row.try_get("section")?,
        chapter: row.try_get("chapter")?,
        file_position: row.try_get("file_position")?,
        start_secs: row.try_get("start_secs")?,
        end_secs: row.try_get("end_secs")?,
        text: row.try_get("text")?,
        heard: row.try_get("heard")?,
        corrected: row.try_get("corrected")?,
        differences: parse_json(&differences)?,
        confidence: row.try_get("confidence")?,
        rejection: row.try_get("rejection")?,
        included: row.try_get::<i64, _>("included")? != 0,
        split: row.try_get("split")?,
    })
}

impl Db {
    pub async fn save_transcript(
        &self,
        recording_id: Uuid,
        chapter: i64,
        words: &str,
        model_revision: &str,
    ) -> Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO transcripts \
             (recording_id, chapter_position, words, model_revision, created_at) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(recording_id.to_string())
        .bind(chapter)
        .bind(words)
        .bind(model_revision)
        .bind(nf_core::now_ms())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// `(chapter position, words as JSON)` for chapters transcribed with this model revision.
    pub async fn transcripts(
        &self,
        recording_id: Uuid,
        model_revision: &str,
    ) -> Result<Vec<(i64, String)>> {
        let rows = sqlx::query(
            "SELECT chapter_position, words FROM transcripts \
             WHERE recording_id = ? AND model_revision = ? ORDER BY chapter_position",
        )
        .bind(recording_id.to_string())
        .bind(model_revision)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|r| Ok((r.try_get("chapter_position")?, r.try_get("words")?)))
            .collect()
    }

    /// How many chapters of each recording have a transcript.
    pub async fn transcript_counts(&self) -> Result<Vec<(Uuid, i64)>> {
        let rows = sqlx::query(
            "SELECT recording_id, COUNT(*) AS n FROM transcripts GROUP BY recording_id",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|r| {
                let id: String = r.try_get("recording_id")?;
                Ok((parse_uuid(&id)?, r.try_get("n")?))
            })
            .collect()
    }

    /// Stores a dataset with all its samples, or nothing.
    pub async fn insert_dataset(&self, dataset: &Dataset, samples: &[SampleRow]) -> Result<()> {
        self.store_dataset(dataset, samples, None).await
    }

    /// Stores the isolated clips and adds them to the cast in the same transaction.
    pub async fn insert_character_reference_dataset(
        &self,
        dataset: &Dataset,
        samples: &[SampleRow],
        series: Uuid,
        speakers: &[CharacterReference],
    ) -> Result<()> {
        self.store_dataset(dataset, samples, Some((series, speakers)))
            .await
    }

    async fn store_dataset(
        &self,
        dataset: &Dataset,
        samples: &[SampleRow],
        cast: Option<(Uuid, &[CharacterReference])>,
    ) -> Result<()> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "INSERT INTO datasets (id, name, narrator, text_source, options, sources, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(dataset.id.to_string())
        .bind(dataset.name.as_str())
        .bind(dataset.narrator.as_deref())
        .bind(dataset.text_source.as_str())
        .bind(dataset.options.to_string())
        .bind(dataset.sources.to_string())
        .bind(dataset.created_at)
        .execute(&mut *tx)
        .await?;
        for s in samples {
            sqlx::query(
                "INSERT INTO samples (id, dataset_id, position, recording_id, section, chapter, \
                 file_position, start_secs, end_secs, text, heard, differences, confidence, \
                 rejection, included, split) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(s.id.to_string())
            .bind(dataset.id.to_string())
            .bind(s.position)
            .bind(s.recording_id.to_string())
            .bind(s.section)
            .bind(s.chapter)
            .bind(s.file_position)
            .bind(s.start_secs)
            .bind(s.end_secs)
            .bind(s.text.as_str())
            .bind(s.heard.as_str())
            .bind(s.differences.to_string())
            .bind(s.confidence)
            .bind(s.rejection.as_deref())
            .bind(i64::from(s.included))
            .bind(s.split.as_str())
            .execute(&mut *tx)
            .await?;
        }
        if let Some((series, speakers)) = cast {
            for CharacterReference {
                name,
                delivery,
                sample,
            } in speakers
            {
                sqlx::query(
                    "INSERT INTO characters (id, series_id, name, aliases, created_at, reference_sample_id)
                     VALUES (?, ?, ?, '[]', ?, ?) ON CONFLICT (series_id, name COLLATE NOCASE) DO UPDATE SET
                     reference_sample_id = COALESCE(characters.reference_sample_id, excluded.reference_sample_id)",
                )
                .bind(Uuid::now_v7().to_string())
                .bind(series.to_string())
                .bind(name)
                .bind(dataset.created_at)
                .bind(sample.to_string())
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "INSERT INTO character_reference_variants (character_id, delivery, sample_id) \
                     SELECT id, ?, ? FROM characters WHERE series_id = ? AND name = ? COLLATE NOCASE \
                     AND reference_sample_id <> ? ON CONFLICT (character_id, delivery) DO NOTHING",
                )
                .bind(delivery)
                .bind(sample.to_string())
                .bind(series.to_string())
                .bind(name)
                .bind(sample.to_string())
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn reference_anchors(
        &self,
        dataset: Uuid,
        recording: Uuid,
    ) -> Result<Vec<SampleRow>> {
        let rows = sqlx::query(
            "SELECT * FROM samples WHERE dataset_id = ? AND recording_id = ? AND confidence >= 0.92
             AND (included = 1 OR rejection IN ('quoted_training', 'too_short')) ORDER BY position",
        )
        .bind(dataset.to_string())
        .bind(recording.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(sample).collect()
    }

    pub async fn datasets(&self) -> Result<Vec<Dataset>> {
        let query =
            sqlx::AssertSqlSafe(format!("{DATASETS} ORDER BY d.created_at DESC, d.id DESC"));
        let rows = sqlx::query(query).fetch_all(&self.pool).await?;
        rows.iter().map(dataset).collect()
    }

    pub async fn dataset(&self, id: Uuid) -> Result<Option<Dataset>> {
        let query = sqlx::AssertSqlSafe(format!("{DATASETS} WHERE d.id = ?"));
        let row = sqlx::query(query)
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(dataset).transpose()
    }

    /// Samples in reading order, or the least confidently aligned first.
    pub async fn samples(
        &self,
        dataset_id: Uuid,
        filter: SampleFilter,
        weakest_first: bool,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<SampleRow>> {
        let wanted: Option<i64> = match filter {
            SampleFilter::All => None,
            SampleFilter::Included | SampleFilter::Training | SampleFilter::Validation => Some(1),
            SampleFilter::Excluded => Some(0),
        };
        let split = match filter {
            SampleFilter::Training => Some("train"),
            SampleFilter::Validation => Some("validation"),
            _ => None,
        };
        let sql = if weakest_first {
            "SELECT * FROM samples WHERE dataset_id = ? AND (? IS NULL OR included = ?) \
             AND (? IS NULL OR split = ?) ORDER BY confidence, position LIMIT ? OFFSET ?"
        } else {
            "SELECT * FROM samples WHERE dataset_id = ? AND (? IS NULL OR included = ?) \
             AND (? IS NULL OR split = ?) ORDER BY position LIMIT ? OFFSET ?"
        };
        let rows = sqlx::query(sql)
            .bind(dataset_id.to_string())
            .bind(wanted)
            .bind(wanted)
            .bind(split)
            .bind(split)
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(sample).collect()
    }

    /// Samples whose text or correction contains `word`, ignoring case, most confidently
    /// aligned first; only from datasets of `narrator` when given. The match is loose: check
    /// for the whole word afterwards.
    pub async fn samples_mentioning(
        &self,
        word: &str,
        narrator: Option<&str>,
        limit: u32,
    ) -> Result<Vec<SampleRow>> {
        let rows = sqlx::query(
            "SELECT s.* FROM samples s JOIN datasets d ON d.id = s.dataset_id \
             WHERE (?1 IS NULL OR d.narrator = ?1 COLLATE NOCASE) \
             AND (instr(lower(s.text), lower(?2)) > 0 \
                  OR instr(lower(COALESCE(s.corrected, '')), lower(?2)) > 0) \
             ORDER BY s.confidence DESC LIMIT ?3",
        )
        .bind(narrator)
        .bind(word)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(sample).collect()
    }

    /// Earlier numbered books in this series, recorded by the same narrator.
    /// Group overlapping dataset snapshots by recording time before voting.
    pub async fn prior_readings(
        &self,
        book: Uuid,
        narrator: &str,
    ) -> Result<Vec<(Uuid, String, String)>> {
        let recordings: Vec<String> = sqlx::query_scalar(
            "SELECT r.id FROM books b JOIN books earlier ON earlier.series_id=b.series_id
             JOIN recordings r ON r.book_id=earlier.id
             WHERE b.id=? AND earlier.series_number < b.series_number
             AND r.narrator=? COLLATE NOCASE AND trim(r.narrator)<>''
             AND NOT EXISTS (SELECT 1 FROM recording_files f WHERE f.recording_id=r.id
                 AND replace(lower(f.path),char(92),'/') LIKE '%/productions/%/exports/%')
             ORDER BY earlier.series_number DESC, r.id LIMIT 20",
        )
        .bind(book.to_string())
        .bind(narrator)
        .fetch_all(&self.pool)
        .await?;
        let mut samples = Vec::new();
        for recording in recordings {
            let rows = sqlx::query(
                "SELECT s.id, COALESCE(s.corrected,s.text) AS written, s.heard, max(s.confidence)
                 FROM samples s JOIN datasets d ON s.dataset_id=d.id
                 WHERE s.recording_id=? AND s.included=1 AND s.confidence>=0.8
                 AND d.text_source='ebook' AND d.narrator=? COLLATE NOCASE
                 AND length(s.text) <= 400 AND length(s.heard) BETWEEN 1 AND 500
                 GROUP BY s.file_position, round(s.start_secs,1)
                 ORDER BY s.file_position, round(s.start_secs,1) LIMIT 3000",
            )
            .bind(recording)
            .bind(narrator)
            .fetch_all(&self.pool)
            .await?;
            for row in rows {
                samples.push((
                    parse_uuid(row.try_get("id")?)?,
                    row.try_get("written")?,
                    row.try_get("heard")?,
                ));
            }
        }
        Ok(samples)
    }

    pub async fn sample(&self, id: Uuid) -> Result<Option<SampleRow>> {
        let row = sqlx::query("SELECT * FROM samples WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(sample).transpose()
    }

    /// A reviewer's decision. `corrected` of `Some("")` clears an earlier correction.
    pub async fn review_sample(
        &self,
        id: Uuid,
        included: Option<bool>,
        corrected: Option<&str>,
    ) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE samples SET included = COALESCE(?, included), \
             corrected = CASE WHEN ? IS NULL THEN corrected WHEN ? = '' THEN NULL ELSE ? END \
             WHERE id = ?",
        )
        .bind(included.map(i64::from))
        .bind(corrected)
        .bind(corrected)
        .bind(corrected)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    /// Moves a sample's cut and records what the transcript heard inside it. The dataset's
    /// export no longer matches, so it is marked as needing another.
    pub async fn recut_sample(&self, id: Uuid, start: f64, end: f64, heard: &str) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        let changed =
            sqlx::query("UPDATE samples SET start_secs = ?, end_secs = ?, heard = ? WHERE id = ?")
                .bind(start)
                .bind(end)
                .bind(heard)
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?
                .rows_affected();
        sqlx::query(
            "UPDATE datasets SET exported_at = NULL WHERE id = (SELECT dataset_id FROM samples WHERE id = ?)",
        )
        .bind(id.to_string())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(changed > 0)
    }

    pub async fn mark_exported(&self, id: Uuid) -> Result<()> {
        sqlx::query("UPDATE datasets SET exported_at = ? WHERE id = ?")
            .bind(nf_core::now_ms())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_dataset(&self, id: Uuid) -> Result<bool> {
        let changed = sqlx::query("DELETE FROM datasets WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    pub async fn require_dataset(&self, id: Uuid) -> Result<Dataset> {
        self.dataset(id).await?.ok_or(DbError::NotFound(id))
    }
}
