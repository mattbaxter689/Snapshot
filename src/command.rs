use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use datafusion::arrow::array::{Array, AsArray, RecordBatch};
use datafusion::arrow::datatypes::Int64Type;
use datafusion::prelude::SessionContext;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::cache::PlanCache;
use crate::config::feature_config::FeatureSetConfig;
use crate::config::table_spec::TableSpec;
use crate::db::{Db, RunRecord};
use crate::plan::{Plan, TOTAL_ROWS, has_bounds, nulls_col, oob_col};
use crate::report;

/// One flat row per feature, ready to store
#[derive(Debug, Clone, Serialize)]
pub struct FeatureResult {
    pub feature_set: String,
    pub table: String,
    pub feature: String,
    pub total_rows: i64,
    pub null_count: i64,
    pub null_ratio: Option<f64>,
    pub max_null_ratio: f64,
    pub out_of_bounds: Option<i64>,
    pub passed: bool,
    pub failures: String,
}

/// Everything produced by steps 1-3 of planning
struct Prepared {
    cfg: FeatureSetConfig,
    spec: TableSpec,
    plan: Plan,
    ctx: SessionContext,
}

struct Inputs {
    cfg: FeatureSetConfig,
    spec: TableSpec,
    hash: String,
    /// Raw contract text, stored with each run so the rules in force are recoverable.
    text: String,
}

fn load_inputs(contract: &Path, file: &Path) -> Result<Inputs> {
    let text = fs::read_to_string(contract)
        .with_context(|| format!("Reading contract {}", contract.display()))?;
    let hash: String = Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let cfg = FeatureSetConfig::from_toml(&text)
        .with_context(|| format!("in config {}", contract.display()))?;
    let spec = TableSpec::new(&cfg, PathBuf::from(file))?;

    Ok(Inputs {
        cfg,
        spec,
        hash,
        text,
    })
}

/// Datafusion parses and analyzes the SQL (no execution) and the output
/// columns must be exactly what we expect
async fn verify_sql(ctx: &SessionContext, sql: &str, expected: &[String]) -> Result<()> {
    let df = ctx.sql(sql).await.context("SQL failed to parse/plan")?;
    let actual: Vec<String> = df
        .schema()
        .fields()
        .iter()
        .map(|f| f.name().clone())
        .collect();

    // Run the analyzer without execution
    df.into_optimized_plan()
        .context("SQL failed analysis (check sql_expr types and columns)")?;

    if actual != expected {
        bail!("Planned SQL output columns {actual:?} do not match expected {expected:?}");
    }

    Ok(())
}

/// Load, register, build, and verify. Any failur means nothing is shown or saved
async fn prepare(contract: &Path, file: &Path) -> Result<Prepared> {
    let Inputs {
        cfg, spec, hash, ..
    } = load_inputs(contract, file)?;
    let ctx = SessionContext::new();
    spec.load(&ctx).await?;
    let plan = Plan::build(&cfg, &spec, hash, spec.fingerprint()?)?;
    verify_sql(&ctx, &plan.sql, &plan.expected_columns).await?;
    Ok(Prepared {
        cfg,
        spec,
        plan,
        ctx,
    })
}

///`plan`: build, show everything (including SQL), save. Nothing is executed
pub async fn plan(contract: &Path, file: &Path) -> Result<()> {
    let p = prepare(contract, file).await?;
    let saved = PlanCache::default().save(&p.plan);
    report::print_plan(&p.cfg, &p.spec, &p.plan, Some(&saved?));

    Ok(())
}

/// `execute`: `plan` then `validate` in one command. The plan is built, verified,
/// shown and saved, then loaded back from the cache, checked for staleness,
/// re-verified and run, exactly as if the two commands were run back to back.
/// Returns Ok(true) if every feature passed.
pub async fn execute(contract: &Path, file: &Path, db: &Db) -> Result<bool> {
    plan(contract, file).await?;
    validate(contract, file, false, db).await // SQL was already shown by `plan`
}

/// `validate`: run a previously saved plan, then record the run in the database.
pub async fn validate(contract: &Path, file: &Path, show_sql: bool, db: &Db) -> Result<bool> {
    let Inputs {
        cfg,
        spec,
        hash,
        text,
    } = load_inputs(contract, file)?;

    let plan = PlanCache::default().load(spec.table_name())?;
    if !plan.matches(&hash, &spec.fingerprint()?) {
        bail!("Plan is stale (contract or data file changed). Re-run `plan`.");
    }

    let ctx = SessionContext::new();
    spec.load(&ctx).await?;
    verify_sql(&ctx, &plan.sql, &plan.expected_columns).await?;

    if show_sql {
        report::print_sql(&plan.sql);
    }

    let results = run_query(&cfg, &plan, &ctx).await?;
    report::print_results(&results);

    let data_file = spec.file_path.display().to_string();
    let run = RunRecord {
        feature_set: &spec.name,
        table_name: spec.table_name(),
        data_file: &data_file,
        file_size: plan.file_fingerprint.size,
        file_modified_ns: plan.file_fingerprint.modified_ns,
        contract_hash: &plan.contract_hash,
        contract_toml: &text,
        query_sql: &plan.sql,
    };
    let run_id = db.record_run(&run, &results).await?;
    println!("Recorded run #{run_id}");

    Ok(results.iter().all(|r| r.passed))
}

/// `status`: current state per feature, or the state as of a point in time.
pub async fn status(db: &Db, feature_set: Option<&str>, as_of: Option<&str>) -> Result<()> {
    let (title, rows) = match (feature_set, as_of) {
        (Some(fs), Some(ts)) => (format!("AS OF {ts}"), db.as_of(fs, ts).await?),
        (None, Some(_)) => bail!("--as-of requires --feature-set"),
        (fs, None) => ("LATEST".to_string(), db.latest(fs).await?),
    };
    if rows.is_empty() {
        println!("No stored results.");
        return Ok(());
    }
    report::print_stored(&title, &rows);
    Ok(())
}

/// `history`: every stored result for a feature set, newest first.
pub async fn history(db: &Db, feature_set: &str, feature: Option<&str>, limit: i64) -> Result<()> {
    let rows = db.history(feature_set, feature, limit).await?;
    if rows.is_empty() {
        println!("No stored results.");
        return Ok(());
    }
    report::print_stored("HISTORY", &rows);
    Ok(())
}

async fn run_query(
    cfg: &FeatureSetConfig,
    plan: &Plan,
    ctx: &SessionContext,
) -> Result<Vec<FeatureResult>> {
    let batches = ctx.sql(&plan.sql).await?.collect().await?;
    let batch = batches
        .iter()
        .find(|b| b.num_rows() > 0)
        .context("Validation query returned no rows")?;
    evaluate(cfg, &plan.table, batch)
}

fn count(batch: &RecordBatch, col: &str) -> Result<i64> {
    let arr = batch
        .column_by_name(col)
        .with_context(|| format!("Result column `{col}` missing"))?
        .as_primitive_opt::<Int64Type>()
        .with_context(|| format!("Result column `{col}` is not Int64"))?;
    if arr.is_null(0) {
        bail!("Result column `{col}` is NULL");
    }
    Ok(arr.value(0))
}

/// Looks everything up by feature name, never by position.
fn evaluate(
    cfg: &FeatureSetConfig,
    table: &str,
    batch: &RecordBatch,
) -> Result<Vec<FeatureResult>> {
    let total = count(batch, TOTAL_ROWS)?;
    let mut out = Vec::with_capacity(cfg.features.len());

    for rule in &cfg.features {
        let nulls = count(batch, &nulls_col(&rule.name))?;
        let oob = if has_bounds(rule) {
            Some(count(batch, &oob_col(&rule.name))?)
        } else {
            None
        };
        // Round-trip through the string form so 0.05 stays 0.05 (not 0.0500000007).
        let max_ratio: f64 = rule.max_null_ratio.get().to_string().parse()?;

        let mut failures = Vec::new();
        let null_ratio = if total > 0 {
            Some(nulls as f64 / total as f64)
        } else {
            failures.push("file has no rows".to_string());
            None
        };
        if let Some(r) = null_ratio {
            if r > max_ratio {
                failures.push(format!("null_ratio {r:.4} > max {max_ratio}"));
            }
        }
        if let Some(n) = oob {
            if n > 0 {
                failures.push(format!("{n} out-of-bounds values"));
            }
        }

        out.push(FeatureResult {
            feature_set: cfg.feature_set.name.clone(),
            table: table.to_string(),
            feature: rule.name.clone(),
            total_rows: total,
            null_count: nulls,
            null_ratio,
            max_null_ratio: max_ratio,
            out_of_bounds: oob,
            passed: failures.is_empty(),
            failures: failures.join("; "),
        });
    }
    Ok(out)
}
