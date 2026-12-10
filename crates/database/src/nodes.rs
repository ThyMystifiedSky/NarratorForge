use nf_core::now_ms;
use serde::Serialize;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use crate::{Db, Result, parse_uuid};

/// A computer allowed to lend its GPU. Its token is never stored, only a hash of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GpuNode {
    pub id: Uuid,
    pub name: String,
    pub created_at: i64,
    pub last_seen_at: Option<i64>,
}

fn gpu_node(row: &SqliteRow) -> Result<GpuNode> {
    let id: String = row.try_get("id")?;
    Ok(GpuNode {
        id: parse_uuid(&id)?,
        name: row.try_get("name")?,
        created_at: row.try_get("created_at")?,
        last_seen_at: row.try_get("last_seen_at")?,
    })
}

impl Db {
    /// `None` when a node of that name, in any case, exists already.
    pub async fn create_gpu_node(&self, name: &str, token_sha256: &str) -> Result<Option<GpuNode>> {
        let created = GpuNode {
            id: Uuid::now_v7(),
            name: name.to_string(),
            created_at: now_ms(),
            last_seen_at: None,
        };
        let done = sqlx::query(
            "INSERT INTO gpu_nodes (id, name, token_sha256, created_at) VALUES (?, ?, ?, ?) \
             ON CONFLICT DO NOTHING",
        )
        .bind(created.id.to_string())
        .bind(&created.name)
        .bind(token_sha256)
        .bind(created.created_at)
        .execute(&self.pool)
        .await?;
        Ok((done.rows_affected() > 0).then_some(created))
    }

    pub async fn gpu_nodes(&self) -> Result<Vec<GpuNode>> {
        let rows = sqlx::query("SELECT * FROM gpu_nodes ORDER BY name COLLATE NOCASE")
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(gpu_node).collect()
    }

    pub async fn gpu_node_with_token(&self, token_sha256: &str) -> Result<Option<GpuNode>> {
        let row = sqlx::query("SELECT * FROM gpu_nodes WHERE token_sha256 = ?")
            .bind(token_sha256)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(gpu_node).transpose()
    }

    pub async fn gpu_node_seen(&self, id: Uuid) -> Result<()> {
        sqlx::query("UPDATE gpu_nodes SET last_seen_at = ? WHERE id = ?")
            .bind(now_ms())
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_gpu_node(&self, id: Uuid) -> Result<bool> {
        let done = sqlx::query("DELETE FROM gpu_nodes WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }
}
