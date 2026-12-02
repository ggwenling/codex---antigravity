//! Incremental Codex scan.
//!
//! Checkpoint rules match `person`: resume a plain log only when the creation stamp
//! matches and the head/tail digest of the previous prefix still matches. Compressed
//! logs are reread when the length or stamp changes. A trailing partial line sets
//! `waiting_tail` and is not committed.

use std::{
    collections::BTreeSet,
    fs::{self, Metadata},
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
    time::UNIX_EPOCH,
};

use chrono::{DateTime, FixedOffset, Utc};
use chrono_tz::Tz;
use ledger_core::{
    head_tail_anchor, open_shared_read, rebuild_agg_days, upsert_quota_on, upsert_request_on,
    upsert_source_on, Completeness, NewRequest, NormalizedTokens, QuotaDraft, SourceFileDraft,
    Store,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::parser::{self, Event, Kind, RateLimitSnapshot, RateLimitWindow, ScanError, Tokens};
use crate::project::project_scope;

const BUFFER_BYTES: usize = 64 * 1024;
const MAX_WINDOW_LOG: u32 = 23;

#[derive(Clone, Debug)]
pub struct UsageSummary {
    pub day: String,
    pub time_zone: &'static str,
    pub scanned_at: String,
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_write_input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub requests: u64,
    pub estimated_usd: Option<f64>,
    pub price_version: String,
    pub price_coverage: &'static str,
    pub unpriced_requests: u64,
    pub coverage: &'static str,
    pub incomplete_files: u64,
    pub unresolved_forks: u64,
    pub uncertain_pairs: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub roots_found: bool,
    pub incomplete_files: u64,
    pub affected_days: Vec<String>,
    pub diagnostics: Vec<String>,
}

struct FileOutcome {
    partial: bool,
    days: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Cursor {
    session: String,
    thread: String,
    parent: Option<String>,
    turn: String,
    model: Option<String>,
    workspace: Option<String>,
    #[serde(default)]
    inherited: bool,
    high: Option<Tokens>,
    pending: Option<Pending>,
    #[serde(default)]
    partial: bool,
    #[serde(default)]
    waiting_tail: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Pending {
    key: String,
    session: String,
    turn: String,
    modern: bool,
    usage: Tokens,
    at: i64,
}

#[derive(Serialize, Deserialize)]
struct Persisted {
    stamp: String,
    cursor: Cursor,
}

struct Checkpoint {
    len: u64,
    stamp: String,
    offset: u64,
    anchor: String,
    cursor: Cursor,
}

struct TotalOnlyExtra {
    at: DateTime<Utc>,
    total: u64,
    session: String,
    thread: String,
    model: Option<String>,
    workspace: Option<String>,
}

pub fn ingest_codex(store: &mut Store, root: &Path) -> ledger_core::Result<ScanReport> {
    let tz = store.timezone();
    let report = scan_root(store.connection(), tz, root)?;
    if report.roots_found {
        store.publish(&report.affected_days)?;
    }
    Ok(report)
}

pub fn query_today(
    root: Option<&Path>,
    db: &Path,
    at: DateTime<Utc>,
) -> ledger_core::Result<UsageSummary> {
    let mut result = UsageSummary {
        day: hong_kong_day(at),
        time_zone: "UTC+08:00",
        scanned_at: at.to_rfc3339(),
        input_tokens: 0,
        cached_input_tokens: 0,
        cache_write_input_tokens: 0,
        output_tokens: 0,
        total_tokens: 0,
        requests: 0,
        estimated_usd: None,
        price_version: String::new(),
        price_coverage: "unavailable",
        unpriced_requests: 0,
        coverage: "unavailable",
        incomplete_files: 0,
        unresolved_forks: 0,
        uncertain_pairs: 0,
    };
    let Some(root) = root.and_then(|path| path.canonicalize().ok()) else {
        return Ok(result);
    };
    let mut store = Store::open(db)?;
    let tz = store.timezone();
    let report = scan_root(store.connection(), tz, &root)?;
    result.incomplete_files = report.incomplete_files;
    result.scanned_at = Utc::now().to_rfc3339();
    result.price_version = store.catalog().price_version().to_owned();
    if !report.roots_found && report.incomplete_files == 0 {
        return Ok(result);
    }
    let scope = root.to_string_lossy().to_string();
    let scanned_us = Utc::now().timestamp_micros();
    let mut priced_rows = Vec::new();
    {
        let conn = store.connection();
        result.unresolved_forks = conn.query_row(
            "SELECT COUNT(DISTINCT u.parent) FROM codex_usage AS u
          WHERE u.scope=?1 AND u.day=?2 AND u.at<=?3 AND u.parent IS NOT NULL
            AND u.modern=0 AND u.shadow IS NULL
            AND NOT EXISTS (SELECT 1 FROM codex_threads WHERE scope=u.scope AND thread=u.parent)",
            params![scope, result.day, scanned_us],
            |row| row.get::<_, i64>(0),
        )? as u64;
        result.uncertain_pairs = conn.query_row(
            "SELECT COUNT(*) FROM codex_usage AS record
           JOIN codex_usage AS legacy ON legacy.scope=record.scope AND legacy.session=record.session
                AND legacy.shadow=record.key
          WHERE record.scope=?1 AND record.day=?2 AND record.at<=?3 AND legacy.uncertain=1",
            params![scope, result.day, scanned_us],
            |row| row.get::<_, i64>(0),
        )? as u64;
        let mut statement = conn.prepare(
            "SELECT r.uncached_input, r.cached_input, r.cache_write, r.visible_output, r.reasoning_output,
                    r.total_tokens, r.model_actual, r.token_completeness, r.ts_utc_ms
               FROM requests AS r
               JOIN source_files AS f ON f.file_id = r.source_file_id
              WHERE r.tool = 'codex' AND f.source_root = ?1 AND r.local_day = ?2
                AND r.dedup_shadow_of IS NULL",
        )?;
        let mut rows = statement.query(params![scope, result.day])?;
        while let Some(row) = rows.next()? {
            priced_rows.push((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, i64>(8)?,
            ));
        }
    }
    result.coverage =
        if result.incomplete_files > 0 || result.unresolved_forks > 0 || result.uncertain_pairs > 0
        {
            "partial"
        } else {
            "complete"
        };
    for (uncached, cached, write, visible, reasoning, total, model, completeness, ts) in priced_rows
    {
        result.requests += 1;
        result.total_tokens = result.total_tokens.saturating_add(total.max(0) as u64);
        if completeness == "full" {
            result.input_tokens = result
                .input_tokens
                .saturating_add((uncached + cached + write).max(0) as u64);
            result.cached_input_tokens = result
                .cached_input_tokens
                .saturating_add(cached.max(0) as u64);
            result.cache_write_input_tokens = result
                .cache_write_input_tokens
                .saturating_add(write.max(0) as u64);
            result.output_tokens = result
                .output_tokens
                .saturating_add((visible + reasoning).max(0) as u64);
        }
        let output = visible.saturating_add(reasoning);
        match model.as_deref().and_then(|model| {
            store.catalog().quote_inclusive(
                model,
                ts,
                uncached + cached + write,
                cached,
                write,
                output,
                None,
            )
        }) {
            Some(quote) if completeness == "full" => {
                // person adds a partial cache-write quote into the total and still counts it unpriced.
                if quote.complete || quote.usd > 0.0 {
                    *result.estimated_usd.get_or_insert(0.0) += quote.usd;
                }
                result.unpriced_requests += u64::from(!quote.complete);
            }
            _ => result.unpriced_requests += 1,
        }
    }
    if result.requests == 0 && result.coverage == "complete" {
        result.estimated_usd = Some(0.0);
    }
    if result.estimated_usd.is_some() {
        result.price_coverage = if result.unpriced_requests > 0 || result.coverage != "complete" {
            "partial"
        } else {
            "complete"
        };
    }
    if report.roots_found {
        store.publish(&report.affected_days)?;
    }
    Ok(result)
}

pub fn scan_root(conn: &mut Connection, tz: Tz, root: &Path) -> ledger_core::Result<ScanReport> {
    if !root.exists() {
        return Ok(ScanReport {
            diagnostics: vec![format!(
                "无法读取 {}，请确认目录存在或 WSL 实例已启动",
                root.display()
            )],
            ..ScanReport::default()
        });
    }
    ensure_codex_schema(conn)?;
    let scope = root.to_string_lossy().to_string();
    let mut report = ScanReport::default();
    let mut days = BTreeSet::new();
    for path in [root.join("sessions"), root.join("archived_sessions")] {
        match fs::read_dir(&path) {
            Ok(entries) => {
                report.roots_found = true;
                visit(
                    entries,
                    conn,
                    &scope,
                    root,
                    tz,
                    &mut report.incomplete_files,
                    &mut days,
                )?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                report.incomplete_files += 1;
                report
                    .diagnostics
                    .push(format!("无法读取 {}（{error}）", path.display()));
            }
        }
    }
    report.affected_days = days.into_iter().collect();
    Ok(report)
}

fn visit(
    entries: fs::ReadDir,
    db: &mut Connection,
    scope: &str,
    root: &Path,
    tz: Tz,
    incomplete: &mut u64,
    days: &mut BTreeSet<String>,
) -> ledger_core::Result<()> {
    for entry in entries {
        let Ok(entry) = entry else {
            *incomplete += 1;
            continue;
        };
        let Ok(kind) = entry.file_type() else {
            *incomplete += 1;
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            match fs::read_dir(&path) {
                Ok(children) => visit(children, db, scope, root, tz, incomplete, days)?,
                Err(_) => *incomplete += 1,
            }
        } else if kind.is_file() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name == "auth.json" {
                continue;
            }
            let compressed = name.ends_with(".jsonl.zst");
            if compressed || name.ends_with(".jsonl") {
                let fallback = name.trim_end_matches(".zst");
                let mut scan = scan_file(db, scope, root, &path, fallback, compressed, tz);
                if matches!(&scan, Err(ScanError::Io(error)) if error.kind() == io::ErrorKind::Interrupted)
                {
                    scan = scan_file(db, scope, root, &path, fallback, compressed, tz);
                }
                match scan {
                    Ok(outcome) => {
                        *incomplete += u64::from(outcome.partial);
                        days.extend(outcome.days);
                    }
                    Err(ScanError::Io(_)) => *incomplete += 1,
                    Err(ScanError::Sql(error)) => return Err(error.into()),
                }
            }
        }
    }
    Ok(())
}

fn scan_file(
    db: &mut Connection,
    scope: &str,
    root: &Path,
    path: &Path,
    fallback_session: &str,
    compressed: bool,
    tz: Tz,
) -> Result<FileOutcome, ScanError> {
    let mut file = open_shared_read(path).map_err(ScanError::Io)?;
    let metadata = file.metadata().map_err(ScanError::Io)?;
    let stamp = file_stamp(&metadata);
    let len = metadata.len();
    let rel = rel_path(root, path);
    let mtime_ns = mtime_ns(&metadata);
    let tx = db.transaction().map_err(ScanError::Sql)?;
    let previous = load_checkpoint(&tx, scope, &rel)?;
    let mut offset = 0u64;
    let mut cursor = Cursor {
        session: fallback_session.to_owned(),
        thread: fallback_session.to_owned(),
        ..Cursor::default()
    };
    if let Some(previous) = previous {
        let unchanged = previous.len == len && previous.stamp == stamp;
        let same_creation = previous.stamp.split_once(':').map(|part| part.0)
            == stamp.split_once(':').map(|part| part.0);
        let grown = !compressed
            && same_creation
            && len > previous.len
            && previous.offset <= len
            && head_tail_anchor(&mut file, previous.offset).map_err(ScanError::Io)?
                == previous.anchor;
        if unchanged || grown {
            cursor = previous.cursor;
            if unchanged {
                return Ok(FileOutcome {
                    partial: cursor.partial || cursor.waiting_tail,
                    days: BTreeSet::new(),
                });
            }
            offset = previous.offset;
        }
    }
    let mut extras = Vec::new();
    let (scan, checkpoint_anchor) = if compressed {
        let checkpoint_anchor = head_tail_anchor(&mut file, len).map_err(ScanError::Io)?;
        file.seek(SeekFrom::Start(0)).map_err(ScanError::Io)?;
        let mut decoder = zstd::stream::read::Decoder::new(file).map_err(ScanError::Io)?;
        decoder
            .window_log_max(MAX_WINDOW_LOG)
            .map_err(ScanError::Io)?;
        let mut sink = |event| apply_event(&tx, scope, &rel, &mut cursor, event, &mut extras);
        let scan = parser::scan(
            BufReader::with_capacity(BUFFER_BYTES, decoder),
            true,
            &mut sink,
        )?;
        (scan, checkpoint_anchor)
    } else {
        file.seek(SeekFrom::Start(offset)).map_err(ScanError::Io)?;
        let taken = len.saturating_sub(offset);
        let scan = {
            let reader = BufReader::with_capacity(BUFFER_BYTES, (&mut file).take(taken));
            let mut sink = |event| apply_event(&tx, scope, &rel, &mut cursor, event, &mut extras);
            parser::scan(reader, false, &mut sink)?
        };
        let checkpoint_anchor =
            head_tail_anchor(&mut file, offset + scan.bytes).map_err(ScanError::Io)?;
        (scan, checkpoint_anchor)
    };
    cursor.partial |= scan.partial;
    cursor.waiting_tail = scan.pending;
    let state = serde_json::to_string(&Persisted {
        stamp: stamp.clone(),
        cursor: cursor.clone(),
    })
    .map_err(|error| ScanError::Io(io::Error::new(io::ErrorKind::InvalidData, error)))?;
    let file_id = map_err(upsert_source_on(
        &tx,
        &SourceFileDraft {
            tool: "codex".to_owned(),
            source_root: scope.to_owned(),
            rel_path: rel.clone(),
            is_compressed: compressed,
            file_size: i64::try_from(len).unwrap_or(i64::MAX),
            mtime_ns,
            head_tail_anchor: checkpoint_anchor,
            byte_offset: i64::try_from(offset + scan.bytes).unwrap_or(i64::MAX),
            parser_state: state,
            is_incomplete: cursor.partial || cursor.waiting_tail,
        },
    ))?;
    let mut days = BTreeSet::new();
    for extra in extras {
        let uid = format!(
            "codex-total:{scope}:{}:{}:{}",
            extra.session,
            extra.at.timestamp_micros(),
            extra.total
        );
        let mut tokens = NormalizedTokens::zero(Completeness::TotalOnly);
        tokens.total_tokens = extra.total;
        let day = map_err(upsert_request_on(
            &tx,
            tz,
            &NewRequest {
                event_uid: uid,
                tool: "codex".to_owned(),
                account_key: None,
                session_id: extra.session,
                thread_id: (!extra.thread.is_empty()).then_some(extra.thread),
                parent_thread_id: None,
                source_file_id: file_id,
                ts_utc_ms: extra.at.timestamp_millis(),
                model_requested: None,
                model_actual: extra.model,
                status: "partial".to_owned(),
                tokens,
                duration_ms: None,
                workspace_path: extra.workspace,
                dedup_shadow_of: None,
                is_uncertain: false,
            },
        ))?;
        days.insert(day);
    }
    days.extend(project_scope(&tx, scope, tz)?);
    let day_list = days.iter().cloned().collect::<Vec<_>>();
    map_err(rebuild_agg_days(&tx, &day_list))?;
    tx.commit().map_err(ScanError::Sql)?;
    Ok(FileOutcome {
        partial: cursor.partial || cursor.waiting_tail,
        days,
    })
}

fn apply_event(
    db: &Connection,
    scope: &str,
    origin: &str,
    cursor: &mut Cursor,
    event: Event,
    extras: &mut Vec<TotalOnlyExtra>,
) -> rusqlite::Result<()> {
    if let Some(limits) = &event.rate_limits {
        write_rate_limits(db, event.at, limits)?;
    }
    let at = event.at;
    let (session, thread, turn, key, usage, total, modern, compaction) = match event.kind {
        Kind::RejectedTokens => {
            cursor.partial = true;
            return Ok(());
        }
        Kind::TotalOnly {
            total,
            session_id,
            thread_id,
        } => {
            extras.push(TotalOnlyExtra {
                at,
                total,
                session: session_id.unwrap_or_else(|| cursor.session.clone()),
                thread: thread_id.unwrap_or_else(|| cursor.thread.clone()),
                model: cursor.model.clone(),
                workspace: cursor.workspace.clone(),
            });
            return Ok(());
        }
        Kind::Session {
            session_id,
            thread_id,
            inherited,
            parent_thread,
            workspace,
        } => {
            let thread = thread_id
                .or_else(|| session_id.clone())
                .unwrap_or_else(|| cursor.thread.clone());
            let session = session_id.unwrap_or_else(|| thread.clone());
            if session != cursor.session || thread != cursor.thread {
                *cursor = Cursor {
                    session,
                    thread,
                    partial: cursor.partial,
                    ..Cursor::default()
                };
            }
            cursor.inherited = inherited;
            cursor.parent = parent_thread.filter(|parent| parent != &cursor.thread);
            cursor.workspace = workspace.or_else(|| cursor.workspace.clone());
            db.execute(
                "INSERT OR IGNORE INTO codex_threads VALUES (?1,?2)",
                params![scope, cursor.thread],
            )?;
            return Ok(());
        }
        Kind::TurnContext { turn_id, model } => {
            if let Some(turn) = turn_id {
                if turn != cursor.turn {
                    cursor.pending = None;
                    cursor.model = None;
                }
                cursor.turn = turn;
            }
            if let Some(model) = model {
                if !cursor.turn.is_empty() {
                    db.execute(
                        "INSERT INTO codex_models VALUES (?1,?2,?3,?4) ON CONFLICT DO NOTHING",
                        params![scope, cursor.session, cursor.turn, model],
                    )?;
                }
                cursor.model = Some(model);
            }
            return Ok(());
        }
        Kind::StartTurn(turn) => {
            cursor.pending = None;
            let turn = turn.unwrap_or_default();
            if turn != cursor.turn {
                cursor.model = None;
            }
            cursor.turn = turn;
            return Ok(());
        }
        Kind::EndTurn | Kind::RequestBoundary => {
            cursor.pending = None;
            return Ok(());
        }
        Kind::Modern {
            session_id,
            thread_id,
            turn_id,
            response_id,
            usage,
            total,
            compaction,
        } => (
            session_id.unwrap_or_else(|| cursor.session.clone()),
            thread_id.unwrap_or_else(|| cursor.thread.clone()),
            turn_id.unwrap_or_else(|| cursor.turn.clone()),
            format!("r:{response_id}"),
            usage,
            total,
            true,
            compaction,
        ),
        Kind::Legacy { total, last } => {
            let previous = cursor.high.replace(total);
            if previous == Some(total) {
                return Ok(());
            }
            let usage = match last {
                Some(last) => last,
                None => match previous {
                    Some(high) => match delta(total, high) {
                        Some(delta) => delta,
                        None => {
                            cursor.partial = true;
                            return Ok(());
                        }
                    },
                    None if !cursor.inherited => total,
                    None => {
                        cursor.partial = true;
                        return Ok(());
                    }
                },
            };
            let key = format!(
                "l:{}:{}:{}/{}/{}/{}/{}/{}",
                at.to_rfc3339(),
                cursor.turn,
                total.input,
                total.cached,
                total.cache_write,
                total.output,
                total.reasoning,
                total.total
            );
            (
                cursor.session.clone(),
                cursor.thread.clone(),
                cursor.turn.clone(),
                key,
                usage,
                Some(total),
                false,
                false,
            )
        }
    };

    if usage.input == 0 && usage.output == 0 {
        if modern && usage.total != 0 {
            cursor.partial = true;
        }
        return Ok(());
    }
    if usage.total > i64::MAX as u64
        || usage.input > i64::MAX as u64
        || usage.output > i64::MAX as u64
        || usage.cached > usage.input
        || usage.cache_write > usage.input - usage.cached
        || usage.reasoning > usage.output
    {
        cursor.partial = true;
        return Ok(());
    }
    let at_us = at.timestamp_micros();
    let model = (turn == cursor.turn)
        .then_some(cursor.model.as_deref())
        .flatten();
    let counter = total.map(|t| format!("{}/{}/{}/{}", t.input, t.cached, t.output, t.total));
    db.execute(
        "INSERT INTO codex_usage(
            scope,session,key,turn,day,at,model,input,cached,cache_write,output,reasoning,total,
            modern,compaction,counter,thread,parent,origin_path,workspace)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)
         ON CONFLICT(scope,session,key) DO UPDATE SET
             model=COALESCE(codex_usage.model,excluded.model),
             compaction=MAX(codex_usage.compaction,excluded.compaction),
             counter=COALESCE(codex_usage.counter,excluded.counter)",
        params![
            scope,
            session,
            key,
            turn,
            hong_kong_day(at),
            at_us,
            model,
            usage.input as i64,
            usage.cached as i64,
            usage.cache_write as i64,
            usage.output as i64,
            usage.reasoning as i64,
            usage.total as i64,
            modern,
            compaction,
            counter,
            thread,
            cursor.parent.clone(),
            origin,
            cursor.workspace.clone(),
        ],
    )?;
    if compaction {
        cursor.pending = None;
        return Ok(());
    }
    let pending = cursor.pending.take();
    if !turn.is_empty() {
        let mut candidates = db.prepare_cached(
            "SELECT id.key, COALESCE(id.counter=?5,0) AS exact, id.at
               FROM codex_usage AS id WHERE id.scope=?1 AND id.session=?2 AND id.turn=?3
                AND id.modern<>?4 AND id.compaction=0 AND id.input=?6 AND id.cached=?7
                AND id.output=?8 AND id.total=?9 AND id.shadow IS NULL
                AND NOT EXISTS (SELECT 1 FROM codex_usage WHERE scope=?1 AND session=?2 AND shadow=id.key)
                ORDER BY exact DESC LIMIT 2",
        )?;
        let mut matches = candidates.query(params![
            scope,
            session,
            turn,
            modern,
            counter,
            usage.input as i64,
            usage.cached as i64,
            usage.output as i64,
            usage.total as i64,
        ])?;
        if let Some(row) = matches.next()? {
            let other: String = row.get(0)?;
            let exact: bool = row.get(1)?;
            let other_at: i64 = row.get(2)?;
            let unambiguous = match matches.next()? {
                None => true,
                Some(next) => exact && !next.get::<_, bool>(1)?,
            };
            if unambiguous
                && link(
                    db,
                    scope,
                    &session,
                    &key,
                    &other,
                    modern,
                    !exact && other_at.abs_diff(at_us) > 2_000_000,
                )?
            {
                return Ok(());
            }
        }
    }
    if let Some(other) = pending.filter(|other| {
        other.modern != modern
            && other.session == session
            && other.turn == turn
            && common_tokens(other.usage, usage)
            && other.at.abs_diff(at_us) <= 2_000_000
    }) {
        if link(db, scope, &session, &key, &other.key, modern, false)? {
            return Ok(());
        }
    }
    cursor.pending = Some(Pending {
        key,
        session,
        turn,
        modern,
        usage,
        at: at_us,
    });
    Ok(())
}

fn link(
    db: &Connection,
    scope: &str,
    session: &str,
    key: &str,
    other: &str,
    modern: bool,
    uncertain: bool,
) -> rusqlite::Result<bool> {
    let (legacy, record) = if modern { (other, key) } else { (key, other) };
    Ok(db.execute(
        "UPDATE OR IGNORE codex_usage
           SET shadow=?4, uncertain=CASE WHEN shadow=?4 THEN MIN(uncertain,?5) ELSE ?5 END
         WHERE scope=?1 AND session=?2 AND key=?3
           AND (shadow IS NULL OR shadow=?4)",
        params![scope, session, legacy, record, uncertain],
    )? == 1)
}

fn common_tokens(a: Tokens, b: Tokens) -> bool {
    a.input == b.input && a.cached == b.cached && a.output == b.output && a.total == b.total
}

fn delta(total: Tokens, high: Tokens) -> Option<Tokens> {
    Some(Tokens {
        input: total.input.checked_sub(high.input)?,
        cached: total.cached.checked_sub(high.cached)?,
        cache_write: total.cache_write.checked_sub(high.cache_write)?,
        output: total.output.checked_sub(high.output)?,
        reasoning: total.reasoning.checked_sub(high.reasoning)?,
        total: total.total.checked_sub(high.total)?,
    })
}

fn write_rate_limits(
    db: &Connection,
    at: DateTime<Utc>,
    limits: &RateLimitSnapshot,
) -> rusqlite::Result<()> {
    let sampled = at.timestamp_millis();
    for (slot, window) in [
        ("primary", &limits.primary),
        ("secondary", &limits.secondary),
    ] {
        let Some(window) = window else { continue };
        let Some(ratio) = used_ratio(window.used_percent) else {
            continue;
        };
        let bucket = bucket_id(limits.limit_id.as_deref(), window.window_minutes, slot);
        let resets = resets_ms(window, sampled);
        map_sqlite(upsert_quota_on(
            db,
            &QuotaDraft {
                tool: "codex".to_owned(),
                account_key: "default".to_owned(),
                bucket_id: bucket,
                used_ratio: Some(ratio),
                remaining_label: limits.plan_type.clone(),
                resets_at_utc_ms: resets,
                sampled_at_utc_ms: sampled,
                source_kind: "log_snapshot".to_owned(),
            },
        ))?;
    }
    Ok(())
}

fn bucket_id(limit_id: Option<&str>, minutes: Option<i64>, slot: &str) -> String {
    let window = match minutes {
        Some(300) => "5h_window".to_owned(),
        Some(10080) => "weekly".to_owned(),
        Some(mins) => format!("window_{mins}m"),
        None => format!("window_unknown_{slot}"),
    };
    match limit_id {
        None | Some("codex") => window,
        Some(id) => format!("{id}:{window}"),
    }
}

fn used_ratio(percent: f64) -> Option<f64> {
    percent.is_finite().then_some(percent / 100.0)
}

fn resets_ms(window: &RateLimitWindow, sampled_ms: i64) -> Option<i64> {
    if let Some(at) = window.resets_at {
        if at > 10_000_000_000 {
            Some(at)
        } else {
            at.checked_mul(1000)
        }
    } else {
        window
            .resets_in_seconds
            .and_then(|seconds| seconds.checked_mul(1000))
            .and_then(|delta| sampled_ms.checked_add(delta))
    }
}

fn load_checkpoint(
    conn: &Connection,
    scope: &str,
    rel: &str,
) -> Result<Option<Checkpoint>, ScanError> {
    conn.query_row(
        "SELECT file_size, parser_state, byte_offset, head_tail_anchor
         FROM source_files WHERE tool = 'codex' AND source_root = ?1 AND rel_path = ?2",
        params![scope, rel],
        |row| {
            let state: String = row.get(1)?;
            let persisted: Persisted = serde_json::from_str(&state).unwrap_or(Persisted {
                stamp: String::new(),
                cursor: Cursor::default(),
            });
            Ok(Checkpoint {
                len: row.get::<_, i64>(0)? as u64,
                stamp: persisted.stamp,
                offset: row.get::<_, i64>(2)? as u64,
                anchor: row.get(3)?,
                cursor: persisted.cursor,
            })
        },
    )
    .optional()
    .map_err(ScanError::Sql)
}

fn ensure_codex_schema(conn: &Connection) -> ledger_core::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS codex_models (
            scope TEXT, session TEXT, turn TEXT, model TEXT, PRIMARY KEY(scope, session, turn)
         );
         CREATE TABLE IF NOT EXISTS codex_threads (
            scope TEXT, thread TEXT, PRIMARY KEY(scope, thread)
         );
         CREATE TABLE IF NOT EXISTS codex_usage (
            scope TEXT, session TEXT, key TEXT, turn TEXT, day TEXT, at INTEGER, model TEXT,
            input INTEGER, cached INTEGER, cache_write INTEGER, output INTEGER, reasoning INTEGER,
            total INTEGER, modern INTEGER, compaction INTEGER, counter TEXT, shadow TEXT,
            thread TEXT, parent TEXT, uncertain INTEGER NOT NULL DEFAULT 0,
            origin_path TEXT, workspace TEXT,
            PRIMARY KEY(scope, session, key)
         );
         CREATE INDEX IF NOT EXISTS codex_usage_by_day ON codex_usage(scope, day, at);
         CREATE INDEX IF NOT EXISTS codex_usage_by_amount
            ON codex_usage(scope, session, turn, input, cached, output, total);
         CREATE INDEX IF NOT EXISTS codex_legacy_by_thread
            ON codex_usage(scope, thread, counter) WHERE modern = 0;
         CREATE UNIQUE INDEX IF NOT EXISTS codex_usage_shadow
            ON codex_usage(scope, session, shadow) WHERE shadow IS NOT NULL;",
    )?;
    Ok(())
}

fn file_stamp(metadata: &Metadata) -> String {
    let as_nanos = |time: io::Result<std::time::SystemTime>| {
        time.ok()
            .and_then(|instant| instant.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |duration| duration.as_nanos())
    };
    format!(
        "{}:{}",
        as_nanos(metadata.created()),
        as_nanos(metadata.modified())
    )
}

fn mtime_ns(metadata: &Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|instant| instant.duration_since(UNIX_EPOCH).ok())
        .and_then(|duration| i64::try_from(duration.as_nanos()).ok())
        .unwrap_or(0)
}

fn rel_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn hong_kong_day(at: DateTime<Utc>) -> String {
    at.with_timezone(&FixedOffset::east_opt(8 * 3600).expect("UTC+8"))
        .date_naive()
        .to_string()
}

fn map_err<T>(result: ledger_core::Result<T>) -> Result<T, ScanError> {
    result.map_err(|error| match error {
        ledger_core::Error::Sqlite(err) => ScanError::Sql(err),
        other => ScanError::Io(io::Error::new(io::ErrorKind::Other, other.to_string())),
    })
}

fn map_sqlite(result: ledger_core::Result<()>) -> rusqlite::Result<()> {
    result.map_err(|error| match error {
        ledger_core::Error::Sqlite(err) => err,
        other => rusqlite::Error::ToSqlConversionFailure(Box::new(other)),
    })
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
