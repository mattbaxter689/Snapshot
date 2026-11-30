use std::net::SocketAddr;

use anyhow::{Context, Result};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::db::{Db, FeatureSetSummary, RunDetail, StoredResult};

/// All routes are read-only. The `Db` (a cloneable connection pool) is shared state.
pub fn router(db: Db) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/feature-sets", get(list_feature_sets))
        .route("/status", get(status_all))
        .route("/feature-sets/{feature_set}/status", get(status))
        .route("/feature-sets/{feature_set}/history", get(history))
        .route("/runs/{id}", get(get_run))
        .with_state(db)
}

pub async fn serve(db: Db, addr: SocketAddr) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("Binding {addr}"))?;
    println!("Listening on http://{}", listener.local_addr()?);

    axum::serve(listener, router(db))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("Serving HTTP")
}

/// Resolves on Ctrl-C (SIGINT) or, on Unix, SIGTERM (`kill`, `docker stop`, systemd).
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut sigterm) => {
                sigterm.recv().await;
            }
            // If the handler can't be installed, never fire (don't shut down instantly).
            Err(_) => std::future::pending::<()>().await,
        }
    };

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    println!("Shutting down...");
}

// errors below here
struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: message.into(),
        }
    }
}

/// Any anyhow-compatible error (including sqlx errors) becomes a 500.
/// The details go to stderr, not to the client.
impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(err: E) -> Self {
        let err: anyhow::Error = err.into();
        eprintln!("API error: {err:#}");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: "internal error".to_string(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

// handlers
async fn health() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok"}))
}

async fn list_feature_sets(State(db): State<Db>) -> Result<Json<Vec<FeatureSetSummary>>, ApiError> {
    Ok(Json(db.feature_sets().await?))
}

/// GET /status: latest state of every feature in every feature set
async fn status_all(State(db): State<Db>) -> Result<Json<Vec<StoredResult>>, ApiError> {
    Ok(Json(db.latest(None).await?))
}

#[derive(Deserialize)]
struct StatusParams {
    /// ISO 8601 timestamp, e.g. 2026-11-29T12:00:00Z
    as_of: Option<String>,
}

/// GET /feature-sets/{feature_set}/status[?as_of=...]
async fn status(
    State(db): State<Db>,
    Path(feature_set): Path<String>,
    Query(params): Query<StatusParams>,
) -> Result<Json<Vec<StoredResult>>, ApiError> {
    let rows = match params.as_of {
        Some(ts) => db.as_of(&feature_set, &ts).await?,
        None => db.latest(Some(&feature_set)).await?,
    };
    if rows.is_empty() {
        return Err(ApiError::not_found(format!(
            "no stored results for feature set `{feature_set}`"
        )));
    }
    Ok(Json(rows))
}

#[derive(Deserialize)]
struct HistoryParams {
    feature: Option<String>,
    limit: Option<i64>,
}

/// GET /feature-sets/{feature_set}/history[?feature=...&limit=...]
async fn history(
    State(db): State<Db>,
    Path(feature_set): Path<String>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Vec<StoredResult>>, ApiError> {
    let limit = params.limit.unwrap_or(20).clamp(1, 1000);
    Ok(Json(
        db.history(&feature_set, params.feature.as_deref(), limit)
            .await?,
    ))
}

/// GET /runs/{id}: one run with its contract, SQL and per-feature results
async fn get_run(State(db): State<Db>, Path(id): Path<i64>) -> Result<Json<RunDetail>, ApiError> {
    db.run(id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found(format!("run {id} not found")))
}
