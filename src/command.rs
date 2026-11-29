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

fn load_inputs(contract: &Path, file: &Path) -> Result<(FeatureSetConfig, TableSpec, String)> {
    let text = fs::read_to_string(contract)
        .with_context(|| format!("Reading contract {}", contract.display()))?;
    let hash: String = Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let cfg = FeatureSetConfig::from_toml(&text)
        .with_context(|| format!("in config {}", contract.display()))?;
    let spec = TableSpec::new(&cfg, PathBuf::from(file))?;

    Ok((cfg, spec, hash))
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
    let (cfg, spec, hash) = load_inputs(contract, file)?;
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
pub async fn execute(contract: &Path, file: &Path) -> Result<bool> {
    plan(contract, file).await?;
    validate(contract, file, false).await // SQL was already shown by `plan`
}

/// `validate`: run a previously saved plan.
pub async fn validate(contract: &Path, file: &Path, show_sql: bool) -> Result<bool> {
    let (cfg, spec, hash) = load_inputs(contract, file)?;

    let plan = PlanCache::default().load(&spec.table_name())?;
    if !plan.matches(&hash, &spec.fingerprint()?) {
        bail!("Plan is stale (contract or data file changed). Re-run `plan`.");
    }

    let ctx = SessionContext::new();
    spec.load(&ctx).await?;
    verify_sql(&ctx, &plan.sql, &plan.expected_columns).await?;

    if show_sql {
        report::print_sql(&plan.sql);
    }
    run(&cfg, &plan, &ctx).await
}

async fn run(cfg: &FeatureSetConfig, plan: &Plan, ctx: &SessionContext) -> Result<bool> {
    let batches = ctx.sql(&plan.sql).await?.collect().await?;
    let batch = batches
        .iter()
        .find(|b| b.num_rows() > 0)
        .context("Validation query returned no rows")?;

    let results = evaluate(cfg, &plan.table, batch)?;
    report::print_results(&results);
    Ok(results.iter().all(|r| r.passed))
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
