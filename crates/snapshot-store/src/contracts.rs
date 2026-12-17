use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{AssertSqlSafe, FromRow, PgPool};
use uuid::Uuid;

use crate::error::{StoreError, StoreResult};

#[derive(Clone, Debug, Serialize, FromRow)]
pub struct Contract {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub latest_version: i32,
    pub created_at: DateTime<Utc>,
    pub deleted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct ContractVersion {
    pub id: Uuid,
    pub contract_id: Uuid,
    pub version: i32,
    pub body: String,
    pub body_hash: String,
    pub s3_key: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct VersionSummary {
    pub version: i32,
    pub body_hash: String,
    pub created_at: DateTime<Utc>,
}

impl Contract {
    pub const COLS: &str =
        "id, workspace_id, name, description, latest_version, created_at, deleted_at";
}

impl ContractVersion {
    pub const COLS: &str = "id, contract_id, version, body, body_hash, s3_key, created_at";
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

/// Create the contract and its version 1 in one transaction
/// `id` is chosen by the caller so the S3 key can be written first
pub async fn create(
    pool: &PgPool,
    workspace: Uuid,
    id: Uuid,
    name: &str,
    description: Option<&str>,
    body: &str,
    body_hash: &str,
    s3_key: &str,
) -> StoreResult<(Contract, ContractVersion)> {
    let mut tx = pool.begin().await?;

    let contract = sqlx::query_as::<_, Contract>(AssertSqlSafe(format!(
        "INSERT INTO contracts (id, workspace_id, name, description, latest_version) \
         VALUES ($1, $2, $3, $4, 1) RETURNING {}",
        Contract::COLS
    )))
    .bind(id)
    .bind(workspace)
    .bind(name)
    .bind(description)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| name_taken(e, name))?;

    let version = sqlx::query_as::<_, ContractVersion>(AssertSqlSafe(format!(
        "INSERT INTO contract_versions (contract_id, version, body, body_hash, s3_key) \
         VALUES ($1, 1, $2, $3, $4) RETURNING {}",
        ContractVersion::COLS
    )))
    .bind(id)
    .bind(body)
    .bind(body_hash)
    .bind(s3_key)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok((contract, version))
}

/// Active contracts ordered by name. `after_name` is the cursor;
pub async fn list(
    pool: &PgPool,
    workspace: Uuid,
    limit: i64,
    after_name: Option<&str>,
) -> StoreResult<Vec<Contract>> {
    Ok(sqlx::query_as::<_, Contract>(AssertSqlSafe(format!(
        "SELECT {} FROM contracts \
         WHERE workspace_id = $1 AND deleted_at IS NULL AND ($2::text IS NULL OR name > $2) \
         ORDER BY name LIMIT $3",
        Contract::COLS
    )))
    .bind(workspace)
    .bind(after_name)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

pub async fn get(pool: &PgPool, workspace: Uuid, id: Uuid) -> StoreResult<Contract> {
    sqlx::query_as::<_, Contract>(AssertSqlSafe(format!(
        "SELECT {} FROM contracts \
                 WHERE id = $1 AND workspace_id = $2 AND deleted_at IS NULL",
        Contract::COLS
    )))
    .bind(id)
    .bind(workspace)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| StoreError::not_found("contract"))
}

/// One version of a contract: the latest when `version` is None
pub async fn get_version(
    pool: &PgPool,
    workspace: Uuid,
    id: Uuid,
    version: Option<i32>,
) -> StoreResult<ContractVersion> {
    sqlx::query_as::<_, ContractVersion>(
        "SELECT v.id, v.contract_id, v.version, v.body, v.body_hash, v.s3_key, v.created_at \
         FROM contract_versions v JOIN contracts c ON c.id = v.contract_id \
         WHERE c.id = $1 AND c.workspace_id = $2 AND c.deleted_at IS NULL \
           AND v.version = COALESCE($3, c.latest_version)",
    )
    .bind(id)
    .bind(workspace)
    .bind(version)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| StoreError::not_found("contract version"))
}

pub async fn list_versions(
    pool: &PgPool,
    workspace: Uuid,
    id: Uuid,
) -> StoreResult<Vec<VersionSummary>> {
    // Checks if missing, deleted, or someone else's
    get(pool, workspace, id).await?;
    Ok(sqlx::query_as::<_, VersionSummary>(
        "
        SELECT version, body_hash, created_at FROM contract_versions \
         WHERE contract_id = $1 ORDER BY version",
    )
    .bind(id)
    .fetch_all(pool)
    .await?)
}

/// Append version `new_version`. It must be exactly latest + 1; otherwise someone else
/// update the contract first and the caller should retry. Versions are never edited
pub async fn add_version(
    pool: &PgPool,
    workspace: Uuid,
    id: Uuid,
    new_version: i32,
    body: &str,
    body_hash: &str,
    s3_key: &str,
) -> StoreResult<ContractVersion> {
    let mut tx = pool.begin().await?;

    let latest: i32 = sqlx::query_scalar(
        "SELECT latest_version FROM contracts \
         WHERE id = $1 and workspace_id = $2 AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(id)
    .bind(workspace)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| StoreError::not_found("contract"))?;

    if new_version != latest + 1 {
        return Err(StoreError::conflict(
            "the contract was modified concurrently; retry the update",
        ));
    }

    let version = sqlx::query_as::<_, ContractVersion>(AssertSqlSafe(format!(
        "INSERT INTO contract_versions (contract_id, version, body, body_hash, s3_key) \
         VALUES ($1, $2, $3, $4, $5) RETURNING {}",
        ContractVersion::COLS
    )))
    .bind(id)
    .bind(new_version)
    .bind(body)
    .bind(body_hash)
    .bind(s3_key)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query("UPDATE contracts SET latest_version = $2 WHERE id = $1")
        .bind(id)
        .bind(new_version)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(version)
}

/// Soft delete; the row stays so past executions keep pointing at a real version
pub async fn soft_delete(pool: &PgPool, workspace: Uuid, id: Uuid) -> StoreResult<()> {
    let done = sqlx::query(
        "UPDATE contracts SET deleted_at = now() \
         WHERE id = $1 AND workspace_id = $2 AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(workspace)
    .execute(pool)
    .await?;
    if done.rows_affected() == 0 {
        return Err(StoreError::not_found("contract"));
    }
    Ok(())
}

/// Link a dataset to a contract. Idempotent
pub async fn link_dataset(
    pool: &PgPool,
    workspace: Uuid,
    contract_id: Uuid,
    dataset_id: Uuid,
) -> StoreResult<()> {
    get(pool, workspace, contract_id).await?;
    let exists: Option<i32> =
        sqlx::query_scalar("SELECT 1 FROM datasets WHERE id = $1 AND workspace_id = $2")
            .bind(dataset_id)
            .bind(workspace)
            .fetch_optional(pool)
            .await?;

    if exists.is_none() {
        return Err(StoreError::not_found("dataset"));
    }
    sqlx::query(
        "INSERT INTO contract_datasets (contract_id, dataset_id) VALUES ($1, $2) \
         ON CONFLICT DO NOTHING",
    )
    .bind(contract_id)
    .bind(dataset_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Unlink a dataset. Idempotent
pub async fn unlink_dataset(
    pool: &PgPool,
    workspace: Uuid,
    contract_id: Uuid,
    dataset_id: Uuid,
) -> StoreResult<()> {
    get(pool, workspace, contract_id).await?;
    sqlx::query("DELETE FROM contract_datasets WHERE contract_id = $1 and dataset_id = $2")
        .bind(contract_id)
        .bind(dataset_id)
        .execute(pool)
        .await?;
    Ok(())
}
