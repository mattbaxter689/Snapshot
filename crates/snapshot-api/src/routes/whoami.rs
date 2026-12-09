use anyhow::Result;
use axum::extract::State;
use axum::{Extension, Json};
use snapshot_store::workspaces::{self, Workspace};

use crate::AppState;
use crate::auth::WorkspaceId;
use crate::error::ApiError;

/// GET /v1/whoami: which workspace does this key belong to? Ensures auth works
pub async fn whoami(
    State(state): State<AppState>,
    Extension(WorkspaceId(id)): Extension<WorkspaceId>,
) -> Result<Json<Workspace>, ApiError> {
    workspaces::get(&state.pg, id)
        .await?
        .map(Json)
        .ok_or_else(ApiError::unauthorized)
}
