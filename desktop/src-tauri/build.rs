fn main() {
    // Declaring the command makes Tauri enforce the capability file for it.
    let commands = tauri_build::AppManifest::new().commands(&["ipc_request"]);
    if let Err(error) =
        tauri_build::try_build(tauri_build::Attributes::new().app_manifest(commands))
    {
        println!("cargo::error={error:#}");
    }
}
