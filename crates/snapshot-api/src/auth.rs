use anyhow::Result;
use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::Response;
use snapshot_store::api_keys;
use uuid::Uuid;

use crate::error::ApiError;
use crate::state::AppState;

/// Inserted into extensions by `require_key`. Handlers read it
//i with `Extension<WorkspaceId>` and MUST filter every query by it
#[derive(Clone, Copy, Debug)]
pub struct WorkspaceId(pub Uuid);

/// `Authorization: Bearer snk_...` -> workspace, or 401
pub async fn require_key(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .ok_or_else(ApiError::unauthorized)?;

    let workspace = api_keys::authenticate(&state.pg, token)
        .await?
        .ok_or_else(ApiError::unauthorized)?;

    // Attach the workspace id to the requests extensions
    // Saves having to authenticate every request afterwards
    req.extensions_mut().insert(WorkspaceId(workspace));
    Ok(next.run(req).await)
}
