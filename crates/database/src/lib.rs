//! SQLite persistence. Rust is the only writer of this database; workers never open it.

mod characters;
mod datasets;
mod generations;
mod jobs;
mod library;
mod listening;
mod narrators;
mod nodes;
mod productions;
mod settings;
mod training;
mod word_checks;

use std::path::Path;
use std::time::Duration;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

pub use characters::{Character, QuoteCounts, QuoteRow, Series};
pub use datasets::{CharacterReference, Dataset, SampleFilter, SampleRow};
pub use generations::{Generation, GenerationStats};
pub use jobs::{JobTransition, NewJob, TransitionData};
pub use library::{
    BookChapter, LibraryBook, LibraryStats, Recording, RecordingChapter, RecordingFile,
};
pub use narrators::{Consent, Narrator, NewConsent};
pub use nodes::GpuNode;
pub use productions::{Production, Segment, SegmentCounts};
pub use training::{TrainingMetric, TrainingRun};
pub use word_checks::{WordCheck, WordHearing};

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error(transparent)]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("stored data is invalid: {0}")]
    Corrupt(String),
    #[error("job {0} not found")]
    NotFound(uuid::Uuid),
    #[error("job cannot move from {from} to {to}")]
    InvalidTransition {
        from: nf_core::JobStatus,
        to: nf_core::JobStatus,
    },
}

pub type Result<T> = std::result::Result<T, DbError>;

#[derive(Debug, Clone)]
pub struct Db {
    pool: SqlitePool,
}

impl Db {
    pub async fn open(path: &Path) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(10));
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .connect_with(options)
            .await?;
        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }

    pub async fn journal_mode(&self) -> Result<String> {
        Ok(sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&self.pool)
            .await?)
    }
}

fn parse_uuid(text: &str) -> Result<uuid::Uuid> {
    text.parse()
        .map_err(|_| DbError::Corrupt(format!("bad uuid {text:?}")))
}

fn parse_json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|e| DbError::Corrupt(e.to_string()))
}
