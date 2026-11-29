use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::config::{
    feature_config::{FeatureRule, FeatureSetConfig},
    table_spec::{FileFingerprint, TableSpec},
};

pub const TOTAL_ROWS: &str = "total_rows";

/// Feature name is the column name inside the query
pub fn quote_ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Output column holding null counts for feature
pub fn nulls_col(name: &str) -> String {
    format!("{name}__nulls")
}

/// Output column holding out of bounds count for a feature
pub fn oob_col(name: &str) -> String {
    format!("{name}__oob")
}

pub fn has_bounds(rule: &FeatureRule) -> bool {
    rule.min_bound.is_some() || rule.max_bound.is_some()
}

/// source_col -> "col", sql_expr -> (expr)
pub fn value_sql(rule: &FeatureRule) -> Result<String> {
    match (&rule.source_col, &rule.sql_expr) {
        (Some(col), None) => Ok(quote_ident(col.trim())),
        (None, Some(expr)) => Ok(format!("({})", expr.trim())),
        _ => bail!(
            "Feature `{}`: needs extactly one of source_col or sql_expr",
            rule.name
        ),
    }
}

/// `"f" < lo OR "f" > hi`, or None when no bounds are set.
pub fn out_of_bounds_sql(rule: &FeatureRule) -> Result<Option<String>> {
    for b in [rule.min_bound, rule.max_bound].into_iter().flatten() {
        if !b.is_finite() {
            bail!("Feature `{}`: bounds must be finite numbers", rule.name)
        }
    }
    let col = quote_ident(&rule.name);
    Ok(match (rule.min_bound, rule.max_bound) {
        (Some(lo), Some(hi)) => Some(format!("{col} < {lo:?} OR {col} > {hi:?}")),
        (Some(lo), None) => Some(format!("{col} < {lo:?}")),
        (None, Some(hi)) => Some(format!("{col} > {hi:?}")),
        (None, None) => None,
    })
}

pub fn expected_columns(config: &FeatureSetConfig) -> Vec<String> {
    let mut cols = vec![TOTAL_ROWS.to_string()];
    for rule in &config.features {
        cols.push(nulls_col(&rule.name));
        if has_bounds(rule) {
            cols.push(oob_col(&rule.name));
        }
    }
    cols
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Plan {
    pub table: String,
    pub contract_hash: String,
    pub file_fingerprint: FileFingerprint,
    pub sql: String,
    pub expected_columns: Vec<String>,
}

impl Plan {
    pub fn build(
        config: &FeatureSetConfig,
        spec: &TableSpec,
        contract_hash: String,
        file_fingerprint: FileFingerprint,
    ) -> Result<Self> {
        let mut feat_cols = Vec::new();
        let mut aggs = vec![format!("COUNT(*) as {}", quote_ident(TOTAL_ROWS))];

        for rule in &config.features {
            let alias = quote_ident(&rule.name);
            feat_cols.push(format!("    {} AS {alias}", value_sql(rule)?));

            aggs.push(format!(
                "COUNT(*) FILTER (WHERE {alias} IS NULL) AS {}",
                quote_ident(&nulls_col(&rule.name))
            ));
            if let Some(pred) = out_of_bounds_sql(rule)? {
                aggs.push(format!(
                    "COUNT(*) FILTER (WHERE {pred}) AS {}",
                    quote_ident(&oob_col(&rule.name))
                ));
            }
        }
        let sql = format!(
            "WITH feat AS (\n  SELECT\n{}\n  FROM {}\n)\nSELECT\n  {}\nFROM feat",
            feat_cols.join(",\n"),
            quote_ident(&spec.table_name()),
            aggs.join(",\n  ")
        );

        Ok(Self {
            table: spec.table_name().to_string(),
            contract_hash,
            file_fingerprint,
            sql,
            expected_columns: expected_columns(config),
        })
    }

    /// False if either the contract text or the data file changed since planning.
    pub fn matches(&self, contract_hash: &str, fingerprint: &FileFingerprint) -> bool {
        self.contract_hash == contract_hash && &self.file_fingerprint == fingerprint
    }
}
