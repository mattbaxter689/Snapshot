use std::{fs, path::PathBuf, time::UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use datafusion::{
    common::TableReference,
    execution::{
        context::SessionContext,
        options::{CsvReadOptions, ParquetReadOptions},
    },
};
use serde::{Deserialize, Serialize};

use crate::config::feature_config::FeatureSetConfig;

#[derive(Debug)]
pub struct TableSpec {
    pub name: String,
    pub required_columns: Vec<String>,
    pub format: Format,
    pub file_path: PathBuf,
    pub file_name: String,
}

#[derive(Debug, Clone, Copy)]
pub enum Format {
    Parquet,
    Csv,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFingerprint {
    pub size: u64,
    pub modified_ns: u64,
}

impl TableSpec {
    pub fn new(config: &FeatureSetConfig, path: PathBuf) -> Result<Self> {
        let format = match path.extension().and_then(|e| e.to_str()) {
            Some("parquet") => Format::Parquet,
            Some("csv") => Format::Csv,
            _ => bail!("Unsupported file extension. We only accept parquet and csv files"),
        };

        let file_name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();

        Ok(Self {
            name: config.feature_set.name.clone(),
            required_columns: config.required_columns()?,
            format,
            file_path: path,
            file_name,
        })
    }

    pub fn table_name(&self) -> &str {
        &self.name
    }

    fn table_ref(&self) -> TableReference {
        TableReference::bare(self.table_name().to_string())
    }

    pub async fn load(&self, ctx: &SessionContext) -> Result<()> {
        let path = self
            .file_path
            .to_str()
            .context("File path is not valid UTF-8")?;

        match self.format {
            Format::Parquet => {
                ctx.register_parquet(self.table_ref(), path, ParquetReadOptions::default())
                    .await
                    .with_context(|| format!("Registering {}", self.file_path.display()))?;
            }
            Format::Csv => {
                ctx.register_csv(self.table_ref(), path, CsvReadOptions::new())
                    .await
                    .with_context(|| format!("Registering {}", self.file_path.display()))?;
            }
        }

        self.ensure_required_columns(ctx).await?;

        Ok(())
    }

    pub async fn ensure_required_columns(&self, ctx: &SessionContext) -> Result<()> {
        let df = ctx.table(self.table_ref()).await?;
        let schema = df.schema();
        let missing: Vec<&str> = self
            .required_columns
            .iter()
            .filter(|c| !schema.has_column_with_unqualified_name(c))
            .map(String::as_str)
            .collect();

        if !missing.is_empty() {
            bail!(
                "{} is missing required columns: {}",
                self.file_path.display(),
                missing.join(",")
            );
        }
        Ok(())
    }

    pub fn fingerprint(&self) -> Result<FileFingerprint> {
        let md = fs::metadata(&self.file_path)
            .with_context(|| format!("Reading metdata of {}", self.file_path.display()))?;

        let modified_ns = md
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);

        Ok(FileFingerprint {
            size: md.len(),
            modified_ns,
        })
    }
}
