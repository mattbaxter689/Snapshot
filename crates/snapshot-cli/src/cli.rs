use std::{net::SocketAddr, path::PathBuf};

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "snapshot",
    version,
    about = "Data transformation validation CLI audit"
)]
pub struct Cli {
    /// SQLite database that stores each run
    #[arg(long, global = true, default_value = "snapshot.db")]
    pub db: PathBuf,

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
    /// Show the current stored state per feature, or the state as of a point in time
    Status {
        #[arg(long)]
        feature_set: Option<String>,
        /// ISO 8601 timestamp, e.g. 2026-11-29T12:00:00Z (needs --feature-set)
        #[arg(long, requires = "feature_set")]
        as_of: Option<String>,
    },
    /// Show every stored result for a feature set, newest first
    History {
        feature_set: String,
        #[arg(long)]
        feature: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: i64,
    },
    /// Serve an API to allow data to be accessed via API calls
    Serve {
        #[arg(long, default_value = "127.0.0.1:3000")]
        addr: Option<SocketAddr>,
    },
    /// Serve the old read-only API over the SQLite database (removed in stage 7)
    ServeLegacy {
        #[arg(long, default_value = "127.0.0.1:3000")]
        addr: SocketAddr,
    },
    /// Administration against Postgres
    Admin {
        #[command(subcommand)]
        command: AdminCommand,
    },
}

#[derive(Subcommand)]
pub enum AdminCommand {
    /// Create a workspace and its first API key (the key is printed once)
    CreateWorkspace { name: String },
}
