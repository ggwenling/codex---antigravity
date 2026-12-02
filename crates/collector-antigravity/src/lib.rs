//! Read-only Antigravity transcript collector.
//!
//! Official status-line docs name the transcript path but do not specify per-request
//! token fields inside `transcript.jsonl`. This collector records session activity
//! only (`token_completeness = activity_only`). It does not invent token counts or
//! cost, and it does not write CLI config. See `docs/antigravity-schema-checklist.md`.

use std::{
    env, fs,
    io::{BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use chrono::{DateTime, Utc};
use ledger_core::{
    head_tail_anchor, open_shared_read, NewRequest, NormalizedTokens, SourceFileDraft, Store,
};
use serde::Deserialize;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AntigravityRoot {
    pub path: PathBuf,
    pub origin: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct AntigravityDiscovery {
    pub roots: Vec<AntigravityRoot>,
    pub diagnostics: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub files: u64,
    pub events: u64,
    pub incomplete_files: u64,
    pub affected_days: Vec<String>,
    pub diagnostics: Vec<String>,
}

#[derive(Deserialize)]
struct TranscriptLine {
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    timestamp: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    step_index: Option<i64>,
}

pub fn discover_brain_roots() -> AntigravityDiscovery {
    let mut found = AntigravityDiscovery::default();
    if let Some(explicit) = env::var_os("ANTIGRAVITY_BRAIN").filter(|value| !value.is_empty()) {
        found.roots.push(AntigravityRoot {
            path: PathBuf::from(explicit),
            origin: "env",
        });
    } else if let Some(home) = user_home() {
        found.roots.push(AntigravityRoot {
            path: home.join(".gemini").join("antigravity").join("brain"),
            origin: "native",
        });
    } else {
        found
            .diagnostics
            .push("没有用户主目录，跳过本机 Antigravity brain。".to_owned());
    }
    let (homes, diagnostics) = ledger_core::discover_wsl_homes();
    found.diagnostics.extend(diagnostics);
    for home in homes {
        found.roots.push(AntigravityRoot {
            path: home
                .unc_home
                .join(".gemini")
                .join("antigravity")
                .join("brain"),
            origin: "wsl",
        });
    }
    found
}

fn user_home() -> Option<PathBuf> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn ingest_brain(store: &mut Store, brain: &Path) -> ledger_core::Result<ScanReport> {
    if !brain.exists() {
        return Ok(ScanReport {
            diagnostics: vec![format!(
                "无法读取 {}，请确认目录存在或 WSL 实例已启动",
                brain.display()
            )],
            ..ScanReport::default()
        });
    }
    let root = brain.to_string_lossy().to_string();
    let brain_buf = brain.to_path_buf();
    let root_for_scan = root.clone();
    let updated = store.transact(move |conn, tz| {
        let mut report_days = Vec::new();
        let entries = match fs::read_dir(&brain_buf) {
            Ok(entries) => entries,
            Err(error) => {
                let _ = error;
                return Ok(report_days);
            }
        };
        for entry in entries.flatten() {
            let transcript = entry
                .path()
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl");
            if !transcript.is_file() {
                continue;
            }
            let session = entry.file_name().to_string_lossy().into_owned();
            let rel = transcript
                .strip_prefix(&brain_buf)
                .unwrap_or(transcript.as_path())
                .to_string_lossy()
                .replace('\\', "/");
            if let Some(day) = ingest_file(conn, tz, &root_for_scan, &rel, &transcript, &session)? {
                report_days.extend(day);
            }
        }
        Ok(report_days)
    })?;
    let (files, events) = {
        let conn = store.connection();
        (count_files(conn, &root)?, count_events(conn, &root)?)
    };
    Ok(ScanReport {
        files,
        events,
        affected_days: updated.affected_days,
        ..ScanReport::default()
    })
}

fn ingest_file(
    conn: &rusqlite::Connection,
    tz: chrono_tz::Tz,
    root: &str,
    rel: &str,
    path: &Path,
    session: &str,
) -> ledger_core::Result<Option<Vec<String>>> {
    let mut file = open_shared_read(path)?;
    let metadata = file.metadata()?;
    let len = metadata.len();
    let previous = load_checkpoint(conn, root, rel)?;
    let mut offset = 0u64;
    if let Some(previous) = &previous {
        let same_size = previous.len == len;
        let anchor_matches = head_tail_anchor(&mut file, previous.offset.min(len))?
            == previous.anchor
            || (previous.offset == 0 && len == 0);
        if same_size && previous.anchor == head_tail_anchor(&mut file, len)? {
            return Ok(None);
        }
        if len > previous.len && previous.offset <= len && anchor_matches {
            offset = previous.offset;
        }
    }
    file.seek(SeekFrom::Start(offset))?;
    let file_id = ledger_core::upsert_source_on(
        conn,
        &SourceFileDraft {
            tool: "antigravity".to_owned(),
            source_root: root.to_owned(),
            rel_path: rel.to_owned(),
            is_compressed: false,
            file_size: i64::try_from(len).unwrap_or(i64::MAX),
            mtime_ns: mtime_of(&metadata),
            head_tail_anchor: head_tail_anchor(&mut file, offset)?,
            byte_offset: i64::try_from(offset).unwrap_or(i64::MAX),
            parser_state: "{}".to_owned(),
            is_incomplete: false,
        },
    )?;
    file.seek(SeekFrom::Start(offset))?;
    let mut reader = BufReader::new(&mut file);
    let mut days = Vec::new();
    let mut incomplete = false;
    let mut consumed = 0u64;
    loop {
        let mut buf = Vec::new();
        let count = reader.read_until(b'\n', &mut buf)?;
        if count == 0 {
            break;
        }
        if !buf.ends_with(b"\n") {
            incomplete = true;
            break;
        }
        let line_at = offset + consumed;
        consumed += count as u64;
        let text = match String::from_utf8(buf) {
            Ok(text) => text,
            Err(_) => {
                incomplete = true;
                continue;
            }
        };
        if text.trim().is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<TranscriptLine>(text.trim_end()) else {
            incomplete = true;
            continue;
        };
        let Some(stamp) = record.created_at.as_deref().or(record.timestamp.as_deref()) else {
            incomplete = true;
            continue;
        };
        let Ok(at) = DateTime::parse_from_rfc3339(stamp) else {
            incomplete = true;
            continue;
        };
        let at = at.with_timezone(&Utc);
        let uid = match record.step_index {
            Some(step) => format!("antigravity:{session}:{step}"),
            None => format!("antigravity:{session}:off:{line_at}"),
        };
        let day = ledger_core::upsert_request_on(
            conn,
            tz,
            &NewRequest {
                event_uid: uid,
                tool: "antigravity".to_owned(),
                account_key: None,
                session_id: session.to_owned(),
                thread_id: None,
                parent_thread_id: None,
                source_file_id: file_id,
                ts_utc_ms: at.timestamp_millis(),
                model_requested: None,
                model_actual: None,
                status: map_status(record.status.as_deref()),
                tokens: NormalizedTokens::activity(),
                duration_ms: None,
                workspace_path: None,
                dedup_shadow_of: None,
                is_uncertain: false,
            },
        )?;
        days.push(day);
    }
    drop(reader);
    let end = offset + consumed;
    let anchor = head_tail_anchor(&mut file, end)?;
    ledger_core::upsert_source_on(
        conn,
        &SourceFileDraft {
            tool: "antigravity".to_owned(),
            source_root: root.to_owned(),
            rel_path: rel.to_owned(),
            is_compressed: false,
            file_size: i64::try_from(len).unwrap_or(i64::MAX),
            mtime_ns: mtime_of(&metadata),
            head_tail_anchor: anchor,
            byte_offset: i64::try_from(end).unwrap_or(i64::MAX),
            parser_state: "{}".to_owned(),
            is_incomplete: incomplete,
        },
    )?;
    Ok(Some(days))
}

fn mtime_of(metadata: &std::fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|instant| instant.duration_since(UNIX_EPOCH).ok())
        .and_then(|duration| i64::try_from(duration.as_nanos()).ok())
        .unwrap_or(0)
}

fn map_status(status: Option<&str>) -> String {
    match status.unwrap_or("").to_ascii_uppercase().as_str() {
        "DONE" | "OK" | "SUCCESS" | "COMPLETED" => "ok".to_owned(),
        "ERROR" | "FAILED" | "FAIL" => "error".to_owned(),
        _ => "partial".to_owned(),
    }
}

struct Checkpoint {
    len: u64,
    offset: u64,
    anchor: String,
}

fn load_checkpoint(
    conn: &rusqlite::Connection,
    root: &str,
    rel: &str,
) -> ledger_core::Result<Option<Checkpoint>> {
    match conn.query_row(
        "SELECT file_size, byte_offset, head_tail_anchor FROM source_files
         WHERE tool = 'antigravity' AND source_root = ?1 AND rel_path = ?2",
        rusqlite::params![root, rel],
        |row| {
            Ok(Checkpoint {
                len: row.get::<_, i64>(0)? as u64,
                offset: row.get::<_, i64>(1)? as u64,
                anchor: row.get(2)?,
            })
        },
    ) {
        Ok(value) => Ok(Some(value)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn count_files(conn: &rusqlite::Connection, root: &str) -> ledger_core::Result<u64> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM source_files WHERE tool = 'antigravity' AND source_root = ?1",
        [root],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(count).unwrap_or(0))
}

fn count_events(conn: &rusqlite::Connection, root: &str) -> ledger_core::Result<u64> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM requests r
         JOIN source_files f ON f.file_id = r.source_file_id
         WHERE r.tool = 'antigravity' AND f.source_root = ?1 AND r.dedup_shadow_of IS NULL",
        [root],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(count).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ledger_core::{Completeness, Period, PeriodQuery, RequestListQuery};

    #[test]
    fn transcript_tokens_are_not_ingested_and_the_tail_resumes() {
        let root = tempfile::tempdir().unwrap();
        let session = root
            .path()
            .join("conv-1")
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&session).unwrap();
        let file = session.join("transcript.jsonl");
        let secret = "PROMPT_SECRET_SHOULD_NOT_LAND";
        let first = format!(
            "{{\"created_at\":\"2026-12-02T02:03:04Z\",\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"step_index\":1,\"content\":\"{secret}\",\"input_tokens\":999,\"cache_read_tokens\":10,\"output_tokens\":20,\"model\":\"gemini-secret\"}}\n"
        );
        let partial = "{\"created_at\":\"2026-12-02T02:04:00Z\",\"status\":\"RUNNING\",\"step_index\":2,\"content\":\"partial";
        fs::write(&file, first.clone() + partial).unwrap();
        let db = root.path().join("ledger.sqlite3");
        let mut store = Store::open(&db).unwrap();
        let report = ingest_brain(&mut store, root.path()).unwrap();
        assert_eq!(report.events, 1);
        assert_eq!(report.files, 1);
        let summary = store
            .period_summary(&PeriodQuery {
                period: Period::All,
                as_of_utc_ms: i64::MAX / 4,
                tools: vec!["antigravity".into()],
            })
            .unwrap();
        assert_eq!(summary.requests, 1);
        assert_eq!(summary.total_tokens, 0);
        assert_eq!(summary.activity_only_requests, 1);
        assert!(summary.estimated_cost_usd.is_none());
        assert_eq!(summary.cost_label, "—");
        assert_eq!(summary.unpriced_requests, 0);
        let page = store
            .list_requests(&RequestListQuery {
                as_of_utc_ms: i64::MAX / 4,
                limit: 10,
                cursor: None,
                tools: vec![],
                models: vec![],
                statuses: vec![],
                local_day: None,
                from_day: None,
                to_day: None,
                keyword: None,
            })
            .unwrap();
        assert_eq!(
            page.rows[0].token_completeness,
            Completeness::ActivityOnly.as_str()
        );
        assert!(page.rows[0].model_actual.is_none());
        assert_eq!(page.rows[0].cost.usd, None);
        assert_ne!(page.rows[0].cost.label, "$0.00");
        store
            .connection()
            .execute_batch("PRAGMA wal_checkpoint(FULL)")
            .unwrap();
        let bytes = fs::read(&db).unwrap();
        assert!(!bytes
            .windows(secret.len())
            .any(|window| window == secret.as_bytes()));

        fs::write(
            &file,
            first
                + "{\"created_at\":\"2026-12-02T02:04:00Z\",\"status\":\"ERROR\",\"step_index\":2}\n",
        )
        .unwrap();
        let report = ingest_brain(&mut store, root.path()).unwrap();
        assert_eq!(report.events, 2);
        let page = store
            .list_requests(&RequestListQuery {
                as_of_utc_ms: i64::MAX / 4,
                limit: 10,
                cursor: None,
                tools: vec![],
                models: vec![],
                statuses: vec!["error".into()],
                local_day: None,
                from_day: None,
                to_day: None,
                keyword: None,
            })
            .unwrap();
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.rows[0].display_status, "error");
    }
}
