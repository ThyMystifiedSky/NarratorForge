use crate::{Db, NewJob, Result, parse_uuid};
use serde::Serialize;
use sqlx::Row;
use uuid::Uuid;

#[derive(Serialize)]
pub struct ListeningCheck {
    pub id: Uuid,
    pub sample_id: Uuid,
    pub job_a: Uuid,
    pub job_b: Uuid,
    pub choice: Option<String>,
}

impl Db {
    pub async fn chapter_in_training(
        &self,
        dataset: Uuid,
        recording: Uuid,
        chapter: i64,
    ) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM samples WHERE dataset_id=? AND recording_id=? AND chapter=? AND split='train' AND included=1)")
            .bind(dataset.to_string()).bind(recording.to_string()).bind(chapter).fetch_one(&self.pool).await?)
    }

    pub async fn create_listening_check(
        &self,
        run: Uuid,
        sample: Uuid,
        jobs: [NewJob; 2],
    ) -> Result<Uuid> {
        let mut tx = self.pool.begin().await?;
        let [a, b] = jobs;
        let a = Self::insert_job(&mut tx, a).await?;
        let b = Self::insert_job(&mut tx, b).await?;
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO listening_checks(id,run_id,sample_id,job_a,job_b) VALUES (?,?,?,?,?)",
        )
        .bind(id.to_string())
        .bind(run.to_string())
        .bind(sample.to_string())
        .bind(a.to_string())
        .bind(b.to_string())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    pub async fn listening_checks(&self, run: Uuid) -> Result<Vec<ListeningCheck>> {
        let rows = sqlx::query("SELECT * FROM listening_checks WHERE run_id=? ORDER BY id DESC")
            .bind(run.to_string())
            .fetch_all(&self.pool)
            .await?;
        rows.iter()
            .map(|r| {
                Ok(ListeningCheck {
                    id: parse_uuid(r.get("id"))?,
                    sample_id: parse_uuid(r.get("sample_id"))?,
                    job_a: parse_uuid(r.get("job_a"))?,
                    job_b: parse_uuid(r.get("job_b"))?,
                    choice: r.get("choice"),
                })
            })
            .collect()
    }

    pub async fn vote_listening_check(&self, id: Uuid, choice: &str) -> Result<bool> {
        Ok(sqlx::query(
            "UPDATE listening_checks SET choice=? WHERE id=? AND choice IS NULL AND
            (SELECT status FROM jobs WHERE id=job_a)='succeeded' AND
            (SELECT status FROM jobs WHERE id=job_b)='succeeded'",
        )
        .bind(choice)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?
        .rows_affected()
            == 1)
    }
}
