use snapshot_store::{PgPool, Storage};

/// Shared by every handler. Both are cheap and easy to clone
#[derive(Clone)]
pub struct AppState {
    pub pg: PgPool,
    pub storage: Storage,
}
