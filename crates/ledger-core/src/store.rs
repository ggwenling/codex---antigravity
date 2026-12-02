//! SQLite ledger. WAL, `busy_timeout = 1500ms`, and per-batch revision events.

use chrono_tz::Tz;
use rusqlite::{params, Connection};

use crate::migrate::{self, column_type};
use crate::pricing::Catalog;
use crate::tokens::{Completeness, NormalizedTokens};
use crate::{as_i64, local_parts, parse_timezone, Error, Result, DEFAULT_TIMEZONE};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerUpdated {
    pub revision: u64,
    pub affected_days: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SourceFileDraft {
    pub tool: String,
    pub source_root: String,
    pub rel_path: String,
    pub is_compressed: bool,
    pub file_size: i64,
    pub mtime_ns: i64,
    pub head_tail_anchor: String,
    pub byte_offset: i64,
    pub parser_state: String,
    pub is_incomplete: bool,
}

#[derive(Clone, Debug)]
pub struct NewRequest {
    pub event_uid: String,
    pub tool: String,
    pub account_key: Option<String>,
    pub session_id: String,
    pub thread_id: Option<String>,
    pub parent_thread_id: Option<String>,
    pub source_file_id: i64,
    pub ts_utc_ms: i64,
    pub model_requested: Option<String>,
    pub model_actual: Option<String>,
    pub status: String,
    pub tokens: NormalizedTokens,
    pub duration_ms: Option<i64>,
    pub workspace_path: Option<String>,
    pub dedup_shadow_of: Option<String>,
    pub is_uncertain: bool,
}

#[derive(Clone, Debug)]
pub struct QuotaDraft {
    pub tool: String,
    pub account_key: String,
    pub bucket_id: String,
    pub used_ratio: Option<f64>,
    pub remaining_label: Option<String>,
    pub resets_at_utc_ms: Option<i64>,
    pub sampled_at_utc_ms: i64,
    pub source_kind: String,
}

type Listener = Box<dyn FnMut(&LedgerUpdated) + Send>;

pub struct Store {
    pub(crate) conn: Connection,
    pub(crate) tz: Tz,
    pub(crate) tz_name: String,
    pub(crate) catalog: Catalog,
    listener: Option<Listener>,
}

impl Store {
    pub fn open(path: &std::path::Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        Self::from_connection(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(conn: Connection) -> Result<Self> {
        migrate::configure(&conn)?;
        migrate::migrate(&conn)?;
        let tz_name: String = conn
            .query_row("SELECT value FROM meta WHERE key = 'timezone'", [], |row| {
                row.get(0)
            })
            .unwrap_or_else(|_| DEFAULT_TIMEZONE.to_owned());
        let tz = parse_timezone(&tz_name)?;
        Ok(Self {
            conn,
            tz,
            tz_name,
            catalog: Catalog::builtin()?,
            listener: None,
        })
    }

    pub fn timezone_name(&self) -> &str {
        &self.tz_name
    }

    pub fn timezone(&self) -> Tz {
        self.tz
    }

    pub fn connection(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn load_pricing_override(&mut self, path: &std::path::Path) -> Result<()> {
        let text = std::fs::read_to_string(path)?;
        self.catalog.merge_override(&text)
    }

    pub fn set_listener(&mut self, listener: Box<dyn FnMut(&LedgerUpdated) + Send>) {
        self.listener = Some(listener);
    }

    pub fn upsert_source_file(&mut self, draft: &SourceFileDraft) -> Result<i64> {
        upsert_source_on(&self.conn, draft)
    }

    pub fn upsert_request(&mut self, draft: &NewRequest) -> Result<String> {
        upsert_request_on(&self.conn, self.tz, draft)
    }

    pub fn upsert_quota(&mut self, draft: &QuotaDraft) -> Result<()> {
        upsert_quota_on(&self.conn, draft)
    }

    pub fn publish(&mut self, days: &[String]) -> Result<LedgerUpdated> {
        let mut affected = days.to_vec();
        affected.sort();
        affected.dedup();
        rebuild_agg_days(&self.conn, &affected)?;
        let revision = bump_revision(&self.conn)?;
        let event = LedgerUpdated {
            revision,
            affected_days: affected,
        };
        if let Some(listener) = self.listener.as_mut() {
            listener(&event);
        }
        Ok(event)
    }

    /// Run ingest work and the daily aggregate rebuild in one transaction, then notify.
    pub fn transact(
        &mut self,
        work: impl FnOnce(&Connection, Tz) -> Result<Vec<String>>,
    ) -> Result<LedgerUpdated> {
        let tz = self.tz;
        let tx = self.conn.transaction()?;
        let mut days = work(&tx, tz)?;
        days.sort();
        days.dedup();
        rebuild_agg_days(&tx, &days)?;
        let revision = bump_revision(&tx)?;
        tx.commit()?;
        let event = LedgerUpdated {
            revision,
            affected_days: days,
        };
        if let Some(listener) = self.listener.as_mut() {
            listener(&event);
        }
        Ok(event)
    }

    pub fn set_timezone(&mut self, name: &str) -> Result<LedgerUpdated> {
        let tz = parse_timezone(name)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO meta(key, value) VALUES ('timezone', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [name],
        )?;
        let mut rows = Vec::new();
        {
            let mut stmt = tx.prepare("SELECT event_uid, ts_utc_ms FROM requests")?;
            let mut query = stmt.query([])?;
            while let Some(row) = query.next()? {
                rows.push((row.get::<_, String>(0)?, row.get::<_, i64>(1)?));
            }
        }
        for (id, ts) in rows {
            let (day, hour) = local_parts(tz, ts);
            tx.execute(
                "UPDATE requests SET local_day = ?1, local_hour = ?2 WHERE event_uid = ?3",
                params![day, hour, id],
            )?;
        }
        tx.execute("DELETE FROM agg_daily_model", [])?;
        let mut days = Vec::new();
        {
            let mut stmt = tx
                .prepare("SELECT DISTINCT local_day FROM requests WHERE dedup_shadow_of IS NULL")?;
            let mut query = stmt.query([])?;
            while let Some(row) = query.next()? {
                days.push(row.get::<_, String>(0)?);
            }
        }
        rebuild_agg_days(&tx, &days)?;
        let revision = bump_revision(&tx)?;
        tx.commit()?;
        self.tz = tz;
        self.tz_name = name.to_owned();
        let event = LedgerUpdated {
            revision,
            affected_days: days,
        };
        if let Some(listener) = self.listener.as_mut() {
            listener(&event);
        }
        Ok(event)
    }

    pub fn anchor_column_type(&self) -> Result<Option<String>> {
        column_type(&self.conn, "source_files", "head_tail_anchor")
    }

    pub fn busy_timeout_ms(&self) -> Result<i64> {
        self.conn
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .map_err(Error::from)
    }

    pub fn journal_mode(&self) -> Result<String> {
        self.conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .map_err(Error::from)
    }
}

pub fn upsert_source_on(conn: &Connection, draft: &SourceFileDraft) -> Result<i64> {
    conn.execute(
        "INSERT INTO source_files (
            tool, source_root, rel_path, is_compressed, file_size, mtime_ns,
            head_tail_anchor, byte_offset, parser_state, is_incomplete
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
         ON CONFLICT(tool, source_root, rel_path) DO UPDATE SET
            is_compressed = excluded.is_compressed,
            file_size = excluded.file_size,
            mtime_ns = excluded.mtime_ns,
            head_tail_anchor = excluded.head_tail_anchor,
            byte_offset = excluded.byte_offset,
            parser_state = excluded.parser_state,
            is_incomplete = excluded.is_incomplete",
        params![
            draft.tool,
            draft.source_root,
            draft.rel_path,
            i64::from(draft.is_compressed),
            draft.file_size,
            draft.mtime_ns,
            draft.head_tail_anchor,
            draft.byte_offset,
            draft.parser_state,
            i64::from(draft.is_incomplete),
        ],
    )?;
    conn.query_row(
        "SELECT file_id FROM source_files WHERE tool = ?1 AND source_root = ?2 AND rel_path = ?3",
        params![draft.tool, draft.source_root, draft.rel_path],
        |row| row.get(0),
    )
    .map_err(Error::from)
}

pub fn upsert_request_on(conn: &Connection, tz: Tz, draft: &NewRequest) -> Result<String> {
    if draft.tokens.completeness == Completeness::Full && !draft.tokens.identity_holds() {
        return Err(Error::Invariant(draft.event_uid.clone()));
    }
    if draft.tokens.completeness == Completeness::ActivityOnly
        && (draft.tokens.total_tokens != 0 || draft.tokens.component_sum() != 0)
    {
        return Err(Error::Invariant(draft.event_uid.clone()));
    }
    let (local_day, local_hour) = local_parts(tz, draft.ts_utc_ms);
    let uid = &draft.event_uid;
    conn.execute(
        "INSERT INTO requests (
            event_uid, tool, account_key, session_id, thread_id, parent_thread_id, source_file_id,
            ts_utc_ms, local_day, local_hour, model_requested, model_actual, status, token_completeness,
            uncached_input, cached_input, cache_write, visible_output, reasoning_output, total_tokens,
            duration_ms, workspace_path, dedup_shadow_of, is_uncertain
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24)
         ON CONFLICT(event_uid) DO UPDATE SET
            tool = excluded.tool,
            account_key = excluded.account_key,
            session_id = excluded.session_id,
            thread_id = excluded.thread_id,
            parent_thread_id = excluded.parent_thread_id,
            source_file_id = excluded.source_file_id,
            ts_utc_ms = excluded.ts_utc_ms,
            local_day = excluded.local_day,
            local_hour = excluded.local_hour,
            model_requested = excluded.model_requested,
            model_actual = excluded.model_actual,
            status = excluded.status,
            token_completeness = excluded.token_completeness,
            uncached_input = excluded.uncached_input,
            cached_input = excluded.cached_input,
            cache_write = excluded.cache_write,
            visible_output = excluded.visible_output,
            reasoning_output = excluded.reasoning_output,
            total_tokens = excluded.total_tokens,
            duration_ms = excluded.duration_ms,
            workspace_path = excluded.workspace_path,
            dedup_shadow_of = excluded.dedup_shadow_of,
            is_uncertain = excluded.is_uncertain",
        params![
            uid,
            draft.tool,
            draft.account_key,
            draft.session_id,
            draft.thread_id,
            draft.parent_thread_id,
            draft.source_file_id,
            draft.ts_utc_ms,
            local_day,
            local_hour,
            draft.model_requested,
            draft.model_actual,
            draft.status,
            draft.tokens.completeness.as_str(),
            as_i64(draft.tokens.uncached_input, uid)?,
            as_i64(draft.tokens.cached_input, uid)?,
            as_i64(draft.tokens.cache_write, uid)?,
            as_i64(draft.tokens.visible_output, uid)?,
            as_i64(draft.tokens.reasoning_output, uid)?,
            as_i64(draft.tokens.total_tokens, uid)?,
            draft.duration_ms,
            draft.workspace_path,
            draft.dedup_shadow_of,
            i64::from(draft.is_uncertain),
        ],
    )?;
    Ok(local_day)
}

pub fn upsert_quota_on(conn: &Connection, draft: &QuotaDraft) -> Result<()> {
    conn.execute(
        "INSERT INTO quota_snapshots (
            tool, account_key, bucket_id, used_ratio, remaining_label,
            resets_at_utc_ms, sampled_at_utc_ms, source_kind
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT(tool, account_key, bucket_id) DO UPDATE SET
            used_ratio = excluded.used_ratio,
            remaining_label = excluded.remaining_label,
            resets_at_utc_ms = excluded.resets_at_utc_ms,
            sampled_at_utc_ms = excluded.sampled_at_utc_ms,
            source_kind = excluded.source_kind
         WHERE excluded.sampled_at_utc_ms >= quota_snapshots.sampled_at_utc_ms",
        params![
            draft.tool,
            draft.account_key,
            draft.bucket_id,
            draft.used_ratio,
            draft.remaining_label,
            draft.resets_at_utc_ms,
            draft.sampled_at_utc_ms,
            draft.source_kind,
        ],
    )?;
    Ok(())
}

pub fn rebuild_agg_days(conn: &Connection, days: &[String]) -> Result<()> {
    for day in days {
        conn.execute("DELETE FROM agg_daily_model WHERE local_day = ?1", [day])?;
        conn.execute(
            "INSERT INTO agg_daily_model (
                local_day, tool, model_actual, requests_count,
                uncached_input, cached_input, cache_write, visible_output, reasoning_output,
                total_tokens, total_only_count
             )
             SELECT
                local_day,
                tool,
                CASE
                    WHEN model_actual IS NULL OR model_actual = '' THEN '__unknown__'
                    ELSE model_actual
                END,
                COUNT(*),
                COALESCE(SUM(CASE WHEN token_completeness = 'full' THEN uncached_input ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN token_completeness = 'full' THEN cached_input ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN token_completeness = 'full' THEN cache_write ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN token_completeness = 'full' THEN visible_output ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN token_completeness = 'full' THEN reasoning_output ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN token_completeness = 'activity_only' THEN 0 ELSE total_tokens END), 0),
                COALESCE(SUM(CASE WHEN token_completeness = 'total_only' THEN 1 ELSE 0 END), 0)
             FROM requests
             WHERE dedup_shadow_of IS NULL AND local_day = ?1
             GROUP BY local_day, tool,
                CASE
                    WHEN model_actual IS NULL OR model_actual = '' THEN '__unknown__'
                    ELSE model_actual
                END",
            [day],
        )?;
    }
    Ok(())
}

pub fn bump_revision(conn: &Connection) -> Result<u64> {
    conn.execute(
        "UPDATE meta SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT) WHERE key = 'revision'",
        [],
    )?;
    let value: String =
        conn.query_row("SELECT value FROM meta WHERE key = 'revision'", [], |row| {
            row.get(0)
        })?;
    value
        .parse()
        .map_err(|_| Error::Invariant("revision".into()))
}
