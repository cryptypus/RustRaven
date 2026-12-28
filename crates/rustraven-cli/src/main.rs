//! `rustraven <command>`: the commands of the Terminal panel, for scripts.
//!
//! It opens the same database as the desktop application and uses the same code. It does
//! not record events itself.

use std::{error::Error, process::ExitCode};

use rustraven_ipc::{ConsoleRequest, Request, Response};
use rustraven_runtime::{ConfigStore, DataPaths, Logging, Runtime};

async fn run(line: String) -> Result<bool, Box<dyn Error>> {
    let paths = DataPaths::from_environment()?;
    let mut config = ConfigStore::open(paths.config_file());
    if let Some(problem) = config.problem() {
        eprintln!("Using default settings: {problem}");
    }
    let logging = Logging::start(&paths.log_dir(), config.current().logging.level);
    config.disable_collection();
    let runtime = Runtime::start(paths, config, logging).await?;
    let answer = runtime
        .handle(Request::ConsoleRun(ConsoleRequest { line }))
        .await;
    runtime.shutdown().await?;
    match answer {
        Ok(Response::ConsoleRun(output)) if output.success => println!("{}", output.text),
        Ok(Response::ConsoleRun(output)) => {
            eprintln!("{}", output.text);
            return Ok(false);
        }
        Ok(_) => return Err("unexpected answer".into()),
        Err(error) => return Err(error.message.into()),
    }
    Ok(true)
}

/// Exit codes: 0 for success, 1 when the command failed, 2 when RustRaven could not start.
#[tokio::main]
async fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let line = match arguments.first().map(String::as_str) {
        None | Some("--help" | "-h") => "help".to_owned(),
        Some("--version" | "-V") => {
            println!("rustraven {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(_) => arguments.join(" "),
    };
    match run(line).await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
