//! Agent Ledger desktop shell.
//! The webview has no filesystem or shell capability. File reads happen here.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

use std::sync::Mutex;

use agent_ledger_desktop::default_db_path;
use ledger_core::Store;

pub struct DesktopState {
    store: Mutex<Store>,
}

fn main() {
    let store = Store::open(&default_db_path()).unwrap_or_else(|error| {
        eprintln!("无法打开本地账本：{error}");
        std::process::exit(1);
    });
    tauri::Builder::default()
        .manage(DesktopState {
            store: Mutex::new(store),
        })
        .invoke_handler(tauri::generate_handler![
            commands::workbench,
            commands::request_page,
            commands::inspect_request,
            commands::refresh_sources,
            commands::save_settings,
            commands::discover_sources,
            commands::load_fixtures,
            commands::locate_source,
        ])
        .run(tauri::generate_context!())
        .unwrap_or_else(|error| {
            eprintln!("无法打开窗口：{error}");
            std::process::exit(1);
        });
}
