use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::error::StoreError;

#[derive(Clone, Debug, Serialize, FromRow)]
pub struct Contracts {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub latest_version: i64,
    pub created_at: DateTime<Utc>,
    pub deleted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct ContractVersions {
    pub id: Uuid,
    pub contract_id: Uuid,
    pub version: i64,
    pub body: String,
    pub body_hash: String,
    pub s3_key: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct ContractDatasets {
    pub contract_id: Uuid,
    pub dataset_id: Uuid,
    pub created_at: DateTime<Utc>,
}

/// A unique violation on insert means the name is taken. Specifically say so
fn name_taken(e: sqlx::Error, name: &str) -> StoreError {
    match StoreError::from(e) {
        StoreError::Conflict(_) => {
            StoreError::conflict(format!("A contract with name `{name}` is already taken"))
        }
        other => other,
    }
}
