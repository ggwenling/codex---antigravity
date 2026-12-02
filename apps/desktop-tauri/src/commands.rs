//! IPC surface. Every command checks the window origin, then calls the session layer.

use tauri::{AppHandle, Emitter, State, WebviewWindow};

use agent_ledger_desktop::{
    discover_and_scan as discover_session, inspect_one, list_page, load_fixtures as load_sample,
    locate as locate_file, refresh as refresh_session, save_settings as persist_settings,
    trusted_shell_url, workbench as load_workbench, InspectorView, LedgerPage, LocateResult,
    SettingsDraft, Workbench,
};

use crate::DesktopState;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ViewArgs {
    period: String,
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default)]
    as_of_utc_ms: Option<i64>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PageArgs {
    as_of_utc_ms: i64,
    #[serde(default = "default_limit")]
    limit: u32,
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default)]
    local_day: Option<String>,
    #[serde(default)]
    from_day: Option<String>,
    #[serde(default)]
    to_day: Option<String>,
    #[serde(default)]
    keyword: Option<String>,
}

fn default_limit() -> u32 {
    80
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InspectArgs {
    event_uid: String,
    as_of_utc_ms: i64,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SaveArgs {
    settings: SettingsDraft,
    view: ViewArgs,
}

fn trusted(window: &WebviewWindow) -> Result<(), String> {
    let url = window.url().map_err(|error| error.to_string())?;
    if trusted_shell_url(&url) {
        Ok(())
    } else {
        Err(format!("拒绝不受信任的窗口来源 {url}"))
    }
}

fn lock<'a>(
    state: &'a State<'a, DesktopState>,
) -> Result<std::sync::MutexGuard<'a, ledger_core::Store>, String> {
    state
        .store
        .lock()
        .map_err(|_| "账本正被占用，请重试。".to_owned())
}

fn emit_revision(app: &AppHandle, view: &Workbench) {
    let _ = app.emit(
        "ledger-updated",
        serde_json::json!({
            "revision": view.revision,
            "affectedDays": []
        }),
    );
}

#[tauri::command]
pub fn workbench(
    window: WebviewWindow,
    state: State<DesktopState>,
    args: ViewArgs,
) -> Result<Workbench, String> {
    trusted(&window)?;
    let mut store = lock(&state)?;
    load_workbench(&mut store, &args.period, &args.tools, args.as_of_utc_ms)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn request_page(
    window: WebviewWindow,
    state: State<DesktopState>,
    args: PageArgs,
) -> Result<LedgerPage, String> {
    trusted(&window)?;
    let store = lock(&state)?;
    list_page(
        &store,
        args.as_of_utc_ms,
        args.limit,
        args.cursor.as_deref(),
        &args.tools,
        args.local_day.as_deref(),
        args.from_day.as_deref(),
        args.to_day.as_deref(),
        args.keyword.as_deref(),
    )
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn inspect_request(
    window: WebviewWindow,
    state: State<DesktopState>,
    args: InspectArgs,
) -> Result<Option<InspectorView>, String> {
    trusted(&window)?;
    let store = lock(&state)?;
    inspect_one(&store, &args.event_uid, args.as_of_utc_ms).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn refresh_sources(
    app: AppHandle,
    window: WebviewWindow,
    state: State<DesktopState>,
    args: ViewArgs,
) -> Result<Workbench, String> {
    trusted(&window)?;
    let mut store = lock(&state)?;
    refresh_session(&mut store).map_err(|error| error.to_string())?;
    let view = load_workbench(&mut store, &args.period, &args.tools, None)
        .map_err(|error| error.to_string())?;
    emit_revision(&app, &view);
    Ok(view)
}

#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    window: WebviewWindow,
    state: State<DesktopState>,
    args: SaveArgs,
) -> Result<Workbench, String> {
    trusted(&window)?;
    let mut store = lock(&state)?;
    persist_settings(&mut store, args.settings).map_err(|error| error.to_string())?;
    let view = load_workbench(
        &mut store,
        &args.view.period,
        &args.view.tools,
        args.view.as_of_utc_ms,
    )
    .map_err(|error| error.to_string())?;
    emit_revision(&app, &view);
    Ok(view)
}

#[tauri::command]
pub fn discover_sources(
    app: AppHandle,
    window: WebviewWindow,
    state: State<DesktopState>,
    args: ViewArgs,
) -> Result<Workbench, String> {
    trusted(&window)?;
    let mut store = lock(&state)?;
    discover_session(&mut store).map_err(|error| error.to_string())?;
    let view = load_workbench(&mut store, &args.period, &args.tools, None)
        .map_err(|error| error.to_string())?;
    emit_revision(&app, &view);
    Ok(view)
}

#[tauri::command]
pub fn load_fixtures(
    app: AppHandle,
    window: WebviewWindow,
    state: State<DesktopState>,
    args: ViewArgs,
) -> Result<Workbench, String> {
    trusted(&window)?;
    let mut store = lock(&state)?;
    load_sample(&mut store).map_err(|error| error.to_string())?;
    let view = load_workbench(&mut store, &args.period, &args.tools, None)
        .map_err(|error| error.to_string())?;
    emit_revision(&app, &view);
    Ok(view)
}

#[tauri::command]
pub fn locate_source(
    window: WebviewWindow,
    state: State<DesktopState>,
    args: InspectArgs,
) -> Result<LocateResult, String> {
    trusted(&window)?;
    let store = lock(&state)?;
    locate_file(&store, &args.event_uid, args.as_of_utc_ms).map_err(|error| error.to_string())
}
