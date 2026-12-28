//! The desktop window. All behaviour lives in `rustraven-runtime`; this crate forwards
//! requests to it.

// Release builds should not open a console window next to the application.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{error::Error, process::ExitCode};

use rustraven_ipc::{ErrorCode, IpcError, Request, Response};
use rustraven_runtime::{
    ConfigStore, DataPaths, Logging, Runtime, live_log, run_proxy_guard, use_proxy_guard,
    wait_for_previous_instance,
};
use tauri::{Manager, RunEvent, State, async_runtime};
use tokio::sync::RwLock;

/// Holds the startup error when RustRaven could not start, so the window can show it.
/// Becomes `None` when the application is closing.
struct Backend(RwLock<Option<Result<Runtime, IpcError>>>);

#[tauri::command]
async fn ipc_request(backend: State<'_, Backend>, request: Request) -> Result<Response, IpcError> {
    match backend.0.read().await.as_ref() {
        Some(Ok(runtime)) => {
            let timer = live_log::RequestTimer::start(&request);
            let result = runtime.handle(request).await;
            timer.finish(result.as_ref().err());
            result
        }
        Some(Err(error)) => Err(error.clone()),
        None => Err(IpcError::new(ErrorCode::Internal, "RustRaven is closing")),
    }
}

async fn start() -> Result<Runtime, Box<dyn Error>> {
    let paths = DataPaths::from_environment()?;
    let config = ConfigStore::open(paths.config_file());
    let logging = Logging::start(&paths.log_dir(), config.current().logging.level);
    Ok(Runtime::start(paths, config, logging).await?)
}

fn main() -> ExitCode {
    if run_proxy_guard() {
        return ExitCode::SUCCESS;
    }
    use_proxy_guard();
    wait_for_previous_instance();
    live_log::start();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let runtime = async_runtime::block_on(start())
                .map_err(|error| IpcError::new(ErrorCode::Startup, error));
            app.manage(Backend(RwLock::new(Some(runtime))));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![ipc_request])
        .build(tauri::generate_context!());

    let app = match app {
        Ok(app) => app,
        Err(error) => {
            eprintln!("could not create the RustRaven window: {error}");
            return ExitCode::FAILURE;
        }
    };
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            async_runtime::block_on(async {
                let backend = app.state::<Backend>().0.write().await.take();
                if let Some(Ok(runtime)) = backend
                    && let Err(error) = runtime.shutdown().await
                {
                    eprintln!("{error}");
                }
            });
        }
    });
    ExitCode::SUCCESS
}
