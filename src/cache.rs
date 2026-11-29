use std::{fs, path::PathBuf};

use anyhow::{Context, Result, bail};
use datafusion::parquet::basic;

use crate::plan::Plan;

pub struct PlanCache {
    dir: PathBuf,
}

impl Default for PlanCache {
    fn default() -> Self {
        Self {
            dir: PathBuf::from(".plans"),
        }
    }
}

impl PlanCache {
    fn path(&self, table: &str) -> PathBuf {
        self.dir.join(format!("{table}.plan.json"))
    }

    pub fn save(&self, plan: &Plan) -> Result<PathBuf> {
        fs::create_dir_all(&self.dir)
            .with_context(|| format!("Creating {}", self.dir.display()))?;
        let path = self.path(&plan.table);
        fs::write(&path, serde_json::to_string_pretty(plan)?)
            .with_context(|| format!("Writing {}", path.display()))?;

        Ok(path)
    }

    pub fn load(&self, table: &str) -> Result<Plan> {
        let path = self.path(table);
        if !path.exists() {
            bail!("No plan for `{table}`. Run `plan` first.")
        }
        let text =
            fs::read_to_string(&path).with_context(|| format!("Reading {}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("Parsing {}", path.display()))
    }
}
