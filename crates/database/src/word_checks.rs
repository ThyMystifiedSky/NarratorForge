//! Words a person listens for across a production, and what was heard where each is said.

use nf_core::hearing::Occurrence;
use nf_core::now_ms;
use serde::Serialize;
use sqlx::Row;
use uuid::Uuid;

use crate::{Db, Result, parse_json, parse_uuid};

#[derive(Debug, Clone, Serialize)]
pub struct WordCheck {
    pub word: String,
    /// Reading keys (see `nf_core::hearing::reading_key`) that sound right.
    pub accepted: Vec<String>,
    pub created_at: i64,
}

/// What was heard in one take of one passage.
#[derive(Debug, Clone, Serialize)]
pub struct WordHearing {
    pub segment_id: Uuid,
    pub takes_asked: i64,
    pub occurrences: Vec<Occurrence>,
    /// `right` or `wrong` when a person judged this take.
    pub verdict: Option<String>,
}

impl Db {
    pub async fn word_checks(&self, production: Uuid) -> Result<Vec<WordCheck>> {
        let rows = sqlx::query(
            "SELECT word, accepted, created_at FROM word_checks WHERE production_id = ? \
             ORDER BY created_at",
        )
        .bind(production.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let accepted: String = row.try_get("accepted")?;
                Ok(WordCheck {
                    word: row.try_get("word")?,
                    accepted: parse_json(&accepted)?,
                    created_at: row.try_get("created_at")?,
                })
            })
            .collect()
    }

    pub async fn word_check(&self, production: Uuid, word: &str) -> Result<Option<WordCheck>> {
        Ok(self
            .word_checks(production)
            .await?
            .into_iter()
            .find(|c| c.word.to_lowercase() == word.to_lowercase()))
    }

    /// Adds the check if it is new; `accepted` replaces the readings counted right when given.
    pub async fn save_word_check(
        &self,
        production: Uuid,
        word: &str,
        accepted: &[String],
        replace: bool,
    ) -> Result<()> {
        let accepted = serde_json::to_string(accepted).unwrap_or_else(|_| "[]".into());
        let query = if replace {
            "INSERT INTO word_checks (production_id, word, accepted, created_at) \
             VALUES (?, ?, ?, ?) \
             ON CONFLICT (production_id, word) DO UPDATE SET accepted = excluded.accepted"
        } else {
            "INSERT INTO word_checks (production_id, word, accepted, created_at) \
             VALUES (?, ?, ?, ?) ON CONFLICT (production_id, word) DO NOTHING"
        };
        sqlx::query(query)
            .bind(production.to_string())
            .bind(word)
            .bind(accepted)
            .bind(now_ms())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Forgets the check and everything heard for it. `false` if there was no such check.
    pub async fn delete_word_check(&self, production: Uuid, word: &str) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "DELETE FROM word_hearings WHERE word = ?1 AND segment_id IN \
             (SELECT id FROM segments WHERE production_id = ?2)",
        )
        .bind(word)
        .bind(production.to_string())
        .execute(&mut *tx)
        .await?;
        let removed = sqlx::query("DELETE FROM word_checks WHERE production_id = ? AND word = ?")
            .bind(production.to_string())
            .bind(word)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
        Ok(removed > 0)
    }

    /// Everything heard for `word` in one production, current takes or not.
    pub async fn word_hearings(&self, production: Uuid, word: &str) -> Result<Vec<WordHearing>> {
        let rows = sqlx::query(
            "SELECT h.segment_id, h.takes_asked, h.occurrences, h.verdict \
             FROM word_hearings h JOIN segments s ON s.id = h.segment_id \
             WHERE s.production_id = ? AND h.word = ?",
        )
        .bind(production.to_string())
        .bind(word)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let id: String = row.try_get("segment_id")?;
                let occurrences: String = row.try_get("occurrences")?;
                Ok(WordHearing {
                    segment_id: parse_uuid(&id)?,
                    takes_asked: row.try_get("takes_asked")?,
                    occurrences: parse_json(&occurrences)?,
                    verdict: row.try_get("verdict")?,
                })
            })
            .collect()
    }

    /// Stores what was heard in one take. A person's verdict survives only for the same take.
    pub async fn save_word_hearing(
        &self,
        segment: Uuid,
        word: &str,
        takes_asked: i64,
        occurrences: &[Occurrence],
    ) -> Result<()> {
        let occurrences = serde_json::to_string(occurrences).unwrap_or_else(|_| "[]".into());
        sqlx::query(
            "INSERT INTO word_hearings (segment_id, word, takes_asked, occurrences) \
             VALUES (?, ?, ?, ?) \
             ON CONFLICT (segment_id, word) DO UPDATE SET occurrences = excluded.occurrences, \
               verdict = CASE WHEN takes_asked = excluded.takes_asked THEN verdict END, \
               takes_asked = excluded.takes_asked",
        )
        .bind(segment.to_string())
        .bind(word)
        .bind(takes_asked)
        .bind(occurrences)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Records a person's verdict on the take that was heard. `false` when that take is not
    /// the one stored, for example because a new take replaced it.
    pub async fn set_word_verdict(
        &self,
        segment: Uuid,
        word: &str,
        takes_asked: i64,
        verdict: Option<&str>,
    ) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE word_hearings SET verdict = ? \
             WHERE segment_id = ? AND word = ? AND takes_asked = ?",
        )
        .bind(verdict)
        .bind(segment.to_string())
        .bind(word)
        .bind(takes_asked)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed > 0)
    }
}
