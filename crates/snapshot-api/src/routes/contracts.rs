use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use snapshot_core::contract;
use snapshot_store::contracts::{self, Contract, ContractVersion, VersionSummary};
use snapshot_store::storage::Keys;
use uuid::Uuid;

use crate::auth::WorkspaceId;
use crate::error::ApiError;
use crate::state::AppState;

const MAX_NAME_LEN: usize = 200;
const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 200;

#[derive(Deserialize)]
pub struct CreateContract {
    name: String,
    description: Option<String>,
    /// The contract itself, as TOML text.
    body: String,
}

#[derive(Deserialize)]
pub struct UpdateContract {
    body: String,
}

#[derive(Deserialize)]
pub struct VersionQuery {
    version: Option<i32>,
}

#[derive(Deserialize)]
pub struct ListQuery {
    limit: Option<i64>,
    cursor: Option<String>,
}

/// A contract together with one of its versions (the latest unless asked otherwise).
#[derive(Serialize)]
pub struct ContractView {
    #[serde(flatten)]
    contract: Contract,
    version: ContractVersion,
}

#[derive(Serialize)]
pub struct ContractList {
    items: Vec<Contract>,
    next_cursor: Option<String>,
}

#[derive(Serialize)]
pub struct VersionList {
    items: Vec<VersionSummary>,
}

fn validate_name(name: &str) -> Result<&str, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_LEN {
        return Err(ApiError::bad_request(format!(
            "name must be between 1 and {MAX_NAME_LEN} characters"
        )));
    }
    Ok(name)
}

/// 422 with the parser's own message, so the caller sees exactly what is wrong
fn validate_body(body: &str) -> Result<String, ApiError> {
    contract::parse(body).map_err(|e| ApiError::unprocessable(format!("{e:#}")))?;
    Ok(contract::hash(body))
}

/// Best effort: remove an object we wrote when the database step then failed
async fn discard(state: &AppState, key: &object_store::path::Path) {
    if let Err(e) = state.storage.delete(key).await {
        eprintln!("could not clean up {key}: {e:#}")
    }
}

pub async fn create_contract(
    State(state): State<AppState>,
    Extension(WorkspaceId(ws)): Extension<WorkspaceId>,
    Json(req): Json<CreateContract>,
) -> Result<(StatusCode, Json<ContractView>), ApiError> {
    let name = validate_name(&req.name)?;
    let hash = validate_body(&req.body)?;

    let id = Uuid::new_v4();
    let key = Keys::contract(&ws.to_string(), &id.to_string(), 1);
    state
        .storage
        .put(&key, Bytes::from(req.body.clone()))
        .await?;

    let created = contracts::create(
        &state.pg,
        ws,
        id,
        name,
        req.description.as_deref(),
        &req.body,
        &hash,
        &key.to_string(),
    )
    .await;

    match created {
        Ok((contract, version)) => Ok((
            StatusCode::CREATED,
            Json(ContractView { contract, version }),
        )),
        Err(e) => {
            discard(&state, &key).await;
            Err(e.into())
        }
    }
}

pub async fn list_contracts(
    State(state): State<AppState>,
    Extension(WorkspaceId(ws)): Extension<WorkspaceId>,
    Query(q): Query<ListQuery>,
) -> Result<Json<ContractList>, ApiError> {
    let limit = q.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let items = contracts::list(&state.pg, ws, limit, q.cursor.as_deref()).await?;
    let next_cursor = if items.len() as i64 == limit {
        items.last().map(|c| c.name.clone())
    } else {
        None
    };
    Ok(Json(ContractList { items, next_cursor }))
}

pub async fn get_contract(
    State(state): State<AppState>,
    Extension(WorkspaceId(ws)): Extension<WorkspaceId>,
    Path(id): Path<Uuid>,
    Query(q): Query<VersionQuery>,
) -> Result<Json<ContractView>, ApiError> {
    let contract = contracts::get(&state.pg, ws, id).await?;
    let version = contracts::get_version(&state.pg, ws, id, q.version).await?;
    Ok(Json(ContractView { contract, version }))
}

pub async fn list_versions(
    State(state): State<AppState>,
    Extension(WorkspaceId(ws)): Extension<WorkspaceId>,
    Path(id): Path<Uuid>,
) -> Result<Json<VersionList>, ApiError> {
    let items = contracts::list_versions(&state.pg, ws, id).await?;
    Ok(Json(VersionList { items }))
}

/// PUT never edits a version, it appends the next one unless the body changed
pub async fn update_contract(
    State(state): State<AppState>,
    Extension(WorkspaceId(ws)): Extension<WorkspaceId>,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateContract>,
) -> Result<Json<ContractView>, ApiError> {
    let hash = validate_body(&req.body)?;
    let latest = contracts::get_version(&state.pg, ws, id, None).await?;

    if latest.body_hash == hash {
        let contract = contracts::get(&state.pg, ws, id).await?;
        return Ok(Json(ContractView {
            contract,
            version: latest,
        }));
    };

    let next = latest.version + 1;
    let key = Keys::contract(&ws.to_string(), &id.to_string(), next);
    state
        .storage
        .put(&key, Bytes::from(req.body.clone()))
        .await?;

    match contracts::add_version(&state.pg, ws, id, next, &req.body, &hash, &key.to_string()).await
    {
        Ok(version) => {
            let contract = contracts::get(&state.pg, ws, id).await?;
            Ok(Json(ContractView { contract, version }))
        }
        Err(e) => {
            discard(&state, &key).await;
            Err(e.into())
        }
    }
}

pub async fn delete_contract(
    State(state): State<AppState>,
    Extension(WorkspaceId(ws)): Extension<WorkspaceId>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    contracts::soft_delete(&state.pg, ws, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn link_dataset(
    State(state): State<AppState>,
    Extension(WorkspaceId(ws)): Extension<WorkspaceId>,
    Path((id, dataset_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    contracts::link_dataset(&state.pg, ws, id, dataset_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn unlink_dataset(
    State(state): State<AppState>,
    Extension(WorkspaceId(ws)): Extension<WorkspaceId>,
    Path((id, dataset_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    contracts::unlink_dataset(&state.pg, ws, id, dataset_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
