use nf_core::{RuntimeSettings, now_ms};

use crate::{Db, DbError, Result, parse_json};

const RUNTIME_KEY: &str = "runtime";

impl Db {
    pub async fn runtime_settings(&self) -> Result<RuntimeSettings> {
        let value: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
            .bind(RUNTIME_KEY)
            .fetch_optional(&self.pool)
            .await?;
        Ok(value
            .as_deref()
            .map(parse_json)
            .transpose()?
            .unwrap_or_default())
    }

    pub async fn save_runtime_settings(&self, settings: &RuntimeSettings) -> Result<()> {
        let value = serde_json::to_string(settings).map_err(|e| DbError::Corrupt(e.to_string()))?;
        sqlx::query(
            "INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        )
        .bind(RUNTIME_KEY)
        .bind(value)
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
