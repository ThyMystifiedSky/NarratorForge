use nf_core::now_ms;
use serde::Serialize;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::{Db, Result, parse_uuid};

#[derive(Debug, Clone, Serialize)]
pub struct Narrator {
    pub id: Uuid,
    pub name: String,
    pub notes: String,
    pub created_at: i64,
}

/// One grant of consent to adapt a model to a narrator's voice.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Consent {
    pub id: Uuid,
    pub narrator_id: Uuid,
    pub granted_by: String,
    /// `YYYY-MM-DD`, as the consent states it.
    pub granted_on: String,
    pub scope: String,
    pub evidence: String,
    pub recorded_at: i64,
    pub withdrawn_at: Option<i64>,
}

/// What a new consent record says.
#[derive(Debug, Clone)]
pub struct NewConsent {
    pub granted_by: String,
    pub granted_on: String,
    pub scope: String,
    pub evidence: String,
}

fn narrator(row: &SqliteRow) -> Result<Narrator> {
    let id: String = row.try_get("id")?;
    Ok(Narrator {
        id: parse_uuid(&id)?,
        name: row.try_get("name")?,
        notes: row.try_get("notes")?,
        created_at: row.try_get("created_at")?,
    })
}

fn consent(row: &SqliteRow) -> Result<Consent> {
    let id: String = row.try_get("id")?;
    let narrator_id: String = row.try_get("narrator_id")?;
    Ok(Consent {
        id: parse_uuid(&id)?,
        narrator_id: parse_uuid(&narrator_id)?,
        granted_by: row.try_get("granted_by")?,
        granted_on: row.try_get("granted_on")?,
        scope: row.try_get("scope")?,
        evidence: row.try_get("evidence")?,
        recorded_at: row.try_get("recorded_at")?,
        withdrawn_at: row.try_get("withdrawn_at")?,
    })
}

impl Db {
    /// `None` when a narrator of that name, in any case, has a profile already.
    pub async fn create_narrator(&self, name: &str, notes: &str) -> Result<Option<Narrator>> {
        let created = Narrator {
            id: Uuid::now_v7(),
            name: name.to_string(),
            notes: notes.to_string(),
            created_at: now_ms(),
        };
        let done = sqlx::query(
            "INSERT INTO narrators (id, name, notes, created_at) VALUES (?, ?, ?, ?) \
             ON CONFLICT (name) DO NOTHING",
        )
        .bind(created.id.to_string())
        .bind(&created.name)
        .bind(&created.notes)
        .bind(created.created_at)
        .execute(&self.pool)
        .await?;
        Ok((done.rows_affected() > 0).then_some(created))
    }

    pub async fn narrators(&self) -> Result<Vec<Narrator>> {
        let rows = sqlx::query("SELECT * FROM narrators ORDER BY name COLLATE NOCASE")
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(narrator).collect()
    }

    pub async fn narrator(&self, id: Uuid) -> Result<Option<Narrator>> {
        let row = sqlx::query("SELECT * FROM narrators WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(narrator).transpose()
    }

    /// The profile for a name as recordings and datasets spell it, ignoring case.
    pub async fn narrator_named(&self, name: &str) -> Result<Option<Narrator>> {
        let row = sqlx::query("SELECT * FROM narrators WHERE name = ? COLLATE NOCASE")
            .bind(name)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(narrator).transpose()
    }

    pub async fn set_narrator_notes(&self, id: Uuid, notes: &str) -> Result<bool> {
        let done = sqlx::query("UPDATE narrators SET notes = ? WHERE id = ?")
            .bind(notes)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Removes the profile and its consent history; recordings and voices keep the name.
    pub async fn delete_narrator(&self, id: Uuid) -> Result<bool> {
        let done = sqlx::query("DELETE FROM narrators WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Every consent record, newest first.
    pub async fn consents(&self, narrator: Uuid) -> Result<Vec<Consent>> {
        let rows = sqlx::query(
            "SELECT * FROM narrator_consents WHERE narrator_id = ? \
             ORDER BY recorded_at DESC, id DESC",
        )
        .bind(narrator.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(consent).collect()
    }

    /// The newest grant that has not been withdrawn.
    pub async fn active_consent(&self, narrator: Uuid) -> Result<Option<Consent>> {
        let row = sqlx::query(
            "SELECT * FROM narrator_consents WHERE narrator_id = ? AND withdrawn_at IS NULL \
             ORDER BY recorded_at DESC, id DESC LIMIT 1",
        )
        .bind(narrator.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(consent).transpose()
    }

    pub async fn record_consent(&self, narrator: Uuid, grant: &NewConsent) -> Result<Consent> {
        let record = Consent {
            id: Uuid::now_v7(),
            narrator_id: narrator,
            granted_by: grant.granted_by.clone(),
            granted_on: grant.granted_on.clone(),
            scope: grant.scope.clone(),
            evidence: grant.evidence.clone(),
            recorded_at: now_ms(),
            withdrawn_at: None,
        };
        sqlx::query(
            "INSERT INTO narrator_consents (id, narrator_id, granted_by, granted_on, scope, \
             evidence, recorded_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(record.id.to_string())
        .bind(narrator.to_string())
        .bind(&record.granted_by)
        .bind(&record.granted_on)
        .bind(&record.scope)
        .bind(&record.evidence)
        .bind(record.recorded_at)
        .execute(&self.pool)
        .await?;
        Ok(record)
    }

    /// Stamps every grant still in force as withdrawn. Returns how many were.
    pub async fn withdraw_consent(&self, narrator: Uuid) -> Result<u64> {
        let done = sqlx::query(
            "UPDATE narrator_consents SET withdrawn_at = ? \
             WHERE narrator_id = ? AND withdrawn_at IS NULL",
        )
        .bind(now_ms())
        .bind(narrator.to_string())
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    /// Which trained voice and checkpoint each series reads with.
    pub async fn series_voices(&self) -> Result<Vec<(Uuid, Uuid, u32)>> {
        let rows = sqlx::query("SELECT series_id, run_id, step FROM series_narrators")
            .fetch_all(&self.pool)
            .await?;
        rows.iter()
            .map(|r| {
                Ok((
                    parse_uuid(r.try_get("series_id")?)?,
                    parse_uuid(r.try_get("run_id")?)?,
                    r.try_get("step")?,
                ))
            })
            .collect()
    }
}
