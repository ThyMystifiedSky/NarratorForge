fn main() {
    // `pick_folder` is called from the web UI served by the local server, so it needs a
    // permission that a capability can grant to that origin.
    let manifest = tauri_build::AppManifest::new().commands(&[
        "pick_folder",
        "status",
        "connect",
        "use_this_computer",
        "lending",
        "lend",
        "stop_lending",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("failed to run the Tauri build script");
}
