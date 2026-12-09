use std::path::Path;

use comfy_table::modifiers::UTF8_ROUND_CORNERS;
use comfy_table::presets::UTF8_FULL;
use comfy_table::{Attribute, Cell, CellAlignment, Color, ContentArrangement, Table};

use crate::command::FeatureResult;
use crate::db::StoredResult;
use snapshot_core::config::feature_config::{FeatureRule, FeatureSetConfig};
use snapshot_core::config::table_spec::TableSpec;
use snapshot_core::plan::Plan;

fn new_table(arrangement: ContentArrangement) -> Table {
    let mut t = Table::new();
    t.load_preset(UTF8_FULL)
        .apply_modifier(UTF8_ROUND_CORNERS)
        .set_content_arrangement(arrangement);
    t
}

fn header(labels: &[&str]) -> Vec<Cell> {
    labels
        .iter()
        .map(|l| Cell::new(l).add_attribute(Attribute::Bold))
        .collect()
}

fn kv(t: &mut Table, key: &str, value: String) {
    t.add_row(vec![
        Cell::new(key).add_attribute(Attribute::Bold),
        Cell::new(value),
    ]);
}

fn source_label(rule: &FeatureRule) -> String {
    match (&rule.source_col, &rule.sql_expr) {
        (Some(col), None) => format!("column: {}", col.trim()),
        (None, Some(expr)) => format!("expr: {}", expr.trim()),
        _ => "?".to_string(),
    }
}

fn bounds_label(rule: &FeatureRule) -> String {
    match (rule.min_bound, rule.max_bound) {
        (None, None) => "none".to_string(),
        (lo, hi) => format!(
            "[{}, {}]",
            lo.map_or("-inf".to_string(), |v| v.to_string()),
            hi.map_or("+inf".to_string(), |v| v.to_string())
        ),
    }
}

/// The full plan: summary, per-feature rules, and the SQL.
pub fn print_plan(cfg: &FeatureSetConfig, spec: &TableSpec, plan: &Plan, saved: Option<&Path>) {
    println!("\nPLAN");

    let mut meta = new_table(ContentArrangement::Dynamic);
    kv(&mut meta, "Feature set", spec.name.clone());
    kv(&mut meta, "Data file", spec.file_path.display().to_string());
    kv(&mut meta, "Table", plan.table.clone());
    kv(&mut meta, "Format", format!("{:?}", spec.format));
    kv(&mut meta, "Entity key", cfg.feature_set.entity_key.clone());
    kv(
        &mut meta,
        "Event timestamp",
        cfg.feature_set.event_timestamp.clone(),
    );
    kv(
        &mut meta,
        "Required columns",
        spec.required_columns.join(", "),
    );
    kv(
        &mut meta,
        "Output columns",
        plan.expected_columns.join("\n"),
    );
    if let Some(p) = saved {
        kv(&mut meta, "Saved to", p.display().to_string());
    }
    println!("{meta}");

    println!("\nFEATURES");
    let mut feats = new_table(ContentArrangement::Dynamic);
    feats.set_header(header(&[
        "#",
        "Feature",
        "Source",
        "Bounds",
        "Max null ratio",
    ]));
    for (i, rule) in cfg.features.iter().enumerate() {
        feats.add_row(vec![
            Cell::new(i + 1).set_alignment(CellAlignment::Right),
            Cell::new(&rule.name),
            Cell::new(source_label(rule)),
            Cell::new(bounds_label(rule)),
            Cell::new(rule.max_null_ratio.get()).set_alignment(CellAlignment::Right),
        ]);
    }
    println!("{feats}");

    print_sql(&plan.sql);
}

/// SQL is never wrapped, so indentation stays intact.
pub fn print_sql(sql: &str) {
    println!("\nSQL");
    let mut t = new_table(ContentArrangement::Disabled);
    t.add_row(vec![sql]);
    println!("{t}");
}

pub fn print_results(results: &[FeatureResult]) {
    println!("\nRESULTS");
    let mut t = new_table(ContentArrangement::Dynamic);
    t.set_header(header(&[
        "Feature",
        "Rows",
        "Nulls",
        "Null ratio",
        "Max ratio",
        "Out of bounds",
        "Status",
        "Reason",
    ]));

    for r in results {
        let status = if r.passed {
            Cell::new("PASS").fg(Color::Green)
        } else {
            Cell::new("FAIL").fg(Color::Red)
        }
        .add_attribute(Attribute::Bold);

        t.add_row(vec![
            Cell::new(&r.feature),
            Cell::new(r.total_rows).set_alignment(CellAlignment::Right),
            Cell::new(r.null_count).set_alignment(CellAlignment::Right),
            Cell::new(r.null_ratio.map_or("-".to_string(), |v| format!("{v:.4}")))
                .set_alignment(CellAlignment::Right),
            Cell::new(r.max_null_ratio).set_alignment(CellAlignment::Right),
            Cell::new(r.out_of_bounds.map_or("-".to_string(), |v| v.to_string()))
                .set_alignment(CellAlignment::Right),
            status,
            Cell::new(&r.failures),
        ]);
    }
    println!("{t}");

    let passed = results.iter().filter(|r| r.passed).count();
    println!("{passed}/{} features passed", results.len());
}

/// Results read back from the database (latest, as-of, or history).
pub fn print_stored(title: &str, rows: &[StoredResult]) {
    println!("\n{title}");
    let mut t = new_table(ContentArrangement::Dynamic);
    t.set_header(header(&[
        "Ran at",
        "Run",
        "Feature set",
        "Feature",
        "Rows",
        "Nulls",
        "Null ratio",
        "Max ratio",
        "Out of bounds",
        "Status",
        "Reason",
    ]));

    for r in rows {
        let status = if r.passed {
            Cell::new("PASS").fg(Color::Green)
        } else {
            Cell::new("FAIL").fg(Color::Red)
        }
        .add_attribute(Attribute::Bold);

        t.add_row(vec![
            Cell::new(&r.ran_at),
            Cell::new(r.run_id).set_alignment(CellAlignment::Right),
            Cell::new(&r.feature_set),
            Cell::new(&r.feature),
            Cell::new(r.total_rows).set_alignment(CellAlignment::Right),
            Cell::new(r.null_count).set_alignment(CellAlignment::Right),
            Cell::new(r.null_ratio.map_or("-".to_string(), |v| format!("{v:.4}")))
                .set_alignment(CellAlignment::Right),
            Cell::new(r.max_null_ratio).set_alignment(CellAlignment::Right),
            Cell::new(r.out_of_bounds.map_or("-".to_string(), |v| v.to_string()))
                .set_alignment(CellAlignment::Right),
            status,
            Cell::new(&r.failures),
        ]);
    }
    println!("{t}");
}
