use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "snapshot",
    version,
    about = "Data transformation validation CLI audit"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Build and verify the plan, show it with its SQL, and save it (nothing is executed)
    Plan {
        /// Data file (.parquet or .csv)
        file: PathBuf,
        /// Contract TOML
        #[arg(short, long)]
        contract: PathBuf,
    },
    /// Run a previously saved plan (errors if the plan is missing or stale)
    Validate {
        file: PathBuf,
        #[arg(short, long)]
        contract: PathBuf,
        /// Also print the SQL before running
        #[arg(long)]
        show_sql: bool,
    },
    /// Plan, then validate: build, show and save the plan, then run it from the cache
    Execute {
        file: PathBuf,
        #[arg(short, long)]
        contract: PathBuf,
    },
}
