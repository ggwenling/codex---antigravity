use std::path::Path;

use ledger_core::{
    Completeness, NewRequest, NormalizedTokens, Period, PeriodQuery, RequestListQuery,
    SourceFileDraft, Store,
};

fn file(store: &mut Store) -> i64 {
    store
        .upsert_source_file(&SourceFileDraft {
            tool: "codex".into(),
            source_root: "root".into(),
            rel_path: "sessions/a.jsonl".into(),
            is_compressed: false,
            file_size: 10,
            mtime_ns: 1,
            head_tail_anchor: "ab".repeat(32),
            byte_offset: 10,
            parser_state: "{}".into(),
            is_incomplete: false,
        })
        .unwrap()
}

fn request(
    store: &mut Store,
    file_id: i64,
    uid: &str,
    ts: i64,
    model: Option<&str>,
    tokens: NormalizedTokens,
) {
    let day = store
        .upsert_request(&NewRequest {
            event_uid: uid.into(),
            tool: "codex".into(),
            account_key: None,
            session_id: "sess".into(),
            thread_id: None,
            parent_thread_id: None,
            source_file_id: file_id,
            ts_utc_ms: ts,
            model_requested: None,
            model_actual: model.map(str::to_owned),
            status: "ok".into(),
            tokens,
            duration_ms: None,
            workspace_path: None,
            dedup_shadow_of: None,
            is_uncertain: false,
        })
        .unwrap();
    store.publish(&[day]).unwrap();
}

fn full(uncached: u64, cached: u64, output: u64) -> NormalizedTokens {
    NormalizedTokens {
        uncached_input: uncached,
        cached_input: cached,
        cache_write: 0,
        visible_output: output,
        reasoning_output: 0,
        total_tokens: uncached + cached + output,
        completeness: Completeness::Full,
    }
}

#[test]
fn schema_uses_text_anchor_wal_and_busy_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("ledger.sqlite3")).unwrap();
    assert_eq!(store.anchor_column_type().unwrap().as_deref(), Some("TEXT"));
    assert_eq!(store.busy_timeout_ms().unwrap(), 1500);
    assert_eq!(store.journal_mode().unwrap(), "wal");
    assert_eq!(store.timezone_name(), "Asia/Hong_Kong");
}

#[test]
fn unpriced_and_activity_are_not_zero_dollars_and_pages_stay_stable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.sqlite3");
    let mut store = Store::open(&path).unwrap();
    let file_id = file(&mut store);
    // 2026-12-02 01:00, 02:00, 03:00, 04:00 in Asia/Hong_Kong.
    let base = 1_796_140_800_000i64; // 2026-12-01T16:00:00Z == 2026-12-02 00:00 HKT
    request(
        &mut store,
        file_id,
        "a",
        base + 3_600_000,
        Some("gpt-6.2-sol"),
        full(1_000, 0, 0),
    );
    request(
        &mut store,
        file_id,
        "b",
        base + 7_200_000,
        Some("unknown-model"),
        full(50, 0, 5),
    );
    request(
        &mut store,
        file_id,
        "c",
        base + 10_800_000,
        None,
        NormalizedTokens::activity(),
    );
    request(
        &mut store,
        file_id,
        "d",
        base + 14_400_000,
        Some("gpt-6.2-sol"),
        NormalizedTokens {
            total_tokens: 40,
            completeness: Completeness::TotalOnly,
            ..NormalizedTokens::zero(Completeness::TotalOnly)
        },
    );
    let summary = store
        .period_summary(&PeriodQuery {
            period: Period::Today,
            as_of_utc_ms: base + 20_000_000,
            tools: vec![],
        })
        .unwrap();
    assert_eq!(summary.requests, 4);
    assert_eq!(summary.priced_requests, 1);
    assert_eq!(summary.unpriced_requests, 2);
    assert_eq!(summary.activity_only_requests, 1);
    assert_eq!(summary.total_only_requests, 1);
    assert_eq!(summary.total_tokens, 1_000 + 55 + 40);
    assert!(summary.estimated_cost_usd.unwrap() > 0.0);
    assert_ne!(summary.cost_label, "$0.00");
    assert_eq!(summary.cost_basis, "api_list_equivalent");

    let only_unknown = store
        .period_summary(&PeriodQuery {
            period: Period::All,
            as_of_utc_ms: base + 7_200_000,
            tools: vec![],
        })
        .unwrap();
    // as_of includes a (priced) and b (unpriced). Activity and total-only are later.
    assert!(only_unknown.estimated_cost_usd.unwrap() > 0.0);
    assert!(only_unknown.unpriced_requests >= 1);

    let activity_only_window = {
        let mut lonely = Store::open(&dir.path().join("activity.sqlite3")).unwrap();
        let id = file(&mut lonely);
        lonely
            .upsert_request(&NewRequest {
                event_uid: "act".into(),
                tool: "antigravity".into(),
                account_key: None,
                session_id: "s".into(),
                thread_id: None,
                parent_thread_id: None,
                source_file_id: id,
                ts_utc_ms: base,
                model_requested: None,
                model_actual: None,
                status: "ok".into(),
                tokens: NormalizedTokens::activity(),
                duration_ms: None,
                workspace_path: None,
                dedup_shadow_of: None,
                is_uncertain: false,
            })
            .unwrap();
        lonely.publish(&["2026-12-02".into()]).unwrap();
        lonely
            .period_summary(&PeriodQuery {
                period: Period::All,
                as_of_utc_ms: base + 1,
                tools: vec![],
            })
            .unwrap()
    };
    assert!(activity_only_window.estimated_cost_usd.is_none());
    assert_eq!(activity_only_window.cost_label, "—");
    assert_eq!(activity_only_window.total_tokens, 0);

    let page = store
        .list_requests(&RequestListQuery {
            as_of_utc_ms: base + 10_800_000,
            limit: 2,
            cursor: None,
            tools: vec![],
            models: vec![],
            statuses: vec![],
            local_day: Some("2026-12-02".into()),
            from_day: None,
            to_day: None,
            keyword: None,
        })
        .unwrap();
    assert_eq!(page.rows.len(), 2);
    assert_eq!(page.rows[0].event_uid, "c");
    assert_eq!(page.rows[1].event_uid, "b");
    assert_eq!(page.rows[0].cost.label, "—");
    assert_eq!(page.rows[1].cost.label, "未定价");
    assert!(page.rows[1].cost.usd.is_none());
    let next = store
        .list_requests(&RequestListQuery {
            as_of_utc_ms: base + 10_800_000,
            limit: 2,
            cursor: page.next_cursor.clone(),
            tools: vec![],
            models: vec![],
            statuses: vec![],
            local_day: Some("2026-12-02".into()),
            from_day: None,
            to_day: None,
            keyword: None,
        })
        .unwrap();
    assert_eq!(next.rows.len(), 1);
    assert_eq!(next.rows[0].event_uid, "a");
    assert!(next.rows[0].cost.priced);
    assert!(next.next_cursor.is_none());

    let heat = store.heatmap(base + 20_000_000).unwrap();
    assert_eq!(heat.cells.len(), 53 * 7);
    assert_eq!(heat.week_starts_on, "monday");
    let today = heat
        .cells
        .iter()
        .find(|cell| cell.local_day == "2026-12-02")
        .unwrap();
    assert!(today.covered);
    assert!(today.total_tokens > 0);
    assert!(heat
        .cells
        .iter()
        .any(|cell| cell.in_future && !cell.covered));

    let hours = store
        .trend(&PeriodQuery {
            period: Period::Today,
            as_of_utc_ms: base + 20_000_000,
            tools: vec![],
        })
        .unwrap();
    assert_eq!(hours.len(), 24);

    let moved = store.set_timezone("UTC").unwrap();
    assert!(moved.affected_days.iter().any(|day| day == "2026-12-01"));
    let utc_summary = store
        .period_summary(&PeriodQuery {
            period: Period::All,
            as_of_utc_ms: base + 20_000_000,
            tools: vec![],
        })
        .unwrap();
    assert_eq!(utc_summary.timezone, "UTC");
    assert_eq!(utc_summary.requests, summary.requests);
}

#[test]
fn full_rows_must_satisfy_the_identity() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("ledger.sqlite3")).unwrap();
    let file_id = file(&mut store);
    let error = store
        .upsert_request(&NewRequest {
            event_uid: "bad".into(),
            tool: "codex".into(),
            account_key: None,
            session_id: "s".into(),
            thread_id: None,
            parent_thread_id: None,
            source_file_id: file_id,
            ts_utc_ms: 0,
            model_requested: None,
            model_actual: None,
            status: "ok".into(),
            tokens: NormalizedTokens {
                uncached_input: 1,
                cached_input: 0,
                cache_write: 0,
                visible_output: 0,
                reasoning_output: 0,
                total_tokens: 5,
                completeness: Completeness::Full,
            },
            duration_ms: None,
            workspace_path: None,
            dedup_shadow_of: None,
            is_uncertain: false,
        })
        .unwrap_err();
    assert!(error.to_string().contains("identity"));
}

#[test]
fn cache_write_without_ttl_is_unpriced_instead_of_a_partial_dollar_amount() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(Path::new(&dir.path().join("ledger.sqlite3"))).unwrap();
    let file_id = file(&mut store);
    let ts = 1_796_140_800_000i64;
    let day = store
        .upsert_request(&NewRequest {
            event_uid: "write".into(),
            tool: "codex".into(),
            account_key: None,
            session_id: "s".into(),
            thread_id: None,
            parent_thread_id: None,
            source_file_id: file_id,
            ts_utc_ms: ts,
            model_requested: None,
            model_actual: Some("gpt-6.1-terra".into()),
            status: "ok".into(),
            tokens: NormalizedTokens {
                uncached_input: 1_000,
                cached_input: 4_000,
                cache_write: 7_000,
                visible_output: 100,
                reasoning_output: 0,
                total_tokens: 12_100,
                completeness: Completeness::Full,
            },
            duration_ms: None,
            workspace_path: None,
            dedup_shadow_of: None,
            is_uncertain: false,
        })
        .unwrap();
    store.publish(&[day]).unwrap();
    let summary = store
        .period_summary(&PeriodQuery {
            period: Period::All,
            as_of_utc_ms: ts,
            tools: vec![],
        })
        .unwrap();
    assert_eq!(summary.unpriced_requests, 1);
    assert!(summary.estimated_cost_usd.is_none());
    assert_eq!(summary.cost_label, "未定价");
    let seen = store.inspect("write", ts).unwrap().unwrap();
    assert!(seen.row.cost.usd.is_none());
    assert_eq!(seen.row.cost.label, "未定价");
}
