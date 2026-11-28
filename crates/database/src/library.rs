use serde::Serialize;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::{Db, Result, parse_json, parse_uuid};

#[derive(Debug, Clone, Serialize)]
pub struct Recording {
    pub id: Uuid,
    pub title: String,
    pub author: Option<String>,
    pub narrator: Option<String>,
    pub duration_secs: f64,
    pub size_bytes: i64,
    pub managed: bool,
    pub book_id: Option<Uuid>,
    pub imported_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecordingFile {
    pub position: i64,
    pub path: String,
    pub sha256: String,
    pub size_bytes: i64,
    pub duration_secs: f64,
    pub codec: String,
    pub sample_rate: i64,
    pub channels: i64,
    pub bit_rate: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecordingChapter {
    pub position: i64,
    pub file_position: i64,
    pub title: Option<String>,
    /// Relative to the start of its file.
    pub start_secs: f64,
    pub end_secs: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryBook {
    pub id: Uuid,
    pub title: String,
    pub authors: Vec<String>,
    pub language: Option<String>,
    pub path: String,
    #[serde(skip)]
    pub sha256: String,
    pub size_bytes: i64,
    pub managed: bool,
    pub words: i64,
    pub chapter_count: i64,
    pub imported_at: i64,
    pub series_id: Option<Uuid>,
    /// Place within the series; may be fractional for novellas.
    pub series_number: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BookChapter {
    pub position: i64,
    pub title: Option<String>,
    pub words: i64,
    /// Present only when one chapter is requested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct LibraryStats {
    pub recordings: i64,
    pub total_duration_secs: f64,
    pub books: i64,
}

fn recording(row: &SqliteRow) -> Result<Recording> {
    let id: String = row.try_get("id")?;
    let book_id: Option<String> = row.try_get("book_id")?;
    Ok(Recording {
        id: parse_uuid(&id)?,
        title: row.try_get("title")?,
        author: row.try_get("author")?,
        narrator: row.try_get("narrator")?,
        duration_secs: row.try_get("duration_secs")?,
        size_bytes: row.try_get("size_bytes")?,
        managed: row.try_get::<i64, _>("managed")? != 0,
        book_id: book_id.as_deref().map(parse_uuid).transpose()?,
        imported_at: row.try_get("imported_at")?,
    })
}

fn book(row: &SqliteRow) -> Result<LibraryBook> {
    let id: String = row.try_get("id")?;
    let authors: String = row.try_get("authors")?;
    Ok(LibraryBook {
        id: parse_uuid(&id)?,
        title: row.try_get("title")?,
        authors: parse_json(&authors)?,
        language: row.try_get("language")?,
        path: row.try_get("path")?,
        sha256: row.try_get("sha256")?,
        size_bytes: row.try_get("size_bytes")?,
        managed: row.try_get::<i64, _>("managed")? != 0,
        words: row.try_get("words")?,
        chapter_count: row.try_get("chapter_count")?,
        imported_at: row.try_get("imported_at")?,
        series_id: row
            .try_get::<Option<String>, _>("series_id")?
            .as_deref()
            .map(parse_uuid)
            .transpose()?,
        series_number: row.try_get("series_number")?,
    })
}

const BOOKS: &str = "SELECT b.*, \
    (SELECT COALESCE(SUM(words), 0) FROM book_chapters c WHERE c.book_id = b.id) AS words, \
    (SELECT COUNT(*) FROM book_chapters c WHERE c.book_id = b.id) AS chapter_count FROM books b";

impl Db {
    /// Stores a recording with its files and chapters, or nothing at all.
    pub async fn insert_recording(
        &self,
        recording: &Recording,
        files: &[RecordingFile],
        chapters: &[RecordingChapter],
    ) -> Result<()> {
        let id = recording.id.to_string();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "INSERT INTO recordings (id, title, author, narrator, duration_secs, size_bytes, \
             managed, book_id, imported_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.as_str())
        .bind(recording.title.as_str())
        .bind(recording.author.as_deref())
        .bind(recording.narrator.as_deref())
        .bind(recording.duration_secs)
        .bind(recording.size_bytes)
        .bind(i64::from(recording.managed))
        .bind(recording.book_id.map(|b| b.to_string()))
        .bind(recording.imported_at)
        .execute(&mut *tx)
        .await?;
        for file in files {
            sqlx::query(
                "INSERT INTO recording_files (recording_id, position, path, sha256, size_bytes, \
                 duration_secs, codec, sample_rate, channels, bit_rate) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(id.as_str())
            .bind(file.position)
            .bind(file.path.as_str())
            .bind(file.sha256.as_str())
            .bind(file.size_bytes)
            .bind(file.duration_secs)
            .bind(file.codec.as_str())
            .bind(file.sample_rate)
            .bind(file.channels)
            .bind(file.bit_rate)
            .execute(&mut *tx)
            .await?;
        }
        for chapter in chapters {
            sqlx::query(
                "INSERT INTO recording_chapters (recording_id, position, file_position, title, \
                 start_secs, end_secs) VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(id.as_str())
            .bind(chapter.position)
            .bind(chapter.file_position)
            .bind(chapter.title.as_deref())
            .bind(chapter.start_secs)
            .bind(chapter.end_secs)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn recordings(&self) -> Result<Vec<Recording>> {
        let rows = sqlx::query("SELECT * FROM recordings ORDER BY title COLLATE NOCASE, id")
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(recording).collect()
    }

    pub async fn recording(&self, id: Uuid) -> Result<Option<Recording>> {
        let row = sqlx::query("SELECT * FROM recordings WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(recording).transpose()
    }

    /// The title of the recording that already holds a file with this content.
    pub async fn recording_with_file(&self, sha256: &str) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT r.title FROM recording_files f JOIN recordings r ON r.id = f.recording_id \
             WHERE f.sha256 = ?",
        )
        .bind(sha256)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn recording_files(&self, id: Uuid) -> Result<Vec<RecordingFile>> {
        let rows =
            sqlx::query("SELECT * FROM recording_files WHERE recording_id = ? ORDER BY position")
                .bind(id.to_string())
                .fetch_all(&self.pool)
                .await?;
        rows.iter()
            .map(|r| {
                Ok(RecordingFile {
                    position: r.try_get("position")?,
                    path: r.try_get("path")?,
                    sha256: r.try_get("sha256")?,
                    size_bytes: r.try_get("size_bytes")?,
                    duration_secs: r.try_get("duration_secs")?,
                    codec: r.try_get("codec")?,
                    sample_rate: r.try_get("sample_rate")?,
                    channels: r.try_get("channels")?,
                    bit_rate: r.try_get("bit_rate")?,
                })
            })
            .collect()
    }

    /// How many chapters each recording has.
    pub async fn chapter_counts(&self) -> Result<Vec<(Uuid, i64)>> {
        let rows = sqlx::query(
            "SELECT recording_id, COUNT(*) AS n FROM recording_chapters GROUP BY recording_id",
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

    /// Every audio and ebook file the library already holds.
    pub async fn library_paths(&self) -> Result<Vec<String>> {
        Ok(
            sqlx::query_scalar("SELECT path FROM recording_files UNION SELECT path FROM books")
                .fetch_all(&self.pool)
                .await?,
        )
    }

    pub async fn recording_chapters(&self, id: Uuid) -> Result<Vec<RecordingChapter>> {
        let rows = sqlx::query(
            "SELECT * FROM recording_chapters WHERE recording_id = ? ORDER BY position",
        )
        .bind(id.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|r| {
                Ok(RecordingChapter {
                    position: r.try_get("position")?,
                    file_position: r.try_get("file_position")?,
                    title: r.try_get("title")?,
                    start_secs: r.try_get("start_secs")?,
                    end_secs: r.try_get("end_secs")?,
                })
            })
            .collect()
    }

    pub async fn link_book(&self, recording_id: Uuid, book_id: Option<Uuid>) -> Result<bool> {
        let changed = sqlx::query("UPDATE recordings SET book_id = ? WHERE id = ?")
            .bind(book_id.map(|b| b.to_string()))
            .bind(recording_id.to_string())
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    /// Corrects what the file's tags said. `None` leaves a field, `Some("")` clears it.
    pub async fn set_recording_credits(
        &self,
        id: Uuid,
        narrator: Option<&str>,
        author: Option<&str>,
    ) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE recordings SET \
             narrator = CASE WHEN ? IS NULL THEN narrator ELSE NULLIF(?, '') END, \
             author = CASE WHEN ? IS NULL THEN author ELSE NULLIF(?, '') END \
             WHERE id = ?",
        )
        .bind(narrator)
        .bind(narrator)
        .bind(author)
        .bind(author)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    pub async fn delete_recording(&self, id: Uuid) -> Result<bool> {
        let changed = sqlx::query("DELETE FROM recordings WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    pub async fn insert_book(
        &self,
        book: &LibraryBook,
        chapters: &[(Option<String>, String, i64)],
    ) -> Result<()> {
        let id = book.id.to_string();
        let authors = serde_json::to_string(&book.authors)
            .map_err(|e| crate::DbError::Corrupt(e.to_string()))?;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "INSERT INTO books (id, title, authors, language, path, sha256, size_bytes, managed, \
             imported_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.as_str())
        .bind(book.title.as_str())
        .bind(authors)
        .bind(book.language.as_deref())
        .bind(book.path.as_str())
        .bind(book.sha256.as_str())
        .bind(book.size_bytes)
        .bind(i64::from(book.managed))
        .bind(book.imported_at)
        .execute(&mut *tx)
        .await?;
        for (position, (title, text, words)) in (0_i64..).zip(chapters) {
            sqlx::query(
                "INSERT INTO book_chapters (book_id, position, title, text, words) \
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(id.as_str())
            .bind(position)
            .bind(title.as_deref())
            .bind(text.as_str())
            .bind(*words)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn books(&self) -> Result<Vec<LibraryBook>> {
        let query = sqlx::AssertSqlSafe(format!("{BOOKS} ORDER BY b.title COLLATE NOCASE, b.id"));
        let rows = sqlx::query(query).fetch_all(&self.pool).await?;
        rows.iter().map(book).collect()
    }

    pub async fn book(&self, id: Uuid) -> Result<Option<LibraryBook>> {
        let query = sqlx::AssertSqlSafe(format!("{BOOKS} WHERE b.id = ?"));
        let row = sqlx::query(query)
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(book).transpose()
    }

    pub async fn book_with_hash(&self, sha256: &str) -> Result<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT title FROM books WHERE sha256 = ?")
                .bind(sha256)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn book_chapters(&self, id: Uuid) -> Result<Vec<BookChapter>> {
        let rows = sqlx::query(
            "SELECT position, title, words FROM book_chapters WHERE book_id = ? ORDER BY position",
        )
        .bind(id.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|r| {
                Ok(BookChapter {
                    position: r.try_get("position")?,
                    title: r.try_get("title")?,
                    words: r.try_get("words")?,
                    text: None,
                })
            })
            .collect()
    }

    pub async fn book_chapter(&self, id: Uuid, position: i64) -> Result<Option<BookChapter>> {
        let row = sqlx::query("SELECT * FROM book_chapters WHERE book_id = ? AND position = ?")
            .bind(id.to_string())
            .bind(position)
            .fetch_optional(&self.pool)
            .await?;
        row.map(|r| {
            Ok(BookChapter {
                position: r.try_get("position")?,
                title: r.try_get("title")?,
                words: r.try_get("words")?,
                text: r.try_get("text")?,
            })
        })
        .transpose()
    }

    pub async fn delete_book(&self, id: Uuid) -> Result<bool> {
        let changed = sqlx::query("DELETE FROM books WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    pub async fn library_stats(&self) -> Result<LibraryStats> {
        let row = sqlx::query(
            "SELECT (SELECT COUNT(*) FROM recordings) AS recordings, \
             (SELECT TOTAL(duration_secs) FROM recordings) AS seconds, \
             (SELECT COUNT(*) FROM books) AS books",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(LibraryStats {
            recordings: row.try_get("recordings")?,
            total_duration_secs: row.try_get("seconds")?,
            books: row.try_get("books")?,
        })
    }
}
