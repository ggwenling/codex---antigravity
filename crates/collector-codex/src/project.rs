//! Project codex_usage rows into normalized ledger requests.
//!
//! Shadowed modern/legacy pairs and fork-parent replays get `dedup_shadow_of` set so
//! aggregates skip them. Token parts are converted from Codex's inclusive counters.
//! The vendor total is kept even when it does not match the split.

use std::collections::{BTreeSet, HashMap};

use chrono_tz::Tz;
use ledger_core::{
    normalize_codex_inclusive, upsert_request_on, CodexInclusive, Completeness, NewRequest,
};
use rusqlite::{params, Connection};

use crate::parser::ScanError;

struct UsageRow {
    session: String,
    key: String,
    turn: String,
    at_us: i64,
    model: Option<String>,
    input: i64,
    cached: i64,
    cache_write: i64,
    output: i64,
    reasoning: i64,
    total: i64,
    modern: bool,
    counter: Option<String>,
    shadow: Option<String>,
    thread: String,
    parent: Option<String>,
    uncertain: bool,
    origin_path: String,
    workspace: Option<String>,
}

pub(crate) fn event_uid(scope: &str, session: &str, key: &str) -> String {
    format!("codex:{scope}:{session}:{key}")
}

pub(crate) fn project_scope(
    conn: &Connection,
    scope: &str,
    tz: Tz,
) -> Result<BTreeSet<String>, ScanError> {
    let mut stmt = conn
        .prepare(
            "SELECT u.session, u.key, u.turn, u.at, COALESCE(u.model, m.model),
                    u.input, u.cached, u.cache_write, u.output, u.reasoning, u.total, u.modern,
                    u.counter, u.shadow, u.thread, u.parent, u.uncertain, u.origin_path, u.workspace
             FROM codex_usage AS u
             LEFT JOIN codex_models AS m USING (scope, session, turn)
             WHERE u.scope = ?1",
        )
        .map_err(ScanError::Sql)?;
    let mut query = stmt.query(params![scope]).map_err(ScanError::Sql)?;
    let mut rows = Vec::new();
    while let Some(row) = query.next().map_err(ScanError::Sql)? {
        rows.push(UsageRow {
            session: row.get(0).map_err(ScanError::Sql)?,
            key: row.get(1).map_err(ScanError::Sql)?,
            turn: row.get(2).map_err(ScanError::Sql)?,
            at_us: row.get(3).map_err(ScanError::Sql)?,
            model: row.get(4).map_err(ScanError::Sql)?,
            input: row.get(5).map_err(ScanError::Sql)?,
            cached: row.get(6).map_err(ScanError::Sql)?,
            cache_write: row.get(7).map_err(ScanError::Sql)?,
            output: row.get(8).map_err(ScanError::Sql)?,
            reasoning: row.get(9).map_err(ScanError::Sql)?,
            total: row.get(10).map_err(ScanError::Sql)?,
            modern: row.get::<_, i64>(11).map_err(ScanError::Sql)? != 0,
            counter: row.get(12).map_err(ScanError::Sql)?,
            shadow: row.get(13).map_err(ScanError::Sql)?,
            thread: row.get(14).map_err(ScanError::Sql)?,
            parent: row.get(15).map_err(ScanError::Sql)?,
            uncertain: row.get::<_, i64>(16).map_err(ScanError::Sql)? != 0,
            origin_path: row.get(17).map_err(ScanError::Sql)?,
            workspace: row.get(18).map_err(ScanError::Sql)?,
        });
    }
    drop(query);
    drop(stmt);

    let mut legacy_by_thread: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        if !row.modern {
            legacy_by_thread
                .entry(row.thread.as_str())
                .or_default()
                .push(index);
        }
    }
    let mut files = HashMap::<String, i64>::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT rel_path, file_id FROM source_files WHERE tool = 'codex' AND source_root = ?1",
            )
            .map_err(ScanError::Sql)?;
        let mut query = stmt.query(params![scope]).map_err(ScanError::Sql)?;
        while let Some(row) = query.next().map_err(ScanError::Sql)? {
            files.insert(
                row.get(0).map_err(ScanError::Sql)?,
                row.get(1).map_err(ScanError::Sql)?,
            );
        }
    }

    let mut days = BTreeSet::new();
    for index in 0..rows.len() {
        let row = &rows[index];
        let Some(file_id) = files.get(&row.origin_path).copied() else {
            continue;
        };
        let (Ok(input), Ok(cached), Ok(write), Ok(output), Ok(reasoning), Ok(total)) = (
            u64::try_from(row.input),
            u64::try_from(row.cached),
            u64::try_from(row.cache_write),
            u64::try_from(row.output),
            u64::try_from(row.reasoning),
            u64::try_from(row.total),
        ) else {
            continue;
        };
        let tokens = normalize_codex_inclusive(CodexInclusive {
            input,
            cached,
            cache_write: write,
            output,
            reasoning,
            total,
        });
        let uid = event_uid(scope, &row.session, &row.key);
        let dedup = if let Some(shadow) = &row.shadow {
            Some(event_uid(scope, &row.session, shadow))
        } else {
            fork_original(row, &rows, &legacy_by_thread)
                .map(|original| event_uid(scope, &original.session, &original.key))
        };
        let partner_uncertain = rows
            .iter()
            .any(|other| other.shadow.as_deref() == Some(row.key.as_str()) && other.uncertain);
        let day = upsert_request_on(
            conn,
            tz,
            &NewRequest {
                event_uid: uid,
                tool: "codex".to_owned(),
                account_key: None,
                session_id: row.session.clone(),
                thread_id: (!row.thread.is_empty()).then(|| row.thread.clone()),
                parent_thread_id: row.parent.clone(),
                source_file_id: file_id,
                ts_utc_ms: row.at_us.div_euclid(1000),
                model_requested: None,
                model_actual: row.model.clone().filter(|model| !model.is_empty()),
                status: if tokens.completeness == Completeness::Full {
                    "ok".to_owned()
                } else {
                    "partial".to_owned()
                },
                tokens,
                duration_ms: None,
                workspace_path: row.workspace.clone(),
                dedup_shadow_of: dedup,
                is_uncertain: row.uncertain || partner_uncertain,
            },
        )
        .map_err(box_err)?;
        days.insert(day);
    }
    Ok(days)
}

fn fork_original<'a>(
    row: &UsageRow,
    rows: &'a [UsageRow],
    legacy_by_thread: &HashMap<&str, Vec<usize>>,
) -> Option<&'a UsageRow> {
    if row.modern || row.shadow.is_some() {
        return None;
    }
    let parent = row.parent.as_deref()?;
    let candidates = legacy_by_thread.get(parent)?;
    for index in candidates {
        let other = &rows[*index];
        if other.modern || other.at_us > row.at_us {
            continue;
        }
        if other.counter.is_none() || other.counter != row.counter {
            continue;
        }
        let turn_ok =
            other.turn == row.turn || row.turn.is_empty() || row.turn.starts_with("rollout-");
        if !turn_ok {
            continue;
        }
        if other.input == row.input
            && other.cached == row.cached
            && other.cache_write == row.cache_write
            && other.output == row.output
            && other.total == row.total
        {
            return Some(other);
        }
    }
    None
}

fn box_err(error: ledger_core::Error) -> ScanError {
    match error {
        ledger_core::Error::Sqlite(err) => ScanError::Sql(err),
        other => ScanError::Io(std::io::Error::new(
            std::io::ErrorKind::Other,
            other.to_string(),
        )),
    }
}
