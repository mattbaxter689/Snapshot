use axum::{Json, extract::State, http::StatusCode};
use serde_json::{Value, json};
use snapshot_store::pg;

use crate::state::AppState;

/// GET /v1/health: making sure process is up
pub async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

/// GET /v1/ready: Postgres and S3 both answer. Otherwise, 503
pub async fn ready(State(state): State<AppState>) -> (StatusCode, Json<Value>) {
    let postgres = pg::ping(&state.pg).await.is_ok();
    let s3 = state.storage.ping().await.is_ok();
    let status = if postgres && s3 {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(json!({ "postgres": postgres, "s3": s3})))
}
