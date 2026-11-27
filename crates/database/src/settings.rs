use nf_core::{RuntimeSettings, now_ms};

use crate::{Db, DbError, Result, parse_json};

const RUNTIME_KEY: &str = "runtime";
const ROOTS_KEY: &str = "library_roots";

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
        self.save_setting(RUNTIME_KEY, &value).await
    }

    /// Library folders chosen in the app.
    pub async fn added_library_roots(&self) -> Result<Vec<String>> {
        let value: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
            .bind(ROOTS_KEY)
            .fetch_optional(&self.pool)
            .await?;
        Ok(value
            .as_deref()
            .map(parse_json)
            .transpose()?
            .unwrap_or_default())
    }

    pub async fn save_added_library_roots(&self, roots: &[String]) -> Result<()> {
        let value = serde_json::to_string(roots).map_err(|e| DbError::Corrupt(e.to_string()))?;
        self.save_setting(ROOTS_KEY, &value).await
    }

    async fn save_setting(&self, key: &str, value: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO settings (key, value, updated_at) VALUES (?, ?, ?) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        )
        .bind(key)
        .bind(value)
        .bind(now_ms())
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
