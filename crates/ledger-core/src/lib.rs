//! Agent Ledger domain core.
//!
//! Timezone conversion, token normalization, pricing, and keyset queries live here.
//! Collectors write facts; a future thin UI only renders these DTOs.
//! There is no meditation gate and no network call in this crate.

mod anchor;
mod migrate;
mod pricing;
mod query;
mod store;
mod tokens;
mod trust;
mod wsl;

pub use anchor::{head_tail_anchor, open_shared_read};
pub use pricing::{Catalog, Quote};
pub use query::{
    BreakdownRow, Breakdowns, CostView, HeatCell, Heatmap, Inspector, Period, PeriodQuery,
    PeriodSummary, QuotaView, RequestListQuery, RequestPage, RequestRow, TrendBucket,
};
pub use store::{
    rebuild_agg_days, upsert_quota_on, upsert_request_on, upsert_source_on, LedgerUpdated,
    NewRequest, QuotaDraft, SourceFileDraft, Store,
};
pub use tokens::{
    cache_hit_rate, normalize_codex_inclusive, CodexInclusive, Completeness, NormalizedTokens,
};
pub use trust::trusted_document_url;
pub use wsl::{discover_wsl_homes, WslHome};

use chrono::{DateTime, Timelike, Utc};
use chrono_tz::Tz;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid pricing catalog: {0}")]
    Pricing(String),
    #[error("unknown timezone: {0}")]
    Timezone(String),
    #[error("token identity violated for {0}")]
    Invariant(String),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

pub const DEFAULT_TIMEZONE: &str = "Asia/Hong_Kong";

pub(crate) fn parse_timezone(name: &str) -> Result<Tz> {
    name.parse::<Tz>()
        .map_err(|_| Error::Timezone(name.to_owned()))
}

pub(crate) fn local_parts(tz: Tz, ts_utc_ms: i64) -> (String, i64) {
    let dt = DateTime::<Utc>::from_timestamp_millis(ts_utc_ms).unwrap_or_else(epoch);
    let local = dt.with_timezone(&tz);
    (local.date_naive().to_string(), i64::from(local.hour()))
}

fn epoch() -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(0, 0).expect("unix epoch")
}

pub(crate) fn as_i64(value: u64, event_uid: &str) -> Result<i64> {
    i64::try_from(value).map_err(|_| Error::Invariant(event_uid.to_owned()))
}
