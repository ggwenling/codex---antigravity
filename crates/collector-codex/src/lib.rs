//! Read-only Codex collector.
//!
//! The streaming parser, checkpoint resume, modern/legacy shadowing, and fork-parent
//! dedup are ported from `person`'s `src-tauri/src/codex_usage`. Meditation-gate checks
//! are not part of this crate. `auth.json` is never opened.

mod discover;
mod parser;
mod project;
mod scan;

pub use discover::{discover_codex_roots, CodexDiscovery, CodexRoot};
pub use scan::{ingest_codex, query_today, scan_root, ScanReport, UsageSummary};
