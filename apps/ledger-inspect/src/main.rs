//! Exercise the ledger without a UI.
//!
//! ```text
//! ledger-inspect ingest --db ledger.sqlite3 --codex ~/.codex --antigravity ~/.gemini/antigravity/brain
//! ledger-inspect summary --db ledger.sqlite3 --period today
//! ledger-inspect heatmap --db ledger.sqlite3
//! ledger-inspect list --db ledger.sqlite3 --limit 20
//! ledger-inspect show --db ledger.sqlite3 --id <event_uid>
//! ```

use std::{env, path::PathBuf, process::ExitCode};

use chrono::Utc;
use collector_antigravity::ingest_brain;
use collector_codex::ingest_codex;
use ledger_core::{Period, PeriodQuery, RequestListQuery, Store};
use serde::Serialize;

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    let command = args.first().map(String::as_str).unwrap_or("help");
    match command {
        "ingest" => ingest(&args[1..]),
        "summary" => summary(&args[1..]),
        "heatmap" => heatmap(&args[1..]),
        "list" => list(&args[1..]),
        "show" => show(&args[1..]),
        _ => Err(help()),
    }
}

fn ingest(args: &[String]) -> Result<(), String> {
    let db = flag(args, "--db")?;
    let mut store = Store::open(PathBuf::from(&db).as_path()).map_err(|error| error.to_string())?;
    if let Some(root) = optional(args, "--codex") {
        let report = ingest_codex(&mut store, PathBuf::from(root).as_path())
            .map_err(|error| error.to_string())?;
        print(&report)?;
    }
    if let Some(root) = optional(args, "--antigravity") {
        let report = ingest_brain(&mut store, PathBuf::from(root).as_path())
            .map_err(|error| error.to_string())?;
        print(&report)?;
    }
    if optional(args, "--codex").is_none() && optional(args, "--antigravity").is_none() {
        return Err("ingest needs --codex and/or --antigravity".into());
    }
    Ok(())
}

fn summary(args: &[String]) -> Result<(), String> {
    let store = open(args)?;
    let period =
        Period::parse(optional(args, "--period").unwrap_or("today")).ok_or("unknown --period")?;
    let summary = store
        .period_summary(&PeriodQuery {
            period,
            as_of_utc_ms: as_of(args),
            tools: vec![],
        })
        .map_err(|error| error.to_string())?;
    print(&summary)
}

fn heatmap(args: &[String]) -> Result<(), String> {
    let store = open(args)?;
    print(
        &store
            .heatmap(as_of(args))
            .map_err(|error| error.to_string())?,
    )
}

fn list(args: &[String]) -> Result<(), String> {
    let store = open(args)?;
    let limit = optional(args, "--limit")
        .and_then(|value| value.parse().ok())
        .unwrap_or(20);
    let page = store
        .list_requests(&RequestListQuery {
            as_of_utc_ms: as_of(args),
            limit,
            cursor: optional(args, "--cursor").map(str::to_owned),
            tools: vec![],
            models: vec![],
            statuses: vec![],
            local_day: optional(args, "--day").map(str::to_owned),
            from_day: None,
            to_day: None,
            keyword: optional(args, "--keyword").map(str::to_owned),
        })
        .map_err(|error| error.to_string())?;
    print(&page)
}

fn show(args: &[String]) -> Result<(), String> {
    let store = open(args)?;
    let id = flag(args, "--id")?;
    let row = store
        .inspect(&id, as_of(args))
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("no request {id}"))?;
    print(&row)
}

fn open(args: &[String]) -> Result<Store, String> {
    Store::open(PathBuf::from(flag(args, "--db")?).as_path()).map_err(|error| error.to_string())
}

fn as_of(args: &[String]) -> i64 {
    optional(args, "--as-of")
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| Utc::now().timestamp_millis())
}

fn flag(args: &[String], name: &str) -> Result<String, String> {
    optional(args, name)
        .map(str::to_owned)
        .ok_or_else(|| format!("missing {name}"))
}

fn optional<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1))
        .map(String::as_str)
}

fn print(value: &impl Serialize) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(|error| error.to_string())?
    );
    Ok(())
}

fn help() -> String {
    "ledger-inspect ingest|summary|heatmap|list|show --db <path>".to_owned()
}
