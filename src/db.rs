use std::path::Path;

use anyhow::{Context, Result};
use datafusion::sql;
use serde::Serialize;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{FromRow, SqlitePool};

use crate::command::FeatureResult;

/// Run-level metadata stored alongside the per-feature results.
pub struct RunRecord<'a> {
    pub feature_set: &'a str,
    pub table_name: &'a str,
    pub data_file: &'a str,
    pub file_size: u64,
    pub file_modified_ns: u64,
    pub contract_hash: &'a str,
    pub contract_toml: &'a str,
    pub query_sql: &'a str,
}

/// A feature result as read back from the database.
#[derive(Debug, Clone, FromRow, Serialize)]
pub struct StoredResult {
    pub run_id: i64,
    pub ran_at: String,
    pub feature_set: String,
    pub feature: String,
    pub total_rows: i64,
    pub null_count: i64,
    pub null_ratio: Option<f64>,
    pub max_null_ratio: f64,
    pub out_of_bounds: Option<i64>,
    pub passed: bool,
    pub failures: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct FeatureSetSummary {
    pub feature_set: String,
    pub run_count: i64,
    pub last_run_id: i64,
    pub last_run_at: String,
    pub last_passed: bool,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct RunRow {
    pub id: i64,
    pub started_at: String,
    pub feature_set: String,
    pub table_name: String,
    pub data_file: String,
    pub file_size: i64,
    pub file_modified_ns: i64,
    pub contract_hash: String,
    pub contract_toml: String,
    pub query_sql: String,
    pub total_rows: i64,
    pub passed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunDetail {
    #[serde(flatten)]
    pub run: RunRow,
    pub results: Vec<StoredResult>,
}

#[derive(Clone)]
pub struct Db {
    pool: SqlitePool,
}

impl Db {
    /// Open (creating if needed) the database and apply the schema migrations
    pub async fn connect(path: &Path) -> Result<Self> {
        let opts = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(opts)
            .await
            .with_context(|| format!("Opening database {}", path.display()))?;

        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .context("Running database migrations")?;

        Ok(Self { pool })
    }

    /// Store one run, in a single transaction:
    ///   1. append a row to `runs`
    ///   2. append a row per feature to `feature_results`
    ///   3. upsert each feature into `feature_latest`, and drop rows for features
    ///      that are no longer in the contract
    pub async fn record_run(&self, run: &RunRecord<'_>, results: &[FeatureResult]) -> Result<i64> {
        let mut tx = self.pool.begin().await?;

        let total_rows = results.first().map_or(0, |r| r.total_rows);
        let passed = results.iter().all(|r| r.passed);

        let run_id: i64 = sqlx::query_scalar(
            "INSERT INTO runs (feature_set, table_name, data_file, file_size, file_modified_ns, \
                               contract_hash, contract_toml, query_sql, total_rows, passed) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(run.feature_set)
        .bind(run.table_name)
        .bind(run.data_file)
        .bind(run.file_size as i64)
        .bind(run.file_modified_ns as i64)
        .bind(run.contract_hash)
        .bind(run.contract_toml)
        .bind(run.query_sql)
        .bind(total_rows)
        .bind(passed)
        .fetch_one(&mut *tx)
        .await
        .context("Inserting run")?;

        for r in results {
            sqlx::query(
                "INSERT INTO feature_results (run_id, feature, total_rows, null_count, null_ratio, \
                                              max_null_ratio, out_of_bounds, passed, failures) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(run_id)
            .bind(&r.feature)
            .bind(r.total_rows)
            .bind(r.null_count)
            .bind(r.null_ratio)
            .bind(r.max_null_ratio)
            .bind(r.out_of_bounds)
            .bind(r.passed)
            .bind(&r.failures)
            .execute(&mut *tx)
            .await
            .with_context(|| format!("Inserting result for `{}`", r.feature))?;

            sqlx::query(
                "INSERT INTO feature_latest (feature_set, feature, run_id, total_rows, null_count, \
                                             null_ratio, max_null_ratio, out_of_bounds, passed, \
                                             failures, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, (SELECT started_at FROM runs WHERE id = ?)) \
                 ON CONFLICT (feature_set, feature) DO UPDATE SET \
                     run_id         = excluded.run_id, \
                     total_rows     = excluded.total_rows, \
                     null_count     = excluded.null_count, \
                     null_ratio     = excluded.null_ratio, \
                     max_null_ratio = excluded.max_null_ratio, \
                     out_of_bounds  = excluded.out_of_bounds, \
                     passed         = excluded.passed, \
                     failures       = excluded.failures, \
                     updated_at     = excluded.updated_at",
            )
            .bind(run.feature_set)
            .bind(&r.feature)
            .bind(run_id)
            .bind(r.total_rows)
            .bind(r.null_count)
            .bind(r.null_ratio)
            .bind(r.max_null_ratio)
            .bind(r.out_of_bounds)
            .bind(r.passed)
            .bind(&r.failures)
            .bind(run_id)
            .execute(&mut *tx)
            .await
            .with_context(|| format!("Upserting latest for `{}`", r.feature))?;
        }

        // Features removed from the contract keep an old run_id; drop them so
        // `feature_latest` always mirrors the current contract.
        sqlx::query("DELETE FROM feature_latest WHERE feature_set = ? AND run_id <> ?")
            .bind(run.feature_set)
            .bind(run_id)
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;
        Ok(run_id)
    }

    /// Current state per feature (optionally for one feature set).
    pub async fn latest(&self, feature_set: Option<&str>) -> Result<Vec<StoredResult>> {
        sqlx::query_as::<_, StoredResult>(
            "SELECT run_id, updated_at AS ran_at, feature_set, feature, total_rows, null_count, \
                    null_ratio, max_null_ratio, out_of_bounds, passed, failures \
             FROM feature_latest \
             WHERE (?1 IS NULL OR feature_set = ?1) \
             ORDER BY feature_set, feature",
        )
        .bind(feature_set)
        .fetch_all(&self.pool)
        .await
        .context("Loading latest results")
    }

    /// Point-in-time read: the results of the last run at or before `timestamp`
    /// (ISO 8601, e.g. `2026-11-29T12:00:00Z`).
    pub async fn as_of(&self, feature_set: &str, timestamp: &str) -> Result<Vec<StoredResult>> {
        sqlx::query_as::<_, StoredResult>(
            "SELECT r.id AS run_id, r.started_at AS ran_at, r.feature_set, f.feature, \
                    f.total_rows, f.null_count, f.null_ratio, f.max_null_ratio, \
                    f.out_of_bounds, f.passed, f.failures \
             FROM feature_results f \
             JOIN runs r ON r.id = f.run_id \
             WHERE r.id = (SELECT id FROM runs \
                           WHERE feature_set = ?1 AND started_at <= ?2 \
                           ORDER BY started_at DESC, id DESC LIMIT 1) \
             ORDER BY f.feature",
        )
        .bind(feature_set)
        .bind(timestamp)
        .fetch_all(&self.pool)
        .await
        .context("Loading point-in-time results")
    }

    /// Every stored result for a feature set, newest first.
    pub async fn history(
        &self,
        feature_set: &str,
        feature: Option<&str>,
        limit: i64,
    ) -> Result<Vec<StoredResult>> {
        sqlx::query_as::<_, StoredResult>(
            "SELECT r.id AS run_id, r.started_at AS ran_at, r.feature_set, f.feature, \
                    f.total_rows, f.null_count, f.null_ratio, f.max_null_ratio, \
                    f.out_of_bounds, f.passed, f.failures \
             FROM feature_results f \
             JOIN runs r ON r.id = f.run_id \
             WHERE r.feature_set = ?1 AND (?2 IS NULL OR f.feature = ?2) \
             ORDER BY r.started_at DESC, r.id DESC, f.feature \
             LIMIT ?3",
        )
        .bind(feature_set)
        .bind(feature)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .context("Loading history")
    }

    pub async fn feature_sets(&self) -> Result<Vec<FeatureSetSummary>> {
        sqlx::query_as::<_, FeatureSetSummary>(
            "SELECT r.feature_set AS feature_set, \
                COUNT(*) AS run_count, \
                l.id AS last_run_id, \
                l.started_at AS last_run_at, \
                l.passed AS last_passed \
         FROM runs r \
         JOIN runs l ON l.id = (SELECT id FROM runs \
                                WHERE feature_set = r.feature_set \
                                ORDER BY started_at DESC, id DESC LIMIT 1) \
         GROUP BY r.feature_set \
         ORDER BY r.feature_set",
        )
        .fetch_all(&self.pool)
        .await
        .context("Loading feature sets")
    }

    /// One run with its contract, SQL, and per-feature results
    pub async fn run(&self, run_id: i64) -> Result<Option<RunDetail>> {
        let run = sqlx::query_as::<_, RunRow>(
            "SELECT id, started_at, feature_set, table_name, data_file, file_size, \
                file_modified_ns, contract_hash, contract_toml, query_sql, total_rows, passed \
         FROM runs WHERE id = ?",
        )
        .bind(run_id)
        .fetch_optional(&self.pool)
        .await
        .context("Loading run")?;

        let Some(run) = run else {
            return Ok(None);
        };

        let results = sqlx::query_as::<_, StoredResult>(
            "SELECT r.id AS run_id, r.started_at AS ran_at, r.feature_set, f.feature, \
                f.total_rows, f.null_count, f.null_ratio, f.max_null_ratio, \
                f.out_of_bounds, f.passed, f.failures \
         FROM feature_results f \
         JOIN runs r ON r.id = f.run_id \
         WHERE r.id = ? \
         ORDER BY f.feature",
        )
        .bind(run_id)
        .fetch_all(&self.pool)
        .await
        .context("Loading run results")?;

        Ok(Some(RunDetail { run, results }))
    }
}
