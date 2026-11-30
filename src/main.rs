use anyhow::Result;
use clap::Parser;
use snapshot::cli::{Cli, Command};
use snapshot::db::Db;
use snapshot::{api, command};
use std::process::ExitCode;

async fn run(cli: Cli) -> Result<bool> {
    match cli.command {
        Command::Plan { file, contract } => command::plan(&contract, &file).await.map(|_| true),
        Command::Validate {
            file,
            contract,
            show_sql,
        } => {
            let db = Db::connect(&cli.db).await?;
            command::validate(&contract, &file, show_sql, &db).await
        }
        Command::Execute { file, contract } => {
            let db = Db::connect(&cli.db).await?;
            command::execute(&contract, &file, &db).await
        }
        Command::Status { feature_set, as_of } => {
            let db = Db::connect(&cli.db).await?;
            command::status(&db, feature_set.as_deref(), as_of.as_deref())
                .await
                .map(|_| true)
        }
        Command::History {
            feature_set,
            feature,
            limit,
        } => {
            let db = Db::connect(&cli.db).await?;
            command::history(&db, &feature_set, feature.as_deref(), limit)
                .await
                .map(|_| true)
        }
        Command::Serve { addr } => {
            let db = Db::connect(&cli.db).await?;
            api::serve(db, addr).await.map(|_| true)
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1), // rules failed
        Err(e) => {
            eprintln!("Error: {e:#}");
            ExitCode::from(2) // couldn't run
        }
    }
}
