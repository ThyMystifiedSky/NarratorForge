use std::collections::BTreeMap;

use nf_core::now_ms;
use serde::Serialize;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::{Db, Result, parse_json, parse_uuid};

#[derive(Debug, Clone, Serialize)]
pub struct Series {
    pub id: Uuid,
    pub name: String,
    pub created_at: i64,
    pub books: i64,
    pub characters: i64,
    pub acronyms: Vec<nf_core::narration::Pronunciation>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Character {
    pub id: Uuid,
    pub series_id: Uuid,
    pub name: String,
    pub aliases: Vec<String>,
    pub description: String,
    /// How this character should sound, for voice design.
    pub voice_description: String,
    pub reference_sample_id: Option<Uuid>,
    pub reference_variants: BTreeMap<String, Uuid>,
    pub created_at: i64,
    pub quotes: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuoteRow {
    pub id: Uuid,
    pub book_id: Uuid,
    pub chapter: i64,
    pub position: i64,
    pub start_byte: i64,
    pub end_byte: i64,
    pub text: String,
    /// `None` means nobody knows.
    pub character_id: Option<Uuid>,
    pub confidence: f64,
    /// `model` or `user`.
    pub source: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct QuoteCounts {
    pub total: i64,
    pub unknown: i64,
    pub corrected: i64,
    pub analyzed_chapters: i64,
}

fn series(row: &SqliteRow) -> Result<Series> {
    let id: String = row.try_get("id")?;
    Ok(Series {
        id: parse_uuid(&id)?,
        name: row.try_get("name")?,
        created_at: row.try_get("created_at")?,
        books: row.try_get("books")?,
        characters: row.try_get("characters")?,
        acronyms: parse_json(row.try_get("acronyms")?)?,
    })
}

fn character(row: &SqliteRow) -> Result<Character> {
    let id: String = row.try_get("id")?;
    let series_id: String = row.try_get("series_id")?;
    let aliases: String = row.try_get("aliases")?;
    let reference: Option<String> = row.try_get("reference_sample_id")?;
    Ok(Character {
        id: parse_uuid(&id)?,
        series_id: parse_uuid(&series_id)?,
        name: row.try_get("name")?,
        aliases: parse_json(&aliases)?,
        description: row.try_get("description")?,
        voice_description: row.try_get("voice_description")?,
        reference_sample_id: reference.as_deref().map(parse_uuid).transpose()?,
        reference_variants: parse_json(&row.try_get::<String, _>("reference_variants")?)?,
        created_at: row.try_get("created_at")?,
        quotes: row.try_get("quotes")?,
    })
}

fn quote(row: &SqliteRow) -> Result<QuoteRow> {
    let id: String = row.try_get("id")?;
    let book_id: String = row.try_get("book_id")?;
    let character: Option<String> = row.try_get("character_id")?;
    Ok(QuoteRow {
        id: parse_uuid(&id)?,
        book_id: parse_uuid(&book_id)?,
        chapter: row.try_get("chapter")?,
        position: row.try_get("position")?,
        start_byte: row.try_get("start_byte")?,
        end_byte: row.try_get("end_byte")?,
        text: row.try_get("text")?,
        character_id: character.as_deref().map(parse_uuid).transpose()?,
        confidence: row.try_get("confidence")?,
        source: row.try_get("source")?,
    })
}

macro_rules! select_series {
    ($tail:literal) => {
        concat!(
            "SELECT s.*, ",
            "(SELECT COUNT(*) FROM books b WHERE b.series_id = s.id) AS books, ",
            "(SELECT COUNT(*) FROM characters c WHERE c.series_id = s.id) AS characters ",
            "FROM series s ",
            $tail
        )
    };
}

macro_rules! select_characters {
    ($tail:literal) => {
        concat!(
            "SELECT c.*, ",
            "(SELECT COUNT(*) FROM quotes q WHERE q.character_id = c.id) AS quotes, ",
            "(SELECT json_group_object(v.delivery, v.sample_id) FROM character_reference_variants v ",
            "JOIN samples s ON s.id = v.sample_id JOIN recordings r ON r.id = s.recording_id ",
            "JOIN books b ON b.id = r.book_id ",
            "WHERE v.character_id = c.id AND b.series_id = c.series_id) AS reference_variants ",
            "FROM characters c ",
            $tail
        )
    };
}

const INSERT_CHARACTER: &str = "INSERT INTO characters (id, series_id, name, aliases, \
    description, voice_description, created_at) VALUES (?, ?, ?, ?, ?, ?, ?) \
    ON CONFLICT DO NOTHING";

fn aliases_json(aliases: &[String]) -> String {
    serde_json::Value::from(aliases.to_vec()).to_string()
}

impl Db {
    /// `false` when a series of that name exists.
    pub async fn create_series(&self, id: Uuid, name: &str) -> Result<bool> {
        let done = sqlx::query(
            "INSERT INTO series (id, name, created_at) VALUES (?, ?, ?) \
             ON CONFLICT (name) DO NOTHING",
        )
        .bind(id.to_string())
        .bind(name)
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn set_series_acronyms(
        &self,
        id: Uuid,
        rules: &[nf_core::narration::Pronunciation],
    ) -> Result<bool> {
        let done = sqlx::query("UPDATE series SET acronyms=? WHERE id=?")
            .bind(serde_json::json!(rules).to_string())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn all_series(&self) -> Result<Vec<Series>> {
        let rows = sqlx::query(select_series!("ORDER BY s.name COLLATE NOCASE"))
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(series).collect()
    }

    pub async fn series(&self, id: Uuid) -> Result<Option<Series>> {
        let row = sqlx::query(select_series!("WHERE s.id = ?"))
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(series).transpose()
    }

    pub async fn series_named(&self, name: &str) -> Result<Option<Series>> {
        let row = sqlx::query(select_series!("WHERE s.name = ?"))
            .bind(name)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(series).transpose()
    }

    /// Deletes a series and its characters. Books stay, and their dialogue loses its speakers.
    pub async fn delete_series(&self, id: Uuid) -> Result<bool> {
        let id = id.to_string();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "UPDATE quotes SET character_id = NULL, confidence = 0, source = 'model' \
             WHERE character_id IN (SELECT id FROM characters WHERE series_id = ?)",
        )
        .bind(id.as_str())
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM analyzed_chapters \
             WHERE book_id IN (SELECT id FROM books WHERE series_id = ?)",
        )
        .bind(id.as_str())
        .execute(&mut *tx)
        .await?;
        let done = sqlx::query("DELETE FROM series WHERE id = ?")
            .bind(id.as_str())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(done.rows_affected() > 0)
    }

    /// Puts a book in a series. Speakers already assigned are carried across by name, so
    /// corrections survive a move. Returns `false` without changing anything when the book
    /// has assigned speakers and would be left without a series.
    pub async fn set_book_series(
        &self,
        book: Uuid,
        series: Option<Uuid>,
        number: Option<f64>,
    ) -> Result<bool> {
        let book = book.to_string();
        let series = series.map(|s| s.to_string());
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let moving = sqlx::query(select_characters!(
            "WHERE c.id IN (SELECT character_id FROM quotes WHERE book_id = ?) \
             AND c.series_id IS NOT ?"
        ))
        .bind(book.as_str())
        .bind(series.as_deref())
        .fetch_all(&mut *tx)
        .await?
        .iter()
        .map(character)
        .collect::<Result<Vec<_>>>()?;
        if !moving.is_empty() && series.is_none() {
            return Ok(false);
        }
        for old in moving {
            sqlx::query(INSERT_CHARACTER)
                .bind(Uuid::now_v7().to_string())
                .bind(series.as_deref())
                .bind(old.name.as_str())
                .bind(aliases_json(&old.aliases))
                .bind(old.description.as_str())
                .bind(old.voice_description.as_str())
                .bind(now_ms())
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "UPDATE quotes SET character_id = (SELECT id FROM characters \
                 WHERE series_id = ? AND name = ? COLLATE NOCASE) \
                 WHERE book_id = ? AND character_id = ?",
            )
            .bind(series.as_deref())
            .bind(old.name.as_str())
            .bind(book.as_str())
            .bind(old.id.to_string())
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("UPDATE books SET series_id = ?, series_number = ? WHERE id = ?")
            .bind(series.as_deref())
            .bind(number)
            .bind(book.as_str())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// `false` when the series already has a character of that name.
    pub async fn insert_character(&self, new: &Character) -> Result<bool> {
        let done = sqlx::query(INSERT_CHARACTER)
            .bind(new.id.to_string())
            .bind(new.series_id.to_string())
            .bind(new.name.as_str())
            .bind(aliases_json(&new.aliases))
            .bind(new.description.as_str())
            .bind(new.voice_description.as_str())
            .bind(new.created_at)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Most talkative first.
    pub async fn characters(&self, series: Uuid) -> Result<Vec<Character>> {
        let rows = sqlx::query(select_characters!(
            "WHERE c.series_id = ? ORDER BY quotes DESC, c.name COLLATE NOCASE"
        ))
        .bind(series.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(character).collect()
    }

    pub async fn character(&self, id: Uuid) -> Result<Option<Character>> {
        let row = sqlx::query(select_characters!("WHERE c.id = ?"))
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(character).transpose()
    }

    /// `false` when another character of the series has that name.
    pub async fn update_character(&self, changed: &Character) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE OR IGNORE characters SET name = ?, aliases = ?, description = ?, \
             voice_description = ? WHERE id = ?",
        )
        .bind(changed.name.as_str())
        .bind(aliases_json(&changed.aliases))
        .bind(changed.description.as_str())
        .bind(changed.voice_description.as_str())
        .bind(changed.id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn set_character_reference(&self, id: Uuid, sample: Option<Uuid>) -> Result<bool> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let done = sqlx::query("UPDATE characters SET reference_sample_id = ? WHERE id = ?")
            .bind(sample.map(|id| id.to_string()))
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        if sample.is_none() {
            sqlx::query("DELETE FROM character_reference_variants WHERE character_id = ?")
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(done.rows_affected() > 0)
    }

    /// Gives `from`'s dialogue to `into`, which also takes `aliases`, then removes `from`.
    pub async fn merge_characters(&self, from: Uuid, into: Uuid, aliases: &[String]) -> Result<()> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query("UPDATE quotes SET character_id = ? WHERE character_id = ?")
            .bind(into.to_string())
            .bind(from.to_string())
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE characters SET aliases = ?,
                reference_sample_id = COALESCE(
                    reference_sample_id, (SELECT reference_sample_id FROM characters WHERE id = ?)
                ) WHERE id = ?",
        )
        .bind(aliases_json(aliases))
        .bind(from.to_string())
        .bind(into.to_string())
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO character_reference_variants (character_id, delivery, sample_id) \
             SELECT ?, delivery, sample_id FROM character_reference_variants WHERE character_id = ? \
             ON CONFLICT (character_id, delivery) DO NOTHING",
        )
        .bind(into.to_string())
        .bind(from.to_string())
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM characters WHERE id = ?")
            .bind(from.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Removes a character; its dialogue becomes unknown and may be analyzed again.
    pub async fn delete_character(&self, id: Uuid) -> Result<bool> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "UPDATE quotes SET character_id = NULL, confidence = 0, source = 'model' \
             WHERE character_id = ?",
        )
        .bind(id.to_string())
        .execute(&mut *tx)
        .await?;
        let done = sqlx::query("DELETE FROM characters WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(done.rows_affected() > 0)
    }

    /// Stores one chapter's analysis. Corrections made by the user are left as they are.
    pub async fn save_chapter_quotes(
        &self,
        book: Uuid,
        chapter: i64,
        model: &str,
        quotes: &[QuoteRow],
    ) -> Result<()> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        for q in quotes {
            sqlx::query(
                "INSERT INTO quotes (id, book_id, chapter, position, start_byte, end_byte, \
                 text, character_id, confidence, source) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'model') \
                 ON CONFLICT (book_id, chapter, position) DO UPDATE SET \
                 character_id = excluded.character_id, confidence = excluded.confidence \
                 WHERE quotes.source = 'model'",
            )
            .bind(q.id.to_string())
            .bind(book.to_string())
            .bind(chapter)
            .bind(q.position)
            .bind(q.start_byte)
            .bind(q.end_byte)
            .bind(q.text.as_str())
            .bind(q.character_id.map(|c| c.to_string()))
            .bind(q.confidence)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query(
            "INSERT OR REPLACE INTO analyzed_chapters (book_id, chapter, model, analyzed_at) \
             VALUES (?, ?, ?, ?)",
        )
        .bind(book.to_string())
        .bind(chapter)
        .bind(model)
        .bind(now_ms())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn analyzed_chapters(&self, book: Uuid) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT chapter FROM analyzed_chapters WHERE book_id = ? ORDER BY chapter",
        )
        .bind(book.to_string())
        .fetch_all(&self.pool)
        .await?)
    }

    /// Makes the next analysis of selected chapters (or the whole book) start over.
    pub async fn forget_analysis(&self, book: Uuid, chapters: Option<&[i64]>) -> Result<()> {
        let book = book.to_string();
        if let Some(chapters) = chapters {
            let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
            for chapter in chapters {
                sqlx::query("DELETE FROM analyzed_chapters WHERE book_id = ? AND chapter = ?")
                    .bind(&book)
                    .bind(chapter)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;
        } else {
            sqlx::query("DELETE FROM analyzed_chapters WHERE book_id = ?")
                .bind(book)
                .execute(&self.pool)
                .await?;
        }
        Ok(())
    }

    /// Dialogue in reading order, optionally only what has no speaker.
    pub async fn quotes(
        &self,
        book: Uuid,
        chapter: Option<i64>,
        unknown_only: bool,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<QuoteRow>> {
        let rows = sqlx::query(
            "SELECT * FROM quotes WHERE book_id = ?1 AND (?2 IS NULL OR chapter = ?2) \
             AND (?3 = 0 OR character_id IS NULL) \
             ORDER BY chapter, position LIMIT ?4 OFFSET ?5",
        )
        .bind(book.to_string())
        .bind(chapter)
        .bind(i64::from(unknown_only))
        .bind(i64::from(limit))
        .bind(i64::from(offset))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(quote).collect()
    }

    pub async fn quote(&self, id: Uuid) -> Result<Option<QuoteRow>> {
        let row = sqlx::query("SELECT * FROM quotes WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(quote).transpose()
    }

    pub async fn quote_counts(&self, book: Uuid) -> Result<QuoteCounts> {
        let row = sqlx::query(
            "SELECT COUNT(*) AS total, \
             COALESCE(SUM(character_id IS NULL), 0) AS unknown, \
             COALESCE(SUM(source = 'user'), 0) AS corrected, \
             (SELECT COUNT(*) FROM analyzed_chapters WHERE book_id = ?1) AS analyzed \
             FROM quotes WHERE book_id = ?1",
        )
        .bind(book.to_string())
        .fetch_one(&self.pool)
        .await?;
        Ok(QuoteCounts {
            total: row.try_get("total")?,
            unknown: row.try_get("unknown")?,
            corrected: row.try_get("corrected")?,
            analyzed_chapters: row.try_get("analyzed")?,
        })
    }

    /// The user's say on who speaks.
    pub async fn correct_quote(&self, id: Uuid, character: Option<Uuid>) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE quotes SET character_id = ?, confidence = 1, source = 'user' WHERE id = ?",
        )
        .bind(character.map(|c| c.to_string()))
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }
}
