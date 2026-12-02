//! Query bounds checked before any ledger read. The webview does not get to widen them.

use url::Url;

pub fn trusted_shell_url(url: &Url) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if !matches!(url.path(), "" | "/" | "/index.html") {
        return false;
    }
    matches!(
        (url.scheme(), url.host_str(), url.port()),
        ("http" | "https" | "tauri", Some("tauri.localhost"), None)
            | ("tauri", Some("localhost"), None)
            | ("http", Some("127.0.0.1") | Some("localhost"), Some(1420))
    )
}

pub fn resolve_as_of(requested: Option<i64>, now_ms: i64) -> Result<i64, String> {
    match requested {
        None => Ok(now_ms),
        Some(value) if (0..=now_ms.saturating_add(60_000)).contains(&value) => Ok(value),
        Some(_) => Err("as_of_utc_ms 超出当前快照允许的范围。".into()),
    }
}

pub fn tools(values: &[String]) -> Result<Vec<String>, String> {
    if values.len() > 2 {
        return Err("工具筛选只接受 Codex 与 Antigravity。".into());
    }
    let mut out = Vec::new();
    for value in values {
        match value.as_str() {
            "codex" | "antigravity" => out.push(value.clone()),
            _ => return Err(format!("未知工具「{value}」。")),
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

pub fn period(value: &str) -> Result<ledger_core::Period, String> {
    ledger_core::Period::parse(value).ok_or_else(|| format!("未知周期「{value}」。"))
}

pub fn page_limit(value: u32) -> u32 {
    value.clamp(1, 100)
}

pub fn local_day(value: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = value.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    let bytes = value.as_bytes();
    let shape = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit());
    if !shape || chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").is_err() {
        return Err("日期需要 YYYY-MM-DD。".into());
    }
    Ok(Some(value.to_owned()))
}

pub fn keyword(value: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = value.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    if value.chars().count() > 80 || value.chars().any(|ch| ch.is_control()) {
        return Err("搜索词过长或含有控制字符。".into());
    }
    Ok(Some(value.to_owned()))
}

pub fn cursor(value: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = value.filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    if value.len() > 512 || value.chars().any(|ch| ch.is_control() && ch != '\n') {
        return Err("分页游标无效。".into());
    }
    let (ts, uid) = value
        .split_once('\n')
        .ok_or_else(|| "分页游标无效。".to_owned())?;
    if ts.parse::<i64>().is_err() || uid.is_empty() || uid.len() > 400 {
        return Err("分页游标无效。".into());
    }
    Ok(Some(value.to_owned()))
}

pub fn event_uid(value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 400 || value.chars().any(|ch| ch.is_control()) {
        return Err("请求编号无效。".into());
    }
    Ok(())
}

pub fn appearance(value: &str) -> Result<&'static str, String> {
    match value {
        "system" => Ok("system"),
        "light" => Ok("light"),
        "dark" => Ok("dark"),
        _ => Err("外观只接受跟随系统、浅色或深色。".into()),
    }
}

pub fn roots(values: &[String]) -> Result<Vec<String>, String> {
    if values.len() > 8 {
        return Err("每个工具最多 8 个目录。".into());
    }
    let mut out = Vec::new();
    for value in values {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.len() > 512 || trimmed.chars().any(|ch| ch.is_control()) {
            return Err(format!("目录无效：{trimmed}"));
        }
        if std::path::Path::new(trimmed)
            .file_name()
            .and_then(|name| name.to_str())
            == Some("auth.json")
        {
            return Err("不会把 auth.json 当作扫描目录。".into());
        }
        if !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_owned());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_urls_match_the_desktop_origins_only() {
        assert!(trusted_shell_url(
            &Url::parse("http://tauri.localhost/").unwrap()
        ));
        assert!(trusted_shell_url(
            &Url::parse("https://tauri.localhost/index.html").unwrap()
        ));
        assert!(trusted_shell_url(
            &Url::parse("http://127.0.0.1:1420/").unwrap()
        ));
        assert!(trusted_shell_url(&Url::parse("tauri://localhost").unwrap()));
        assert!(!trusted_shell_url(
            &Url::parse("https://tauri.localhost/assets/app.js").unwrap()
        ));
        assert!(!trusted_shell_url(
            &Url::parse("http://127.0.0.1:1420/evil").unwrap()
        ));
        assert!(!trusted_shell_url(
            &Url::parse("https://example.com/").unwrap()
        ));
    }

    #[test]
    fn as_of_cannot_see_past_a_short_skew() {
        assert_eq!(resolve_as_of(None, 50).unwrap(), 50);
        assert_eq!(resolve_as_of(Some(40), 50).unwrap(), 40);
        assert!(resolve_as_of(Some(50 + 120_000), 50).is_err());
        assert!(tools(&["codex".into(), "shell".into()]).is_err());
        assert_eq!(page_limit(10_000), 100);
    }
}
