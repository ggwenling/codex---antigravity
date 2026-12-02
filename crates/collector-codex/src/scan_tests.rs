use super::*;
use chrono::TimeZone;
use serde_json::{json, Value};
use std::io::Write;

fn event(timestamp: &str, kind: &str, payload: Value) -> String {
    format!(
        "{}\n",
        json!({"timestamp":timestamp,"type":kind,"payload":payload})
    )
}

const YESTERDAY: &str = "2026-11-26T15:59:59Z";
const TODAY: &str = "2026-11-26T16:00:00Z";

fn usage(input: u64, cached: u64, output: u64) -> Value {
    json!({"input_tokens":input,"cached_input_tokens":cached,"cache_write_input_tokens":0,
        "output_tokens":output,"reasoning_output_tokens":0,"total_tokens":input+output})
}

fn header(session: &str, model: &str) -> String {
    event(
        YESTERDAY,
        "session_meta",
        json!({"id":session,"session_id":session}),
    ) + &event(
        YESTERDAY,
        "turn_context",
        json!({"turn_id":"turn","model":model}),
    )
}

fn record(at: &str, session: &str, id: &str, tokens: Value, cumulative: Value) -> String {
    event(
        at,
        "token_usage_record",
        json!({"session_id":session,"thread_id":session,
        "turn_id":"turn","response_id":id,"usage":tokens,"thread_token_usage":cumulative}),
    )
}

fn legacy(at: &str, tokens: Value, cumulative: Value) -> String {
    event(
        at,
        "event_msg",
        json!({"type":"token_count","info":{
        "last_token_usage":tokens,"total_token_usage":cumulative}}),
    )
}

fn query(root: &Path) -> UsageSummary {
    query_today(
        Some(root),
        &root.join("usage.sqlite3"),
        Utc.with_ymd_and_hms(2026, 11, 26, 17, 0, 0).unwrap(),
    )
    .unwrap()
}

#[test]
fn midnight_copies_legacy_and_compression_count_each_event_once() {
    let root = tempfile::tempdir().unwrap();
    let sessions = root.path().join("sessions/2026/11/26");
    let archives = root.path().join("archived_sessions");
    fs::create_dir_all(&sessions).unwrap();
    fs::create_dir_all(&archives).unwrap();
    let old = usage(100, 0, 10);
    let tokens = usage(10_000, 9_000, 500);
    let cumulative = usage(10_100, 9_000, 510);
    let content = header("s", "gpt-6.2-sol")
        + &record(YESTERDAY, "s", "y", old.clone(), old.clone())
        + &legacy(YESTERDAY, old.clone(), old)
        + &legacy(TODAY, tokens.clone(), cumulative.clone())
        + &record(TODAY, "s", "t", tokens, cumulative);
    let plain = sessions.join("rollout-before-midnight.jsonl");
    fs::write(&plain, &content).unwrap();
    fs::write(
        archives.join("different-copy.jsonl.zst"),
        zstd::stream::encode_all(content.as_bytes(), 1).unwrap(),
    )
    .unwrap();

    let result = query(root.path());
    assert_eq!(
        (result.day.as_str(), result.coverage),
        ("2026-11-27", "complete")
    );
    assert_eq!(
        (
            result.total_tokens,
            result.cached_input_tokens,
            result.requests
        ),
        (10_500, 9_000, 1)
    );
    assert!((result.estimated_usd.unwrap() - 0.0079).abs() < 1e-12);
    fs::rename(plain, archives.join("rollout-before-midnight.jsonl")).unwrap();
    assert_eq!(query(root.path()).total_tokens, 10_500);
}

#[test]
fn checkpoint_resumes_partial_tail_and_prices_known_rows_only() {
    let root = tempfile::tempdir().unwrap();
    let sessions = root.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    let file = sessions.join("appended.jsonl");
    let first = usage(200, 0, 10);
    let next = usage(300, 50, 20);
    let cumulative = usage(500, 50, 30);
    let prefix = header("s", "unknown-model") + &legacy(TODAY, first.clone(), first);
    let suffix = legacy("2026-11-26T16:01:00Z", next, cumulative);
    fs::write(&file, prefix + &suffix[..64]).unwrap();
    let initial = query(root.path());
    assert_eq!((initial.total_tokens, initial.estimated_usd), (210, None));
    assert_eq!(initial.coverage, "partial");
    fs::OpenOptions::new()
        .append(true)
        .open(file)
        .unwrap()
        .write_all(&suffix.as_bytes()[64..])
        .unwrap();
    let result = query(root.path());
    assert_eq!(result.coverage, "complete");
    assert_eq!(
        (
            result.total_tokens,
            result.requests,
            result.unpriced_requests
        ),
        (530, 2, 2)
    );
    assert_eq!(query(root.path()).total_tokens, 530);
}

#[test]
fn zero_missing_and_corrupt_sources_have_distinct_results() {
    let root = tempfile::tempdir().unwrap();
    assert_eq!(query(root.path()).coverage, "unavailable");
    let archive = root.path().join("archived_sessions");
    fs::create_dir(&archive).unwrap();
    let empty = query(root.path());
    assert_eq!(
        (empty.coverage, empty.estimated_usd),
        ("complete", Some(0.0))
    );
    fs::write(archive.join("corrupt.jsonl.zst"), "not a zstd frame").unwrap();
    let corrupt = query(root.path());
    assert_eq!(
        (
            corrupt.coverage,
            corrupt.incomplete_files,
            corrupt.estimated_usd
        ),
        ("partial", 1, None)
    );
}

#[test]
fn restamped_fork_checkpoint_does_not_move_parent_usage_into_today() {
    let root = tempfile::tempdir().unwrap();
    let sessions = root.path().join("sessions");
    let archives = root.path().join("archived_sessions");
    fs::create_dir(&sessions).unwrap();
    fs::create_dir(&archives).unwrap();
    let copied = usage(1000, 500, 50);
    let child_header = event(
        TODAY,
        "session_meta",
        json!({
            "id":"child-thread","session_id":"child-session","forked_from_id":"parent-thread"
        }),
    ) + &event(
        TODAY,
        "turn_context",
        json!({"turn_id":"turn","model":"gpt-6.2-sol"}),
    );
    let child = child_header
        + &legacy(TODAY, copied.clone(), copied.clone())
        + &event(
            TODAY,
            "turn_context",
            json!({"turn_id":"child-turn","model":"gpt-6.2-sol"}),
        )
        + &legacy(TODAY, usage(200, 0, 100), usage(1200, 500, 150));
    fs::write(sessions.join("child.jsonl"), child).unwrap();
    let unverified = query(root.path());
    assert_eq!(
        (unverified.coverage, unverified.unresolved_forks),
        ("partial", 1)
    );

    let parent = event(
        YESTERDAY,
        "session_meta",
        json!({"id":"parent-thread","session_id":"parent-session"}),
    ) + &event(
        YESTERDAY,
        "turn_context",
        json!({"turn_id":"turn","model":"gpt-6.2-sol"}),
    ) + &legacy(YESTERDAY, copied.clone(), copied);
    fs::write(archives.join("parent.jsonl"), parent).unwrap();
    let verified = query(root.path());
    assert_eq!(
        (verified.coverage, verified.total_tokens, verified.requests),
        ("complete", 300, 1)
    );
}

#[test]
fn delayed_legacy_shadow_and_varying_cumulative_totals_do_not_double_count() {
    let root = tempfile::tempdir().unwrap();
    let sessions = root.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    let tokens = usage(1_000, 500, 50);
    let content = header("s", "gpt-6.2-sol")
        + &record(TODAY, "s", "r", tokens.clone(), usage(4_000, 2_000, 200))
        + &event(
            TODAY,
            "response_item",
            json!({"type":"function_call_output","output":"not used"}),
        )
        + &legacy("2026-11-26T16:01:40Z", tokens, usage(2_000, 500, 100));
    fs::write(sessions.join("session.jsonl"), content).unwrap();
    let summary = query(root.path());
    assert_eq!(
        (summary.coverage, summary.requests, summary.total_tokens),
        ("partial", 1, 1_050)
    );
    assert_eq!(summary.uncertain_pairs, 1);
}

#[test]
fn auth_json_is_never_opened() {
    let root = tempfile::tempdir().unwrap();
    let sessions = root.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    let secret = "super-secret-codex-password-do-not-store";
    fs::write(
        sessions.join("auth.json"),
        format!(r#"{{"token":"{secret}"}}"#),
    )
    .unwrap();
    let summary = query(root.path());
    assert_eq!(summary.coverage, "complete");
    let db = root.path().join("usage.sqlite3");
    // Checkpoint WAL pages into the main file before scanning bytes.
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch("PRAGMA wal_checkpoint(FULL)").unwrap();
    drop(conn);
    let bytes = fs::read(&db).unwrap();
    assert!(!bytes
        .windows(secret.len())
        .any(|window| window == secret.as_bytes()));
}

#[test]
fn rate_limit_snapshot_is_labeled_and_total_only_is_not_priced() {
    let root = tempfile::tempdir().unwrap();
    let sessions = root.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    let line = concat!(
        r#"{"timestamp":"2026-11-26T16:00:00Z","type":"session_meta","payload":{"id":"s","session_id":"s"}}"#,
        "\n",
        r#"{"timestamp":"2026-11-26T16:00:01Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":0,"output_tokens":0,"total_tokens":80}},"rate_limits":{"limit_id":"codex","plan_type":"plus","primary":{"used_percent":25,"window_minutes":300,"resets_at":1790000000},"secondary":{"used_percent":10,"window_minutes":10080,"resets_at":1790500000}}}}"#,
        "\n",
    );
    fs::write(sessions.join("limits.jsonl"), line).unwrap();
    let db_path = root.path().join("usage.sqlite3");
    let summary = query_today(
        Some(root.path()),
        &db_path,
        Utc.with_ymd_and_hms(2026, 11, 26, 17, 0, 0).unwrap(),
    )
    .unwrap();
    assert_eq!(summary.total_tokens, 80);
    assert_eq!(summary.requests, 1);
    assert!(summary.estimated_usd.is_none());
    assert_eq!(summary.unpriced_requests, 1);
    let store = ledger_core::Store::open(&db_path).unwrap();
    let quotas = store.quotas(Some("codex")).unwrap();
    assert_eq!(quotas.len(), 2);
    assert!(quotas
        .iter()
        .all(|quota| quota.source_kind == "log_snapshot"));
    assert!(quotas.iter().all(|quota| quota.freshness == "snapshot"));
    assert!(quotas.iter().all(|quota| quota.label.contains("日志快照")));
    assert!(quotas
        .iter()
        .all(|quota| !quota.label.to_ascii_lowercase().contains("live")));
    let primary = quotas
        .iter()
        .find(|quota| quota.bucket_id == "5h_window")
        .unwrap();
    assert!((primary.used_ratio.unwrap() - 0.25).abs() < 1e-12);
    let page = store
        .list_requests(&ledger_core::RequestListQuery {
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
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.rows[0].token_completeness, "total_only");
    assert_eq!(page.rows[0].total_tokens, 80);
    assert_eq!(page.rows[0].uncached_input, 0);
    assert!(page.rows[0].cost.usd.is_none());
    assert_eq!(page.rows[0].cost.label, "未定价");
}
