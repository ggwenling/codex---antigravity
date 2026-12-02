//! Read models. Prices are applied here, per request, and are not stored.

use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{params_from_iter, types::ToSqlOutput, ToSql};
use serde::{Deserialize, Serialize};

use crate::pricing::Catalog;
use crate::store::Store;
use crate::tokens::{cache_hit_rate, Completeness};
use crate::{local_parts, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Period {
    #[serde(rename = "today")]
    Today,
    #[serde(rename = "7d")]
    Days7,
    #[serde(rename = "30d")]
    Days30,
    #[serde(rename = "all")]
    All,
}

impl Period {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "today" | "Today" => Some(Self::Today),
            "7d" | "7D" => Some(Self::Days7),
            "30d" | "30D" => Some(Self::Days30),
            "all" | "All" => Some(Self::All),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Days7 => "7d",
            Self::Days30 => "30d",
            Self::All => "all",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PeriodQuery {
    pub period: Period,
    pub as_of_utc_ms: i64,
    pub tools: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeriodSummary {
    pub period: String,
    pub timezone: String,
    pub range_start_day: Option<String>,
    pub range_end_day: Option<String>,
    pub as_of_utc_ms: i64,
    pub total_tokens: u64,
    pub uncached_input: u64,
    pub cached_input: u64,
    pub cache_write: u64,
    pub visible_output: u64,
    pub reasoning_output: u64,
    pub cache_hit_rate: Option<f64>,
    pub requests: u64,
    pub estimated_cost_usd: Option<f64>,
    pub cost_state: String,
    pub cost_label: String,
    pub unpriced_requests: u64,
    pub priced_requests: u64,
    pub activity_only_requests: u64,
    pub total_only_requests: u64,
    pub uncertain_requests: u64,
    pub price_version: String,
    pub cost_basis: String,
    pub cost_basis_label: String,
    pub price_note: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendBucket {
    pub key: String,
    pub total_tokens: u64,
    pub requests: u64,
    pub estimated_cost_usd: Option<f64>,
    pub unpriced_requests: u64,
    pub activity_only_requests: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakdownRow {
    pub key: String,
    pub total_tokens: u64,
    pub requests: u64,
    pub token_share: f64,
    pub estimated_cost_usd: Option<f64>,
    pub unpriced_requests: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Breakdowns {
    pub by_tool: Vec<BreakdownRow>,
    pub by_model: Vec<BreakdownRow>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatCell {
    pub local_day: String,
    pub week_index: u16,
    pub weekday: u8,
    pub total_tokens: u64,
    pub requests: u64,
    pub covered: bool,
    pub in_future: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Heatmap {
    pub start_day: String,
    pub end_day: String,
    pub week_starts_on: &'static str,
    pub cells: Vec<HeatCell>,
}

#[derive(Clone, Debug)]
pub struct RequestListQuery {
    pub as_of_utc_ms: i64,
    pub limit: u32,
    pub cursor: Option<String>,
    pub tools: Vec<String>,
    pub models: Vec<String>,
    pub statuses: Vec<String>,
    pub local_day: Option<String>,
    pub from_day: Option<String>,
    pub to_day: Option<String>,
    pub keyword: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CostView {
    pub usd: Option<f64>,
    pub priced: bool,
    pub label: String,
    pub price_version: Option<String>,
    pub basis: Option<String>,
    pub basis_label: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestRow {
    pub event_uid: String,
    pub ts_utc_ms: i64,
    pub local_day: String,
    pub local_hour: i64,
    pub tool: String,
    pub model_actual: Option<String>,
    pub model_requested: Option<String>,
    pub status: String,
    pub display_status: String,
    pub display_status_label: String,
    pub token_completeness: String,
    pub total_tokens: u64,
    pub uncached_input: u64,
    pub cached_input: u64,
    pub cache_write: u64,
    pub visible_output: u64,
    pub reasoning_output: u64,
    pub cache_hit_rate: Option<f64>,
    pub cost: CostView,
    pub session_id: String,
    pub is_uncertain: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestPage {
    pub as_of_utc_ms: i64,
    pub rows: Vec<RequestRow>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaView {
    pub tool: String,
    pub account_key: String,
    pub bucket_id: String,
    pub used_ratio: Option<f64>,
    pub remaining_label: Option<String>,
    pub resets_at_utc_ms: Option<i64>,
    pub sampled_at_utc_ms: i64,
    pub source_kind: String,
    pub freshness: String,
    pub label: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inspector {
    pub row: RequestRow,
    pub thread_id: Option<String>,
    pub parent_thread_id: Option<String>,
    pub account_key: Option<String>,
    pub workspace_path: Option<String>,
    pub duration_ms: Option<i64>,
    pub source_root: String,
    pub source_rel_path: String,
    pub dedup_shadow_of: Option<String>,
    pub quotas: Vec<QuotaView>,
}

#[derive(Clone, Debug)]
struct Fact {
    ts: i64,
    day: String,
    hour: i64,
    tool: String,
    model: Option<String>,
    completeness: String,
    uncached: i64,
    cached: i64,
    write: i64,
    visible: i64,
    reasoning: i64,
    total: i64,
    uncertain: bool,
}

enum Arg {
    I(i64),
    T(String),
}

impl ToSql for Arg {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        match self {
            Self::I(value) => value.to_sql(),
            Self::T(value) => value.to_sql(),
        }
    }
}

enum Money {
    Empty,
    Activity,
    Unpriced,
    Estimated(f64),
}

impl Store {
    pub fn period_summary(&self, query: &PeriodQuery) -> Result<PeriodSummary> {
        let facts = self.load_facts(query)?;
        let (start, end) = period_bounds(self.tz, query.as_of_utc_ms, query.period);
        let acc = accumulate(&self.catalog, &facts);
        let money = money_of(acc.requests, acc.activity_only, acc.any_priced, acc.cost);
        Ok(PeriodSummary {
            period: query.period.as_str().to_owned(),
            timezone: self.tz_name.clone(),
            range_start_day: start,
            range_end_day: end,
            as_of_utc_ms: query.as_of_utc_ms,
            total_tokens: acc.total_tokens,
            uncached_input: acc.uncached,
            cached_input: acc.cached,
            cache_write: acc.write,
            visible_output: acc.visible,
            reasoning_output: acc.reasoning,
            cache_hit_rate: cache_hit_rate(acc.uncached, acc.cached, acc.write),
            requests: acc.requests,
            estimated_cost_usd: money.usd(),
            cost_state: money.state().to_owned(),
            cost_label: money.label(),
            unpriced_requests: acc.unpriced,
            priced_requests: acc.priced,
            activity_only_requests: acc.activity_only,
            total_only_requests: acc.total_only,
            uncertain_requests: acc.uncertain,
            price_version: self.catalog.price_version().to_owned(),
            cost_basis: self.catalog.basis().to_owned(),
            cost_basis_label: self.catalog.basis_label().to_owned(),
            price_note: "订阅用量按 API 清单等价估算，不是账单金额".to_owned(),
        })
    }

    pub fn trend(&self, query: &PeriodQuery) -> Result<Vec<TrendBucket>> {
        let facts = self.load_facts(query)?;
        let (end_day, _) = local_parts(self.tz, query.as_of_utc_ms);
        let end = parse_day(&end_day);
        match query.period {
            Period::Today => {
                let mut buckets = (0..24)
                    .map(|hour| TrendBucket {
                        key: format!("{hour:02}"),
                        total_tokens: 0,
                        requests: 0,
                        estimated_cost_usd: None,
                        unpriced_requests: 0,
                        activity_only_requests: 0,
                    })
                    .collect::<Vec<_>>();
                for fact in &facts {
                    let slot = &mut buckets[usize::try_from(fact.hour).unwrap_or(0).min(23)];
                    fold_bucket(&self.catalog, slot, fact);
                }
                for slot in &mut buckets {
                    slot.estimated_cost_usd = bucket_cost(slot);
                }
                Ok(buckets)
            }
            Period::Days7 | Period::Days30 => {
                let len = if query.period == Period::Days7 { 6 } else { 29 };
                let start = end - Duration::days(len);
                let mut days = Vec::new();
                let mut cursor = start;
                while cursor <= end {
                    days.push(cursor);
                    cursor += Duration::days(1);
                }
                let mut buckets = days
                    .iter()
                    .map(|day| TrendBucket {
                        key: day.to_string(),
                        total_tokens: 0,
                        requests: 0,
                        estimated_cost_usd: None,
                        unpriced_requests: 0,
                        activity_only_requests: 0,
                    })
                    .collect::<Vec<_>>();
                for fact in &facts {
                    if let Some(slot) = buckets.iter_mut().find(|slot| slot.key == fact.day) {
                        fold_bucket(&self.catalog, slot, fact);
                    }
                }
                for slot in &mut buckets {
                    slot.estimated_cost_usd = bucket_cost(slot);
                }
                Ok(buckets)
            }
            Period::All => {
                let mut keys = facts
                    .iter()
                    .map(|fact| fact.day.clone())
                    .collect::<Vec<_>>();
                keys.sort();
                keys.dedup();
                let mut buckets = keys
                    .iter()
                    .map(|day| TrendBucket {
                        key: day.clone(),
                        total_tokens: 0,
                        requests: 0,
                        estimated_cost_usd: None,
                        unpriced_requests: 0,
                        activity_only_requests: 0,
                    })
                    .collect::<Vec<_>>();
                for fact in &facts {
                    if let Some(slot) = buckets.iter_mut().find(|slot| slot.key == fact.day) {
                        fold_bucket(&self.catalog, slot, fact);
                    }
                }
                for slot in &mut buckets {
                    slot.estimated_cost_usd = bucket_cost(slot);
                }
                Ok(buckets)
            }
        }
    }

    pub fn breakdowns(&self, query: &PeriodQuery) -> Result<Breakdowns> {
        let facts = self.load_facts(query)?;
        Ok(Breakdowns {
            by_tool: group_by(&self.catalog, &facts, |fact| fact.tool.clone()),
            by_model: group_by(&self.catalog, &facts, |fact| {
                fact.model
                    .clone()
                    .filter(|model| !model.is_empty())
                    .unwrap_or_else(|| "__unknown__".to_owned())
            }),
        })
    }

    pub fn heatmap(&self, as_of_utc_ms: i64) -> Result<Heatmap> {
        self.heatmap_for(as_of_utc_ms, &[])
    }

    pub fn heatmap_for(&self, as_of_utc_ms: i64, tools: &[String]) -> Result<Heatmap> {
        let (end_text, _) = local_parts(self.tz, as_of_utc_ms);
        let end = parse_day(&end_text);
        let end_monday = end - Duration::days(i64::from(end.weekday().num_days_from_monday()));
        let start = end_monday - Duration::days(52 * 7);
        let end_sunday = end_monday + Duration::days(6);
        let mut totals = std::collections::BTreeMap::<String, (u64, u64)>::new();
        let mut sql = String::from(
            "SELECT local_day,
                    COALESCE(SUM(CASE WHEN token_completeness = 'activity_only' THEN 0 ELSE total_tokens END), 0),
                    COUNT(*)
             FROM requests
             WHERE dedup_shadow_of IS NULL AND ts_utc_ms <= ?1",
        );
        let mut args = vec![Arg::I(as_of_utc_ms)];
        push_in(&mut sql, &mut args, "tool", tools);
        sql.push_str(" GROUP BY local_day");
        let mut stmt = self.conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(args.iter()))?;
        while let Some(row) = rows.next()? {
            totals.insert(row.get(0)?, (u64_from(row.get(1)?), u64_from(row.get(2)?)));
        }
        let min_day = totals.keys().next().cloned();
        let mut cells = Vec::with_capacity(53 * 7);
        let mut cursor = start;
        let mut index = 0u16;
        while cursor <= end_sunday {
            let key = cursor.to_string();
            let in_future = cursor > end;
            let (tokens, requests) = totals.get(&key).copied().unwrap_or((0, 0));
            let covered = !in_future
                && min_day.as_ref().is_some_and(|min| {
                    key.as_str() >= min.as_str() && key.as_str() <= end_text.as_str()
                });
            cells.push(HeatCell {
                local_day: key,
                week_index: index / 7,
                weekday: (index % 7) as u8,
                total_tokens: tokens,
                requests,
                covered,
                in_future,
            });
            cursor += Duration::days(1);
            index += 1;
        }
        Ok(Heatmap {
            start_day: start.to_string(),
            end_day: end_sunday.to_string(),
            week_starts_on: "monday",
            cells,
        })
    }

    pub fn list_requests(&self, query: &RequestListQuery) -> Result<RequestPage> {
        let limit = query.limit.clamp(1, 200);
        let mut sql = String::from(
            "SELECT event_uid, ts_utc_ms, local_day, local_hour, tool, model_actual, model_requested,
                    status, token_completeness, total_tokens, uncached_input, cached_input, cache_write,
                    visible_output, reasoning_output, session_id, is_uncertain
             FROM requests
             WHERE dedup_shadow_of IS NULL AND ts_utc_ms <= ?",
        );
        let mut args = vec![Arg::I(query.as_of_utc_ms)];
        push_in(&mut sql, &mut args, "tool", &query.tools);
        push_in(&mut sql, &mut args, "model_actual", &query.models);
        push_in(&mut sql, &mut args, "status", &query.statuses);
        if let Some(day) = &query.local_day {
            sql.push_str(" AND local_day = ?");
            args.push(Arg::T(day.clone()));
        } else {
            if let Some(day) = &query.from_day {
                sql.push_str(" AND local_day >= ?");
                args.push(Arg::T(day.clone()));
            }
            if let Some(day) = &query.to_day {
                sql.push_str(" AND local_day <= ?");
                args.push(Arg::T(day.clone()));
            }
        }
        if let Some(keyword) = query
            .keyword
            .as_ref()
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
        {
            sql.push_str(
                " AND (instr(lower(session_id), lower(?)) > 0
                    OR instr(lower(coalesce(model_actual, '')), lower(?)) > 0
                    OR instr(lower(event_uid), lower(?)) > 0
                    OR instr(lower(coalesce(thread_id, '')), lower(?)) > 0)",
            );
            for _ in 0..4 {
                args.push(Arg::T(keyword.to_owned()));
            }
        }
        if let Some((ts, uid)) = query.cursor.as_deref().and_then(decode_cursor) {
            sql.push_str(" AND (ts_utc_ms < ? OR (ts_utc_ms = ? AND event_uid < ?))");
            args.push(Arg::I(ts));
            args.push(Arg::I(ts));
            args.push(Arg::T(uid));
        }
        sql.push_str(" ORDER BY ts_utc_ms DESC, event_uid DESC LIMIT ?");
        args.push(Arg::I(i64::from(limit)));
        let mut stmt = self.conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(args.iter()))?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(self.row_from(row)?);
        }
        let next_cursor = if out.len() == limit as usize {
            out.last()
                .map(|row| format!("{}\n{}", row.ts_utc_ms, row.event_uid))
        } else {
            None
        };
        Ok(RequestPage {
            as_of_utc_ms: query.as_of_utc_ms,
            rows: out,
            next_cursor,
        })
    }

    pub fn inspect(&self, event_uid: &str, as_of_utc_ms: i64) -> Result<Option<Inspector>> {
        let mut stmt = self.conn.prepare(
            "SELECT r.event_uid, r.ts_utc_ms, r.local_day, r.local_hour, r.tool, r.model_actual,
                    r.model_requested, r.status, r.token_completeness, r.total_tokens, r.uncached_input,
                    r.cached_input, r.cache_write, r.visible_output, r.reasoning_output, r.session_id,
                    r.is_uncertain, r.thread_id, r.parent_thread_id, r.account_key, r.workspace_path,
                    r.duration_ms, f.source_root, f.rel_path, r.dedup_shadow_of
             FROM requests r
             JOIN source_files f ON f.file_id = r.source_file_id
             WHERE r.event_uid = ?1",
        )?;
        let mut rows = stmt.query([event_uid])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let ts: i64 = row.get(1)?;
        if ts > as_of_utc_ms {
            return Ok(None);
        }
        let request = self.row_from(row)?;
        let thread_id = row.get(17)?;
        let parent_thread_id = row.get(18)?;
        let account_key = row.get(19)?;
        let workspace_path = row.get(20)?;
        let duration_ms = row.get(21)?;
        let source_root = row.get(22)?;
        let source_rel_path = row.get(23)?;
        let dedup_shadow_of = row.get(24)?;
        let tool: String = request.tool.clone();
        drop(rows);
        drop(stmt);
        let quotas = self.quotas_for(&tool, ts)?;
        Ok(Some(Inspector {
            row: request,
            thread_id,
            parent_thread_id,
            account_key,
            workspace_path,
            duration_ms,
            source_root,
            source_rel_path,
            dedup_shadow_of,
            quotas,
        }))
    }

    pub fn quotas(&self, tool: Option<&str>) -> Result<Vec<QuotaView>> {
        let mut sql = String::from(
            "SELECT tool, account_key, bucket_id, used_ratio, remaining_label, resets_at_utc_ms,
                    sampled_at_utc_ms, source_kind
             FROM quota_snapshots",
        );
        let mut args = Vec::new();
        if let Some(tool) = tool {
            sql.push_str(" WHERE tool = ?");
            args.push(Arg::T(tool.to_owned()));
        }
        sql.push_str(" ORDER BY tool, bucket_id");
        let mut stmt = self.conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(args.iter()))?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(quota_view(row)?);
        }
        Ok(out)
    }

    fn quotas_for(&self, tool: &str, as_of_utc_ms: i64) -> Result<Vec<QuotaView>> {
        let mut stmt = self.conn.prepare(
            "SELECT tool, account_key, bucket_id, used_ratio, remaining_label, resets_at_utc_ms,
                    sampled_at_utc_ms, source_kind
             FROM quota_snapshots
             WHERE tool = ?1 AND sampled_at_utc_ms <= ?2
             ORDER BY bucket_id",
        )?;
        let mut rows = stmt.query(rusqlite::params![tool, as_of_utc_ms])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(quota_view(row)?);
        }
        Ok(out)
    }

    fn load_facts(&self, query: &PeriodQuery) -> Result<Vec<Fact>> {
        let (start, end) = period_bounds(self.tz, query.as_of_utc_ms, query.period);
        let mut sql = String::from(
            "SELECT ts_utc_ms, local_day, local_hour, tool, model_actual, token_completeness,
                    uncached_input, cached_input, cache_write, visible_output, reasoning_output,
                    total_tokens, is_uncertain
             FROM requests
             WHERE dedup_shadow_of IS NULL AND ts_utc_ms <= ?",
        );
        let mut args = vec![Arg::I(query.as_of_utc_ms)];
        if let Some(start) = start {
            sql.push_str(" AND local_day >= ?");
            args.push(Arg::T(start));
        }
        if let Some(end) = end {
            sql.push_str(" AND local_day <= ?");
            args.push(Arg::T(end));
        }
        push_in(&mut sql, &mut args, "tool", &query.tools);
        let mut stmt = self.conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(args.iter()))?;
        let mut facts = Vec::new();
        while let Some(row) = rows.next()? {
            facts.push(Fact {
                ts: row.get(0)?,
                day: row.get(1)?,
                hour: row.get(2)?,
                tool: row.get(3)?,
                model: row.get(4)?,
                completeness: row.get(5)?,
                uncached: row.get(6)?,
                cached: row.get(7)?,
                write: row.get(8)?,
                visible: row.get(9)?,
                reasoning: row.get(10)?,
                total: row.get(11)?,
                uncertain: row.get::<_, i64>(12)? != 0,
            });
        }
        Ok(facts)
    }

    fn row_from(&self, row: &rusqlite::Row<'_>) -> Result<RequestRow> {
        let completeness: String = row.get(8)?;
        let uncached = u64_from(row.get(10)?);
        let cached = u64_from(row.get(11)?);
        let write = u64_from(row.get(12)?);
        let visible = u64_from(row.get(13)?);
        let reasoning = u64_from(row.get(14)?);
        let total = u64_from(row.get(9)?);
        let model: Option<String> = row.get(5)?;
        let status: String = row.get(7)?;
        let uncertain = row.get::<_, i64>(16)? != 0;
        let ts: i64 = row.get(1)?;
        let cost = cost_view(
            &self.catalog,
            &completeness,
            model.as_deref(),
            ts,
            uncached,
            cached,
            write,
            visible,
            reasoning,
        );
        let (display_status, display_status_label) =
            display_status(&status, &completeness, uncertain, cost.priced, &cost.label);
        let hit = if completeness == Completeness::Full.as_str() {
            cache_hit_rate(uncached, cached, write)
        } else {
            None
        };
        Ok(RequestRow {
            event_uid: row.get(0)?,
            ts_utc_ms: ts,
            local_day: row.get(2)?,
            local_hour: row.get(3)?,
            tool: row.get(4)?,
            model_actual: model,
            model_requested: row.get(6)?,
            status,
            display_status,
            display_status_label,
            token_completeness: completeness,
            total_tokens: total,
            uncached_input: uncached,
            cached_input: cached,
            cache_write: write,
            visible_output: visible,
            reasoning_output: reasoning,
            cache_hit_rate: hit,
            cost,
            session_id: row.get(15)?,
            is_uncertain: uncertain,
        })
    }
}

struct Acc {
    requests: u64,
    total_tokens: u64,
    uncached: u64,
    cached: u64,
    write: u64,
    visible: u64,
    reasoning: u64,
    priced: u64,
    unpriced: u64,
    activity_only: u64,
    total_only: u64,
    uncertain: u64,
    cost: f64,
    any_priced: bool,
}

fn accumulate(catalog: &Catalog, facts: &[Fact]) -> Acc {
    let mut acc = Acc {
        requests: 0,
        total_tokens: 0,
        uncached: 0,
        cached: 0,
        write: 0,
        visible: 0,
        reasoning: 0,
        priced: 0,
        unpriced: 0,
        activity_only: 0,
        total_only: 0,
        uncertain: 0,
        cost: 0.0,
        any_priced: false,
    };
    for fact in facts {
        acc.requests += 1;
        if fact.uncertain {
            acc.uncertain += 1;
        }
        match classify(catalog, fact) {
            Class::Activity => acc.activity_only += 1,
            Class::Unpriced { total_only } => {
                acc.unpriced += 1;
                acc.total_tokens += u64_from(fact.total);
                if total_only {
                    acc.total_only += 1;
                }
            }
            Class::Priced(usd) => {
                acc.priced += 1;
                acc.any_priced = true;
                acc.cost += usd;
                acc.total_tokens += u64_from(fact.total);
                acc.uncached += u64_from(fact.uncached);
                acc.cached += u64_from(fact.cached);
                acc.write += u64_from(fact.write);
                acc.visible += u64_from(fact.visible);
                acc.reasoning += u64_from(fact.reasoning);
            }
        }
    }
    acc
}

enum Class {
    Activity,
    Unpriced { total_only: bool },
    Priced(f64),
}

fn classify(catalog: &Catalog, fact: &Fact) -> Class {
    if fact.completeness == "activity_only" {
        return Class::Activity;
    }
    if fact.completeness != "full" {
        return Class::Unpriced {
            total_only: fact.completeness == "total_only",
        };
    }
    let output = fact.visible.saturating_add(fact.reasoning);
    match catalog.quote_exclusive(
        fact.model.as_deref().unwrap_or(""),
        fact.ts,
        fact.uncached,
        fact.cached,
        fact.write,
        output,
        None,
    ) {
        Some(quote) if quote.complete => Class::Priced(quote.usd),
        _ => Class::Unpriced { total_only: false },
    }
}

fn money_of(requests: u64, activity_only: u64, any_priced: bool, cost: f64) -> Money {
    if requests == 0 {
        Money::Empty
    } else if any_priced {
        Money::Estimated(cost)
    } else if activity_only == requests {
        Money::Activity
    } else {
        Money::Unpriced
    }
}

impl Money {
    fn usd(&self) -> Option<f64> {
        match self {
            Self::Empty => Some(0.0),
            Self::Estimated(usd) => Some(*usd),
            Self::Activity | Self::Unpriced => None,
        }
    }

    fn state(&self) -> &'static str {
        match self {
            Self::Empty => "no_usage",
            Self::Activity => "activity_only",
            Self::Unpriced => "unpriced",
            Self::Estimated(_) => "estimated",
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Empty => "$0.00".to_owned(),
            Self::Activity => "—".to_owned(),
            Self::Unpriced => "未定价".to_owned(),
            Self::Estimated(usd) => format_usd(*usd),
        }
    }
}

fn bucket_cost(slot: &TrendBucket) -> Option<f64> {
    // `fold_bucket` stashes a running sum in estimated_cost_usd only when a priced row exists,
    // using a sentinel via unpriced/activity counts. The field is Some(sum) during folding
    // and None when nothing was priced.
    if slot.estimated_cost_usd.is_some() {
        slot.estimated_cost_usd
    } else if slot.requests == 0 {
        Some(0.0)
    } else {
        None
    }
}

fn fold_bucket(catalog: &Catalog, slot: &mut TrendBucket, fact: &Fact) {
    slot.requests += 1;
    match classify(catalog, fact) {
        Class::Activity => slot.activity_only_requests += 1,
        Class::Unpriced { .. } => {
            slot.unpriced_requests += 1;
            slot.total_tokens += u64_from(fact.total);
        }
        Class::Priced(usd) => {
            slot.total_tokens += u64_from(fact.total);
            slot.estimated_cost_usd = Some(slot.estimated_cost_usd.unwrap_or(0.0) + usd);
        }
    }
}

fn group_by(
    catalog: &Catalog,
    facts: &[Fact],
    key_of: impl Fn(&Fact) -> String,
) -> Vec<BreakdownRow> {
    let mut rows: Vec<BreakdownRow> = Vec::new();
    for fact in facts {
        let key = key_of(fact);
        if let Some(row) = rows.iter_mut().find(|row| row.key == key) {
            add_breakdown(catalog, row, fact);
        } else {
            let mut row = BreakdownRow {
                key,
                total_tokens: 0,
                requests: 0,
                token_share: 0.0,
                estimated_cost_usd: None,
                unpriced_requests: 0,
            };
            add_breakdown(catalog, &mut row, fact);
            rows.push(row);
        }
    }
    let total = rows.iter().map(|row| row.total_tokens).sum::<u64>();
    for row in &mut rows {
        row.token_share = if total == 0 {
            0.0
        } else {
            row.total_tokens as f64 / total as f64
        };
        if row.estimated_cost_usd.is_none()
            && row.requests > 0
            && row.unpriced_requests == row.requests
        {
            row.estimated_cost_usd = None;
        }
    }
    rows.sort_by(|a, b| b.total_tokens.cmp(&a.total_tokens).then(a.key.cmp(&b.key)));
    rows
}

fn add_breakdown(catalog: &Catalog, row: &mut BreakdownRow, fact: &Fact) {
    row.requests += 1;
    match classify(catalog, fact) {
        Class::Activity => {}
        Class::Unpriced { .. } => {
            row.unpriced_requests += 1;
            row.total_tokens += u64_from(fact.total);
        }
        Class::Priced(usd) => {
            row.total_tokens += u64_from(fact.total);
            row.estimated_cost_usd = Some(row.estimated_cost_usd.unwrap_or(0.0) + usd);
        }
    }
}

fn period_bounds(
    tz: chrono_tz::Tz,
    as_of_utc_ms: i64,
    period: Period,
) -> (Option<String>, Option<String>) {
    let (end_day, _) = local_parts(tz, as_of_utc_ms);
    let end = parse_day(&end_day);
    match period {
        Period::Today => (Some(end.to_string()), Some(end.to_string())),
        Period::Days7 => (
            Some((end - Duration::days(6)).to_string()),
            Some(end.to_string()),
        ),
        Period::Days30 => (
            Some((end - Duration::days(29)).to_string()),
            Some(end.to_string()),
        ),
        Period::All => (None, None),
    }
}

#[allow(clippy::too_many_arguments)]
fn cost_view(
    catalog: &Catalog,
    completeness: &str,
    model: Option<&str>,
    ts: i64,
    uncached: u64,
    cached: u64,
    write: u64,
    visible: u64,
    reasoning: u64,
) -> CostView {
    if completeness == "activity_only" {
        return CostView {
            usd: None,
            priced: false,
            label: "—".to_owned(),
            price_version: None,
            basis: None,
            basis_label: None,
        };
    }
    if completeness != "full" {
        return unpriced_cost();
    }
    let output = i64::try_from(visible.saturating_add(reasoning)).unwrap_or(i64::MAX);
    match catalog.quote_exclusive(
        model.unwrap_or(""),
        ts,
        i64::try_from(uncached).unwrap_or(i64::MAX),
        i64::try_from(cached).unwrap_or(i64::MAX),
        i64::try_from(write).unwrap_or(i64::MAX),
        output,
        None,
    ) {
        Some(quote) if quote.complete => CostView {
            usd: Some(quote.usd),
            priced: true,
            label: format_usd(quote.usd),
            price_version: Some(quote.price_version),
            basis: Some(quote.basis),
            basis_label: Some(quote.basis_label),
        },
        _ => unpriced_cost(),
    }
}

fn unpriced_cost() -> CostView {
    CostView {
        usd: None,
        priced: false,
        label: "未定价".to_owned(),
        price_version: None,
        basis: None,
        basis_label: None,
    }
}

fn display_status(
    status: &str,
    completeness: &str,
    uncertain: bool,
    priced: bool,
    cost_label: &str,
) -> (String, String) {
    if status == "error" {
        return ("error".to_owned(), "失败".to_owned());
    }
    if status == "partial" || completeness != "full" || uncertain {
        return ("partial".to_owned(), "部分（信息不全）".to_owned());
    }
    if !priced || cost_label == "未定价" {
        return ("unpriced".to_owned(), "未定价".to_owned());
    }
    ("ok".to_owned(), "成功".to_owned())
}

fn quota_view(row: &rusqlite::Row<'_>) -> Result<QuotaView> {
    let source_kind: String = row.get(7)?;
    let sampled_at_utc_ms: i64 = row.get(6)?;
    let freshness = match source_kind.as_str() {
        "live_cli" | "statusline" => "live",
        _ => "snapshot",
    };
    let label = if freshness == "snapshot" {
        format!("日志快照 · 采样时间 {sampled_at_utc_ms}")
    } else {
        format!("实时 · {source_kind}")
    };
    Ok(QuotaView {
        tool: row.get(0)?,
        account_key: row.get(1)?,
        bucket_id: row.get(2)?,
        used_ratio: row.get(3)?,
        remaining_label: row.get(4)?,
        resets_at_utc_ms: row.get(5)?,
        sampled_at_utc_ms,
        source_kind,
        freshness: freshness.to_owned(),
        label,
    })
}

fn format_usd(usd: f64) -> String {
    if !usd.is_finite() {
        return "未定价".to_owned();
    }
    if usd == 0.0 {
        return "$0.00".to_owned();
    }
    let digits = if usd.abs() >= 0.01 { 2 } else { 6 };
    let mut text = format!("{usd:.digits$}");
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    format!("${text}")
}

fn u64_from(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

fn push_in(sql: &mut String, args: &mut Vec<Arg>, column: &str, values: &[String]) {
    if values.is_empty() {
        return;
    }
    sql.push_str(" AND ");
    sql.push_str(column);
    sql.push_str(" IN (");
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            sql.push(',');
        }
        sql.push('?');
        args.push(Arg::T(value.clone()));
    }
    sql.push(')');
}

fn decode_cursor(cursor: &str) -> Option<(i64, String)> {
    let (ts, uid) = cursor.split_once('\n')?;
    Some((ts.parse().ok()?, uid.to_owned()))
}

fn parse_day(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .unwrap_or_else(|_| NaiveDate::from_ymd_opt(1970, 1, 1).expect("valid civil date"))
}
