use anyhow::Result;
use clap::Parser;
// use snapshot_api::AppState;
use snapshot_cli::cli::{Cli, Command};
use snapshot_cli::db::Db;
use snapshot_cli::{command, legacy_api};
use snapshot_store::{AppConfig, Storage, pg};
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
        // Command::ServeLegacy { addr } => {
        //     let db = Db::connect(&cli.db).await?;
        //     legacy_api::serve(db, addr).await.map(|_| true)
        // }
        Command::Serve { addr } => {
            println!("{addr}");
            Ok(true)
            // let cfg = AppConfig::from_env()?;
            // let pool = pg::connect(&cfg.database_url).await?;
            // let state = AppState {
            //     pg: pool,
            //     storage: Storage::new(&cfg)?,
            // };
            // snapshot_api::serve(state, addr.unwrap_or(cfg.bind_addr))
            //     .await
            //     .map(|_| true)
        } // Command::Admin { command } => match command {
          //     AdminCommand::CreateWorkspace { name } => {
          //         let cfg = AppConfig::from_env()?;
          //         let pool = pg::connect(&cfg.database_url).await?;
          //         let (ws, key) = api_keys::create_workspace_with_key(&pool, &name).await?;
          //         println!("Workspace: {} ({})", ws.name, ws.id);
          //         println!("API key:   {key}");
          //         println!("Store this key now. It cannot be shown again.");
          //         Ok(true)
          //     }
          // },
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    // Load .env if present so `cargo run -- serve` just works.
    let _ = dotenvy::dotenv();
    match run(Cli::parse()).await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1), // rules failed
        Err(e) => {
            eprintln!("Error: {e:#}");
            ExitCode::from(2) // couldn't run
        }
    }
}
