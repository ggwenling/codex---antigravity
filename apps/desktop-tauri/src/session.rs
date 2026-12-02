//! Scan roots and assemble one workbench snapshot. Prices stay inside ledger-core.

use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

use chrono::Utc;
use ledger_core::{PeriodQuery, RequestListQuery, Store};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::bounds;
use crate::present::{self, BreakdownView, HeatView, QuotaLane, TrendPoint};

#[derive(Debug)]
pub enum SessionError {
    Ledger(ledger_core::Error),
    Message(String),
}

impl From<ledger_core::Error> for SessionError {
    fn from(value: ledger_core::Error) -> Self {
        Self::Ledger(value)
    }
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ledger(error) => write!(formatter, "{error}"),
            Self::Message(message) => write!(formatter, "{message}"),
        }
    }
}

pub type SessionResult<T> = Result<T, SessionError>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsDraft {
    pub timezone: String,
    pub wsl_enabled: bool,
    pub codex_roots: Vec<String>,
    pub antigravity_roots: Vec<String>,
    pub appearance: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub timezone: String,
    pub wsl_enabled: bool,
    pub codex_roots: Vec<String>,
    pub antigravity_roots: Vec<String>,
    pub appearance: String,
    pub fixtures_available: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Workbench {
    pub revision: u64,
    pub as_of_utc_ms: i64,
    pub settings: SettingsView,
    pub summary: ledger_core::PeriodSummary,
    pub trend: Vec<TrendPoint>,
    pub breakdowns: BreakdownView,
    pub heatmap: HeatView,
    pub quotas: Vec<QuotaLane>,
    pub warnings: Vec<String>,
    pub notices: Vec<String>,
    pub incomplete_files: u64,
    pub source_files: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerRow {
    #[serde(flatten)]
    pub row: ledger_core::RequestRow,
    pub local_time: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerPage {
    pub as_of_utc_ms: i64,
    pub rows: Vec<LedgerRow>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InspectorView {
    #[serde(flatten)]
    pub detail: ledger_core::Inspector,
    pub local_time: String,
    pub source_path: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocateResult {
    pub path: String,
    pub opened: bool,
}

pub fn default_db_path() -> PathBuf {
    if let Some(path) = env::var_os("AGENT_LEDGER_DB").filter(|value| !value.is_empty()) {
        return PathBuf::from(path);
    }
    if cfg!(windows) {
        if let Some(appdata) = env::var_os("APPDATA").filter(|value| !value.is_empty()) {
            return PathBuf::from(appdata)
                .join("agent-ledger")
                .join("ledger.sqlite3");
        }
    } else if let Some(home) = env::var_os("HOME").filter(|value| !value.is_empty()) {
        let base = env::var_os("XDG_DATA_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(&home).join(".local").join("share"));
        return base.join("agent-ledger").join("ledger.sqlite3");
    }
    PathBuf::from("ledger.sqlite3")
}

pub fn workbench(
    store: &mut Store,
    period: &str,
    tools: &[String],
    as_of_utc_ms: Option<i64>,
) -> SessionResult<Workbench> {
    let settings = load_settings(store)?;
    let (warnings_src, notices) = split_notes(&load_text_list(store, "last_diagnostics")?);
    let (source_files, incomplete_files, revision) = counts(store)?;
    let now = Utc::now().timestamp_millis();
    let as_of = bounds::resolve_as_of(as_of_utc_ms, now).map_err(SessionError::Message)?;
    let tools = bounds::tools(tools).map_err(SessionError::Message)?;
    let period = bounds::period(period).map_err(SessionError::Message)?;
    let query = PeriodQuery {
        period,
        as_of_utc_ms: as_of,
        tools: tools.clone(),
    };
    let summary = store.period_summary(&query)?;
    let trend = present::present_trend(store.trend(&query)?);
    let breakdowns = present::present_breakdowns(store.breakdowns(&query)?);
    let heatmap = present::present_heat(store.heatmap_for(as_of, &tools)?);
    let quotas = present::present_quotas(store.quotas(None)?, as_of);
    let mut warnings = record_warnings(&summary, incomplete_files);
    warnings.extend(warnings_src);
    Ok(Workbench {
        revision,
        as_of_utc_ms: as_of,
        settings,
        summary,
        trend,
        breakdowns,
        heatmap,
        quotas,
        warnings,
        notices,
        incomplete_files,
        source_files,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn list_page(
    store: &Store,
    as_of_utc_ms: i64,
    limit: u32,
    cursor: Option<&str>,
    tools: &[String],
    local_day: Option<&str>,
    from_day: Option<&str>,
    to_day: Option<&str>,
    keyword: Option<&str>,
) -> SessionResult<LedgerPage> {
    let now = Utc::now().timestamp_millis();
    let as_of = bounds::resolve_as_of(Some(as_of_utc_ms), now).map_err(SessionError::Message)?;
    let page = store.list_requests(&RequestListQuery {
        as_of_utc_ms: as_of,
        limit: bounds::page_limit(limit),
        cursor: bounds::cursor(cursor).map_err(SessionError::Message)?,
        tools: bounds::tools(tools).map_err(SessionError::Message)?,
        models: Vec::new(),
        statuses: Vec::new(),
        local_day: bounds::local_day(local_day).map_err(SessionError::Message)?,
        from_day: bounds::local_day(from_day).map_err(SessionError::Message)?,
        to_day: bounds::local_day(to_day).map_err(SessionError::Message)?,
        keyword: bounds::keyword(keyword).map_err(SessionError::Message)?,
    })?;
    let tz = store.timezone();
    let rows = page
        .rows
        .into_iter()
        .map(|row| {
            let local_time = present::clock(tz, row.ts_utc_ms);
            LedgerRow { row, local_time }
        })
        .collect();
    Ok(LedgerPage {
        as_of_utc_ms: page.as_of_utc_ms,
        rows,
        next_cursor: page.next_cursor,
    })
}

pub fn inspect_one(
    store: &Store,
    event_uid: &str,
    as_of_utc_ms: i64,
) -> SessionResult<Option<InspectorView>> {
    bounds::event_uid(event_uid).map_err(SessionError::Message)?;
    let now = Utc::now().timestamp_millis();
    let as_of = bounds::resolve_as_of(Some(as_of_utc_ms), now).map_err(SessionError::Message)?;
    let Some(detail) = store.inspect(event_uid, as_of)? else {
        return Ok(None);
    };
    let local_time = present::clock(store.timezone(), detail.row.ts_utc_ms);
    let source_path = Path::new(&detail.source_root)
        .join(&detail.source_rel_path)
        .display()
        .to_string();
    Ok(Some(InspectorView {
        detail,
        local_time,
        source_path,
    }))
}

pub fn refresh(store: &mut Store) -> SessionResult<()> {
    let settings = load_settings(store)?;
    let mut notes = Vec::new();
    if settings.wsl_enabled {
        let found = collector_codex::discover_codex_roots();
        notes.extend(found.diagnostics);
        for root in found.roots.into_iter().filter(|root| root.origin == "wsl") {
            scan_codex(store, &root.path, &mut notes)?;
        }
        let brains = collector_antigravity::discover_brain_roots();
        notes.extend(brains.diagnostics);
        for root in brains.roots.into_iter().filter(|root| root.origin == "wsl") {
            scan_brain(store, &root.path, &mut notes)?;
        }
    }
    for root in &settings.codex_roots {
        scan_codex(store, Path::new(root), &mut notes)?;
    }
    for root in &settings.antigravity_roots {
        scan_brain(store, Path::new(root), &mut notes)?;
    }
    dedup(&mut notes);
    notes.truncate(40);
    save_text_list(store, "last_diagnostics", &notes)?;
    Ok(())
}

pub fn save_settings(store: &mut Store, draft: SettingsDraft) -> SessionResult<()> {
    let appearance = bounds::appearance(&draft.appearance).map_err(SessionError::Message)?;
    let codex_roots = bounds::roots(&draft.codex_roots).map_err(SessionError::Message)?;
    let antigravity_roots =
        bounds::roots(&draft.antigravity_roots).map_err(SessionError::Message)?;
    if store.timezone_name() != draft.timezone {
        store.set_timezone(&draft.timezone)?;
    }
    let conn = store.connection();
    meta_set(
        conn,
        "wsl_enabled",
        if draft.wsl_enabled { "1" } else { "0" },
    )?;
    meta_set(conn, "appearance", appearance)?;
    meta_set(
        conn,
        "codex_roots",
        &serde_json::to_string(&codex_roots)
            .map_err(|error| SessionError::Message(error.to_string()))?,
    )?;
    meta_set(
        conn,
        "antigravity_roots",
        &serde_json::to_string(&antigravity_roots)
            .map_err(|error| SessionError::Message(error.to_string()))?,
    )?;
    Ok(())
}

pub fn discover_and_scan(store: &mut Store) -> SessionResult<Vec<String>> {
    let mut settings = load_settings(store)?;
    let mut added = Vec::new();
    let codex = collector_codex::discover_codex_roots();
    for root in codex.roots {
        if root.origin == "wsl" && !settings.wsl_enabled {
            continue;
        }
        if root.path.is_dir() {
            push_added(&mut settings.codex_roots, &mut added, &root.path);
        }
    }
    let brains = collector_antigravity::discover_brain_roots();
    for root in brains.roots {
        if root.origin == "wsl" && !settings.wsl_enabled {
            continue;
        }
        if root.path.is_dir() {
            push_added(&mut settings.antigravity_roots, &mut added, &root.path);
        }
    }
    write_roots(store, &settings.codex_roots, &settings.antigravity_roots)?;
    refresh(store)?;
    if added.is_empty() {
        return Err(SessionError::Message(
            "没有发现已存在的 Codex 或 Antigravity 目录。可以手动添加路径，或载入随附示例。".into(),
        ));
    }
    Ok(added)
}

pub fn load_fixtures(store: &mut Store) -> SessionResult<()> {
    let (codex, brain) = fixture_pair().ok_or_else(|| {
        SessionError::Message(
            "随附示例不在这个构建目录里。请从源码目录运行，或手动添加日志路径。".into(),
        )
    })?;
    let mut settings = load_settings(store)?;
    push_unique(&mut settings.codex_roots, &codex);
    push_unique(&mut settings.antigravity_roots, &brain);
    write_roots(store, &settings.codex_roots, &settings.antigravity_roots)?;
    refresh(store)
}

pub fn locate(store: &Store, event_uid: &str, as_of_utc_ms: i64) -> SessionResult<LocateResult> {
    let view = inspect_one(store, event_uid, as_of_utc_ms)?
        .ok_or_else(|| SessionError::Message("这条请求不在当前快照里。".into()))?;
    let root = PathBuf::from(&view.detail.source_root);
    let path = root.join(&view.detail.source_rel_path);
    if path.file_name().and_then(|name| name.to_str()) == Some("auth.json") {
        return Err(SessionError::Message("不会打开 auth.json。".into()));
    }
    let root_canon = root
        .canonicalize()
        .map_err(|_| SessionError::Message(format!("来源目录不存在：{}", root.display())))?;
    let file_canon = path
        .canonicalize()
        .map_err(|_| SessionError::Message(format!("来源文件不存在：{}", path.display())))?;
    if !file_canon.starts_with(&root_canon) {
        return Err(SessionError::Message(
            "来源文件不在记录的扫描根目录内。".into(),
        ));
    }
    let parent = file_canon.parent().unwrap_or(file_canon.as_path());
    let opened = open_folder(parent);
    Ok(LocateResult {
        path: file_canon.display().to_string(),
        opened,
    })
}

fn load_settings(store: &mut Store) -> SessionResult<SettingsView> {
    let timezone = store.timezone_name().to_owned();
    let conn = store.connection();
    let wsl_enabled = meta_get(conn, "wsl_enabled")?.unwrap_or_else(|| "1".into()) != "0";
    let appearance = meta_get(conn, "appearance")?.unwrap_or_else(|| "system".into());
    let appearance = bounds::appearance(&appearance).unwrap_or("system");
    Ok(SettingsView {
        timezone,
        wsl_enabled,
        codex_roots: json_list(&meta_get(conn, "codex_roots")?.unwrap_or_else(|| "[]".into())),
        antigravity_roots: json_list(
            &meta_get(conn, "antigravity_roots")?.unwrap_or_else(|| "[]".into()),
        ),
        appearance: appearance.to_owned(),
        fixtures_available: fixture_pair().is_some(),
    })
}

fn write_roots(store: &mut Store, codex: &[String], antigravity: &[String]) -> SessionResult<()> {
    let codex = bounds::roots(codex).map_err(SessionError::Message)?;
    let antigravity = bounds::roots(antigravity).map_err(SessionError::Message)?;
    let conn = store.connection();
    meta_set(
        conn,
        "codex_roots",
        &serde_json::to_string(&codex).map_err(|error| SessionError::Message(error.to_string()))?,
    )?;
    meta_set(
        conn,
        "antigravity_roots",
        &serde_json::to_string(&antigravity)
            .map_err(|error| SessionError::Message(error.to_string()))?,
    )?;
    Ok(())
}

fn scan_codex(store: &mut Store, path: &Path, notes: &mut Vec<String>) -> SessionResult<()> {
    let report = collector_codex::ingest_codex(store, path)?;
    notes.extend(report.diagnostics);
    Ok(())
}

fn scan_brain(store: &mut Store, path: &Path, notes: &mut Vec<String>) -> SessionResult<()> {
    let report = collector_antigravity::ingest_brain(store, path)?;
    notes.extend(report.diagnostics);
    Ok(())
}

fn counts(store: &mut Store) -> SessionResult<(u64, u64, u64)> {
    let conn = store.connection();
    let source_files: i64 = conn
        .query_row("SELECT COUNT(*) FROM source_files", [], |row| row.get(0))
        .map_err(ledger_core::Error::from)?;
    let incomplete: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM source_files WHERE is_incomplete != 0",
            [],
            |row| row.get(0),
        )
        .map_err(ledger_core::Error::from)?;
    let revision: String = conn
        .query_row("SELECT value FROM meta WHERE key = 'revision'", [], |row| {
            row.get(0)
        })
        .unwrap_or_else(|_| "0".into());
    Ok((
        u64::try_from(source_files).unwrap_or(0),
        u64::try_from(incomplete).unwrap_or(0),
        revision.parse().unwrap_or(0),
    ))
}

fn record_warnings(summary: &ledger_core::PeriodSummary, incomplete_files: u64) -> Vec<String> {
    let mut warnings = Vec::new();
    if summary.unpriced_requests > 0 {
        warnings.push(format!(
            "{} 条请求没有可用单价，费用显示为未定价。",
            summary.unpriced_requests
        ));
    }
    if summary.uncertain_requests > 0 {
        warnings.push(format!(
            "{} 条请求的去重关系不确定。",
            summary.uncertain_requests
        ));
    }
    if summary.total_only_requests > 0 {
        warnings.push(format!(
            "{} 条请求只有合计 Token，没有分项。",
            summary.total_only_requests
        ));
    }
    if incomplete_files > 0 {
        warnings.push(format!(
            "{incomplete_files} 个日志文件还不完整（末尾半行或无法解码）。下一轮刷新会从上次偏移继续。"
        ));
    }
    warnings
}

fn split_notes(notes: &[String]) -> (Vec<String>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut notices = Vec::new();
    for note in notes {
        if note.contains("已跳过") || note.contains("不阻断") {
            notices.push(note.clone());
        } else {
            warnings.push(note.clone());
        }
    }
    (warnings, notices)
}

fn load_text_list(store: &mut Store, key: &str) -> SessionResult<Vec<String>> {
    let conn = store.connection();
    Ok(json_list(
        &meta_get(conn, key)?.unwrap_or_else(|| "[]".into()),
    ))
}

fn save_text_list(store: &mut Store, key: &str, values: &[String]) -> SessionResult<()> {
    let conn = store.connection();
    meta_set(
        conn,
        key,
        &serde_json::to_string(values).map_err(|error| SessionError::Message(error.to_string()))?,
    )?;
    Ok(())
}

fn json_list(value: &str) -> Vec<String> {
    serde_json::from_str(value).unwrap_or_default()
}

fn meta_get(conn: &rusqlite::Connection, key: &str) -> SessionResult<Option<String>> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
        row.get(0)
    })
    .optional()
    .map_err(ledger_core::Error::from)
    .map_err(SessionError::from)
}

fn meta_set(conn: &rusqlite::Connection, key: &str, value: &str) -> SessionResult<()> {
    conn.execute(
        "INSERT INTO meta(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(ledger_core::Error::from)?;
    Ok(())
}

fn fixture_pair() -> Option<(String, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let codex = root.join("codex");
    let brain = root.join("antigravity-brain");
    if codex.is_dir() && brain.is_dir() {
        Some((
            codex.to_string_lossy().into_owned(),
            brain.to_string_lossy().into_owned(),
        ))
    } else {
        None
    }
}

fn push_unique(values: &mut Vec<String>, path: &str) {
    if !values.iter().any(|existing| existing == path) {
        values.push(path.to_owned());
    }
}

fn push_added(values: &mut Vec<String>, added: &mut Vec<String>, path: &Path) {
    let text = path.to_string_lossy().into_owned();
    if !values.iter().any(|existing| existing == &text) {
        values.push(text.clone());
        added.push(text);
    }
}

fn dedup(values: &mut Vec<String>) {
    let mut seen = Vec::new();
    values.retain(|value| {
        if seen.iter().any(|existing: &String| existing == value) {
            false
        } else {
            seen.push(value.clone());
            true
        }
    });
}

fn open_folder(path: &Path) -> bool {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("explorer");
        command.arg(path);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(path);
        command
    };
    command.spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixtures_keep_codex_prices_and_antigravity_activity() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("ledger.sqlite3")).unwrap();
        load_fixtures(&mut store).unwrap();
        let view = workbench(&mut store, "all", &[], None).unwrap();
        assert!(view.summary.requests > 10);
        assert!(view.summary.unpriced_requests >= 1);
        assert!(view.summary.activity_only_requests >= 1);
        assert!(view.summary.estimated_cost_usd.unwrap() > 0.0);
        assert_ne!(view.summary.cost_label, "$0.00");
        assert_ne!(view.summary.cost_label, "未定价");
        assert_eq!(view.heatmap.cells.len(), 371);
        assert_eq!(view.heatmap.week_starts_on, "monday");
        let codex = view
            .quotas
            .iter()
            .find(|lane| lane.tool == "codex")
            .unwrap();
        assert_eq!(codex.freshness, "stale");
        assert!(codex.freshness_label.contains("快照"));
        assert!(!codex.freshness_label.contains("实时"));
        assert!(codex
            .buckets
            .iter()
            .any(|bucket| bucket.remaining_text == "剩 78%"));
        let anti = view
            .quotas
            .iter()
            .find(|lane| lane.tool == "antigravity")
            .unwrap();
        assert!(anti.buckets.is_empty());
        assert_eq!(anti.freshness, "none");
        let page = list_page(
            &store,
            view.as_of_utc_ms,
            80,
            None,
            &[],
            None,
            None,
            None,
            None,
        )
        .unwrap();
        assert!(page.rows.iter().any(|row| row.row.cost.label == "未定价"));
        assert!(page.rows.iter().any(|row| row.row.tool == "antigravity"
            && row.row.cost.label == "—"
            && row.row.total_tokens == 0));
        store
            .connection()
            .execute_batch("PRAGMA wal_checkpoint(FULL)")
            .unwrap();
        let bytes = std::fs::read(dir.path().join("ledger.sqlite3")).unwrap();
        for secret in [
            b"secret-prompt-do-not-store".as_slice(),
            b"super-secret-codex-password-do-not-store".as_slice(),
            b"user@example.test".as_slice(),
        ] {
            assert!(
                !bytes.windows(secret.len()).any(|window| window == secret),
                "{}",
                String::from_utf8_lossy(secret)
            );
        }
    }
}
