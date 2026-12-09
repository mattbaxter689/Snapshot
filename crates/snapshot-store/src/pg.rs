use std::time::Duration;

use anyhow::{Context, Result};
pub use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

// Connect to mostgres and update schema
// 'migrations_pg' holds migrations to separate from sqlite
// until CLI is ported
pub async fn connect(database_url: &str) -> Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect(database_url)
        .await
        .context("Connecting to Postgres (is docker up and running?)")?;

    // perform migrations
    migrate(&pool).await?;

    Ok(pool)
}

pub async fn migrate(pool: &PgPool) -> Result<()> {
    sqlx::migrate!("./migrations")
        .run(pool)
        .await
        .context("Running Postgres migrations")
}

// Liveness prob for /v1/ready
pub async fn ping(pool: &PgPool) -> Result<()> {
    sqlx::query("SELECT 1").execute(pool).await?;
    Ok(())
}
