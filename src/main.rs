use clap::Parser;
use snapshot::cli::{Cli, Command};
use snapshot::command;
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Plan { file, contract } => command::plan(&contract, &file).await.map(|_| true),
        Command::Validate {
            file,
            contract,
            show_sql,
        } => command::validate(&contract, &file, show_sql).await,
        Command::Execute { file, contract } => command::execute(&contract, &file).await,
    };

    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1), // rules failed
        Err(e) => {
            eprintln!("Error: {e:#}");
            ExitCode::from(2) // couldn't run
        }
    }
}
