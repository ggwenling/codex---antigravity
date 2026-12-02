fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&[
        "workbench",
        "request_page",
        "inspect_request",
        "refresh_sources",
        "save_settings",
        "discover_sources",
        "load_fixtures",
        "locate_source",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri-build");
}
