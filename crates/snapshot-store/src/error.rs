use thiserror::Error;

/// This is what the data layer can tell the caller. API maps to 404, 409, 500
#[derive(Debug, Error)]
pub enum StoreError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

pub type StoreResult<T> = Result<T, StoreError>;

impl StoreError {
    pub fn not_found(what: &str) -> Self {
        Self::NotFound(format!("{what} not found"))
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::Conflict(message.into())
    }
}

/// This lets store functions us `?` directly on sqlx calls
/// A unique-constraint violation is a `Conflict`; anything else is `Other`
impl From<sqlx::Error> for StoreError {
    fn from(e: sqlx::Error) -> Self {
        if matches!(e, sqlx::Error::RowNotFound) {
            return Self::NotFound("resource not found".into());
        }
        if matches!(&e, sqlx::Error::Database(db) if db.is_unique_violation()) {
            return Self::Conflict("a resource with that name already exists".into());
        }
        Self::Other(anyhow::Error::from(e))
    }
}
