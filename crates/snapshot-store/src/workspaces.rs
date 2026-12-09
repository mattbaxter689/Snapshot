use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
}

pub async fn get(pool: &PgPool, id: Uuid) -> Result<Option<Workspace>> {
    sqlx::query_as::<_, Workspace>("SELECT id, name, created_at from workspaces WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
        .context("Loading workspace")
}

pub async fn delete(pool: &PgPool, id: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM workspaces WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .context("Deleting workspace")?;

    Ok(())
}
