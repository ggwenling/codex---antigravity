//! Schema v1. `head_tail_anchor` is TEXT (SHA-256 hex), not INTEGER.
//! See `anchor::head_tail_anchor` and `docs/architecture-v2.md` section 10.

use rusqlite::{params, Connection};

use crate::{Result, DEFAULT_TIMEZONE};

const MIGRATION_1: &str = r#"
CREATE TABLE source_files (
  file_id          INTEGER PRIMARY KEY,
  tool             TEXT NOT NULL,
  source_root      TEXT NOT NULL,
  rel_path         TEXT NOT NULL,
  is_compressed    INTEGER NOT NULL DEFAULT 0,
  file_size        INTEGER NOT NULL,
  mtime_ns         INTEGER NOT NULL,
  head_tail_anchor TEXT NOT NULL,
  byte_offset      INTEGER NOT NULL DEFAULT 0,
  parser_state     TEXT NOT NULL DEFAULT '{}',
  is_incomplete    INTEGER NOT NULL DEFAULT 0,
  UNIQUE(tool, source_root, rel_path)
);

CREATE TABLE requests (
  event_uid          TEXT PRIMARY KEY,
  tool               TEXT NOT NULL,
  account_key        TEXT,
  session_id         TEXT NOT NULL,
  thread_id          TEXT,
  parent_thread_id   TEXT,
  source_file_id     INTEGER NOT NULL REFERENCES source_files(file_id) ON DELETE CASCADE,
  ts_utc_ms          INTEGER NOT NULL,
  local_day          TEXT NOT NULL,
  local_hour         INTEGER NOT NULL,
  model_requested    TEXT,
  model_actual       TEXT,
  status             TEXT NOT NULL,
  token_completeness TEXT NOT NULL,
  uncached_input     INTEGER NOT NULL DEFAULT 0,
  cached_input       INTEGER NOT NULL DEFAULT 0,
  cache_write        INTEGER NOT NULL DEFAULT 0,
  visible_output     INTEGER NOT NULL DEFAULT 0,
  reasoning_output   INTEGER NOT NULL DEFAULT 0,
  total_tokens       INTEGER NOT NULL DEFAULT 0,
  duration_ms        INTEGER,
  workspace_path     TEXT,
  dedup_shadow_of    TEXT,
  is_uncertain       INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_req_day_ts ON requests(local_day, ts_utc_ms DESC, event_uid) WHERE dedup_shadow_of IS NULL;
CREATE INDEX idx_req_tool_day ON requests(tool, local_day) WHERE dedup_shadow_of IS NULL;
CREATE INDEX idx_req_file ON requests(source_file_id);

CREATE TABLE agg_daily_model (
  local_day          TEXT NOT NULL,
  tool               TEXT NOT NULL,
  model_actual       TEXT NOT NULL,
  requests_count     INTEGER NOT NULL,
  uncached_input     INTEGER NOT NULL,
  cached_input       INTEGER NOT NULL,
  cache_write        INTEGER NOT NULL,
  visible_output     INTEGER NOT NULL,
  reasoning_output   INTEGER NOT NULL,
  total_tokens       INTEGER NOT NULL,
  total_only_count   INTEGER NOT NULL,
  PRIMARY KEY (local_day, tool, model_actual)
);

CREATE TABLE quota_snapshots (
  tool               TEXT NOT NULL,
  account_key        TEXT NOT NULL DEFAULT 'default',
  bucket_id          TEXT NOT NULL,
  used_ratio         REAL,
  remaining_label    TEXT,
  resets_at_utc_ms   INTEGER,
  sampled_at_utc_ms  INTEGER NOT NULL,
  source_kind        TEXT NOT NULL,
  PRIMARY KEY (tool, account_key, bucket_id)
);

CREATE TABLE meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
"#;

pub(crate) fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at_utc_ms INTEGER NOT NULL,
            note TEXT NOT NULL
        )",
    )?;
    let current: i64 = conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?;
    if current < 1 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(MIGRATION_1)?;
        let now = chrono::Utc::now().timestamp_millis();
        tx.execute(
            "INSERT INTO schema_migrations(version, applied_at_utc_ms, note) VALUES (1, ?1, ?2)",
            params![
                now,
                "v1: head_tail_anchor TEXT sha256 hex (not INTEGER); WAL; busy_timeout set on open"
            ],
        )?;
        tx.execute(
            "INSERT INTO meta(key, value) VALUES ('timezone', ?1), ('revision', '0')",
            [DEFAULT_TIMEZONE],
        )?;
        tx.commit()?;
    }
    Ok(())
}

pub(crate) fn configure(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(std::time::Duration::from_millis(1500))?;
    Ok(())
}

pub(crate) fn column_type(conn: &Connection, table: &str, column: &str) -> Result<Option<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if name == column {
            return Ok(Some(row.get(2)?));
        }
    }
    Ok(None)
}
