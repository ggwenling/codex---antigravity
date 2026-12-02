//! Turn ledger DTOs into the strings and scales the workbench draws.
//! Shares and labels are derived here so the webview does not reprice or rebucket.

use chrono::{DateTime, Timelike, Utc};
use chrono_tz::Tz;
use ledger_core::{Breakdowns, Heatmap, QuotaView, TrendBucket};

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendPoint {
    pub key: String,
    pub axis_label: String,
    pub total_tokens: u64,
    pub requests: u64,
    pub token_share: f64,
    pub request_share: f64,
    pub cost_label: String,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakdownItem {
    pub key: String,
    pub label: String,
    pub total_tokens: u64,
    pub requests: u64,
    pub token_share: f64,
    pub cost_label: String,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakdownView {
    pub by_tool: Vec<BreakdownItem>,
    pub by_model: Vec<BreakdownItem>,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatCellVm {
    pub local_day: String,
    pub week_index: u16,
    pub weekday: u8,
    pub total_tokens: u64,
    pub requests: u64,
    pub covered: bool,
    pub in_future: bool,
    pub token_level: u8,
    pub request_level: u8,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatView {
    pub start_day: String,
    pub end_day: String,
    pub week_starts_on: String,
    pub cells: Vec<HeatCellVm>,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaBucketVm {
    pub bucket_id: String,
    pub title: String,
    pub remaining_ratio: Option<f64>,
    pub remaining_text: String,
    pub reset_label: String,
    pub pressure: String,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaLane {
    pub tool: String,
    pub title: String,
    pub plan: Option<String>,
    pub buckets: Vec<QuotaBucketVm>,
    pub freshness: String,
    pub freshness_label: String,
    pub note: String,
}

pub fn clock(tz: Tz, ts_utc_ms: i64) -> String {
    let dt = DateTime::<Utc>::from_timestamp_millis(ts_utc_ms)
        .unwrap_or_else(|| DateTime::<Utc>::from_timestamp(0, 0).expect("unix epoch"))
        .with_timezone(&tz);
    format!("{:02}:{:02}:{:02}", dt.hour(), dt.minute(), dt.second())
}

pub fn present_trend(buckets: Vec<TrendBucket>) -> Vec<TrendPoint> {
    let max_tokens = buckets
        .iter()
        .map(|bucket| bucket.total_tokens)
        .max()
        .unwrap_or(0);
    let max_requests = buckets
        .iter()
        .map(|bucket| bucket.requests)
        .max()
        .unwrap_or(0);
    buckets
        .into_iter()
        .map(|bucket| {
            let axis_label = if bucket.key.len() == 2 {
                bucket.key.clone()
            } else {
                bucket.key.get(5..).unwrap_or(&bucket.key).replace('-', "/")
            };
            TrendPoint {
                token_share: share(bucket.total_tokens, max_tokens),
                request_share: share(bucket.requests, max_requests),
                cost_label: bucket_cost_label(&bucket),
                axis_label,
                key: bucket.key,
                total_tokens: bucket.total_tokens,
                requests: bucket.requests,
            }
        })
        .collect()
}

pub fn present_breakdowns(value: Breakdowns) -> BreakdownView {
    BreakdownView {
        by_tool: value.by_tool.into_iter().map(breakdown_item).collect(),
        by_model: value.by_model.into_iter().map(breakdown_item).collect(),
    }
}

pub fn present_heat(map: Heatmap) -> HeatView {
    let token_levels = levels(
        &map.cells
            .iter()
            .map(|cell| cell.total_tokens)
            .collect::<Vec<_>>(),
    );
    let request_levels = levels(
        &map.cells
            .iter()
            .map(|cell| cell.requests)
            .collect::<Vec<_>>(),
    );
    let cells = map
        .cells
        .into_iter()
        .enumerate()
        .map(|(index, cell)| HeatCellVm {
            token_level: token_levels[index],
            request_level: request_levels[index],
            local_day: cell.local_day,
            week_index: cell.week_index,
            weekday: cell.weekday,
            total_tokens: cell.total_tokens,
            requests: cell.requests,
            covered: cell.covered,
            in_future: cell.in_future,
        })
        .collect();
    HeatView {
        start_day: map.start_day,
        end_day: map.end_day,
        week_starts_on: map.week_starts_on.to_owned(),
        cells,
    }
}

pub fn present_quotas(rows: Vec<QuotaView>, as_of_utc_ms: i64) -> Vec<QuotaLane> {
    ["codex", "antigravity"]
        .into_iter()
        .map(|tool| lane(tool, &rows, as_of_utc_ms))
        .collect()
}

fn lane(tool: &str, rows: &[QuotaView], as_of_utc_ms: i64) -> QuotaLane {
    let mut buckets: Vec<&QuotaView> = rows.iter().filter(|row| row.tool == tool).collect();
    buckets.sort_by_key(|row| bucket_rank(&row.bucket_id));
    let title = match tool {
        "codex" => "Codex",
        "antigravity" => "Antigravity",
        _ => tool,
    };
    if buckets.is_empty() {
        return QuotaLane {
            tool: tool.to_owned(),
            title: title.to_owned(),
            plan: None,
            buckets: Vec::new(),
            freshness: "none".into(),
            freshness_label: "离线".into(),
            note: "尚无日志快照。这一版只显示日志里的采样。".into(),
        };
    }
    let sampled = buckets
        .iter()
        .map(|row| row.sampled_at_utc_ms)
        .max()
        .unwrap_or(0);
    let (freshness_label, stale) = age_label(sampled, as_of_utc_ms);
    let plan = buckets
        .iter()
        .find_map(|row| plan_name(&row.remaining_label));
    let buckets = buckets
        .into_iter()
        .map(|row| {
            let (remaining_ratio, remaining_text, pressure) = remaining(row.used_ratio);
            QuotaBucketVm {
                title: bucket_title(&row.bucket_id),
                reset_label: reset_label(row.resets_at_utc_ms, as_of_utc_ms),
                bucket_id: row.bucket_id.clone(),
                remaining_ratio,
                remaining_text,
                pressure,
            }
        })
        .collect();
    QuotaLane {
        tool: tool.to_owned(),
        title: title.to_owned(),
        plan,
        buckets,
        freshness: if stale { "stale" } else { "snapshot" }.into(),
        freshness_label,
        note: "日志快照，不是实时读数。".into(),
    }
}

fn breakdown_item(row: ledger_core::BreakdownRow) -> BreakdownItem {
    let label = match row.key.as_str() {
        "codex" => "Codex".into(),
        "antigravity" => "Antigravity".into(),
        "__unknown__" | "" => "未知模型".into(),
        other => other.to_owned(),
    };
    let cost_label = if row.requests == 0 {
        "—".into()
    } else if let Some(usd) = row.estimated_cost_usd {
        format_usd(usd)
    } else if row.unpriced_requests > 0 {
        "未定价".into()
    } else {
        "—".into()
    };
    BreakdownItem {
        key: row.key,
        label,
        total_tokens: row.total_tokens,
        requests: row.requests,
        token_share: row.token_share,
        cost_label,
    }
}

fn bucket_cost_label(bucket: &TrendBucket) -> String {
    if bucket.requests == 0 {
        return "—".into();
    }
    if let Some(usd) = bucket.estimated_cost_usd {
        return format_usd(usd);
    }
    if bucket.unpriced_requests > 0 {
        "未定价".into()
    } else if bucket.activity_only_requests == bucket.requests {
        "—".into()
    } else {
        "未定价".into()
    }
}

fn format_usd(usd: f64) -> String {
    if !usd.is_finite() {
        return "未定价".into();
    }
    if usd == 0.0 {
        return "$0.00".into();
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

fn share(value: u64, max: u64) -> f64 {
    if max == 0 {
        0.0
    } else {
        value as f64 / max as f64
    }
}

fn levels(values: &[u64]) -> Vec<u8> {
    let max = values.iter().copied().max().unwrap_or(0);
    values
        .iter()
        .map(|value| {
            if *value == 0 || max == 0 {
                0
            } else {
                ((*value as f64 / max as f64) * 4.0).ceil() as u8
            }
            .clamp(0, 4)
        })
        .collect()
}

fn remaining(used: Option<f64>) -> (Option<f64>, String, String) {
    let Some(used) = used.filter(|value| value.is_finite()) else {
        return (None, "剩余未知".into(), "normal".into());
    };
    let used = used.clamp(0.0, 1.0);
    let remaining = 1.0 - used;
    let percent = (remaining * 100.0).round() as i64;
    let pressure = if used >= 0.90 {
        "danger"
    } else if used >= 0.75 {
        "warn"
    } else {
        "normal"
    };
    (Some(remaining), format!("剩 {percent}%"), pressure.into())
}

fn reset_label(resets_at_utc_ms: Option<i64>, as_of_utc_ms: i64) -> String {
    let Some(at) = resets_at_utc_ms else {
        return "重置时间未知".into();
    };
    if at <= as_of_utc_ms {
        return "重置点已过".into();
    }
    let minutes = (at - as_of_utc_ms) / 60_000;
    if minutes < 60 {
        format!("{minutes} 分后重置")
    } else {
        format!("{} 小时 {} 分后重置", minutes / 60, minutes % 60)
    }
}

fn age_label(sampled_at_utc_ms: i64, as_of_utc_ms: i64) -> (String, bool) {
    let minutes = as_of_utc_ms.saturating_sub(sampled_at_utc_ms).max(0) / 60_000;
    let text = if minutes < 1 {
        "快照 · 刚刚".to_owned()
    } else if minutes < 60 {
        format!("快照 · {minutes} 分钟前")
    } else if minutes < 48 * 60 {
        format!("快照 · {} 小时前", minutes / 60)
    } else {
        format!("快照 · {} 天前", minutes / (60 * 24))
    };
    (text, minutes > 15)
}

fn bucket_title(bucket_id: &str) -> String {
    match bucket_id {
        "5h_window" => "5 小时窗".into(),
        "weekly" => "周窗".into(),
        other => other.to_owned(),
    }
}

fn bucket_rank(bucket_id: &str) -> u8 {
    match bucket_id {
        "5h_window" => 0,
        "weekly" => 1,
        _ => 2,
    }
}

fn plan_name(label: &Option<String>) -> Option<String> {
    let value = label.as_deref()?.trim();
    if value.is_empty() {
        return None;
    }
    Some(match value {
        "plus" => "Plus".into(),
        "pro" => "Pro".into(),
        "team" => "Team".into(),
        other => other.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ledger_core::QuotaView;

    fn quota(bucket: &str, used: f64, sampled: i64) -> QuotaView {
        QuotaView {
            tool: "codex".into(),
            account_key: "default".into(),
            bucket_id: bucket.into(),
            used_ratio: Some(used),
            remaining_label: Some("plus".into()),
            resets_at_utc_ms: Some(sampled - 1),
            sampled_at_utc_ms: sampled,
            source_kind: "log_snapshot".into(),
            freshness: "snapshot".into(),
            label: "日志快照".into(),
        }
    }

    #[test]
    fn snapshot_age_is_never_labeled_live() {
        let lanes = present_quotas(
            vec![quota("5h_window", 0.22, 1_000)],
            1_000 + 5 * 86_400_000,
        );
        let codex = &lanes[0];
        assert_eq!(codex.freshness, "stale");
        assert!(codex.freshness_label.starts_with("快照"));
        assert!(!codex.freshness_label.contains("实时"));
        assert_eq!(codex.buckets[0].remaining_text, "剩 78%");
        assert_eq!(codex.plan.as_deref(), Some("Plus"));
        let empty = &lanes[1];
        assert_eq!(empty.freshness, "none");
        assert!(empty.buckets.is_empty());
        assert!(!empty.freshness_label.contains("实时"));
    }

    #[test]
    fn heat_levels_stay_inside_five_steps() {
        let mut map = Heatmap {
            start_day: "2026-01-01".into(),
            end_day: "2026-01-02".into(),
            week_starts_on: "monday",
            cells: Vec::new(),
        };
        for (day, tokens) in [("2026-01-01", 0u64), ("2026-01-02", 10), ("2026-01-03", 40)] {
            map.cells.push(ledger_core::HeatCell {
                local_day: day.into(),
                week_index: 0,
                weekday: 0,
                total_tokens: tokens,
                requests: tokens,
                covered: tokens > 0,
                in_future: false,
            });
        }
        let view = present_heat(map);
        assert_eq!(view.cells[0].token_level, 0);
        assert_eq!(view.cells[2].token_level, 4);
        assert!(view.cells.iter().all(|cell| cell.token_level <= 4));
    }
}
