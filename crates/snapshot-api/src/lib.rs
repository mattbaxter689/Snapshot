use std::net::SocketAddr;

use anyhow::{Context, Result};
use axum::Router;
use axum::middleware::from_fn_with_state;
use axum::routing::{get, post, put};

pub mod auth;
pub mod error;
pub mod routes;
pub mod state;

pub use crate::state::AppState;

/// Everything lives under the /v1 nest
pub fn router(state: AppState) -> Router {
    let open = Router::new()
        .route("/health", get(routes::health::health))
        .route("/ready", get(routes::health::ready));

    let authed = Router::new()
        .route("/whoami", get(routes::whoami::whoami))
        .route(
            "/contracts",
            post(routes::contracts::create_contract).get(routes::contracts::list_contracts),
        )
        .route(
            "/contracts/{id}",
            get(routes::contracts::get_contract)
                .put(routes::contracts::update_contract)
                .delete(routes::contracts::delete_contract),
        )
        .route(
            "/contracts/{id}/versions",
            get(routes::contracts::list_versions),
        )
        .route(
            "/contracts/{id}/datasets/{dataset_id}",
            put(routes::contracts::link_dataset).delete(routes::contracts::unlink_dataset),
        )
        .route_layer(from_fn_with_state(state.clone(), auth::require_key));

    Router::new()
        .nest("/v1", open.merge(authed))
        .with_state(state)
}

pub async fn serve(state: AppState, addr: SocketAddr) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("Binding {addr}"))?;
    println!("Listening on http://{}", listener.local_addr()?);

    axum::serve(listener, router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("Serving HTTP")
}

// Resolved on Ctrl-C, or uniz SIGTERM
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
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    println!("Shutting down...");
}
