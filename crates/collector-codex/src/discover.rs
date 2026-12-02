use std::{env, path::PathBuf};

use ledger_core::discover_wsl_homes;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodexRoot {
    pub path: PathBuf,
    pub origin: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct CodexDiscovery {
    pub roots: Vec<CodexRoot>,
    pub diagnostics: Vec<String>,
}

pub fn codex_home() -> Option<PathBuf> {
    env::var_os("CODEX_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| user_home().map(|home| home.join(".codex")))
}

fn user_home() -> Option<PathBuf> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Native `$CODEX_HOME` or `%USERPROFILE%\.codex`, plus WSL2 homes when they can be listed.
/// An unreachable WSL share is reported and does not remove the native root.
pub fn discover_codex_roots() -> CodexDiscovery {
    let mut discovery = CodexDiscovery::default();
    match codex_home() {
        Some(path) => discovery.roots.push(CodexRoot {
            path,
            origin: "native",
        }),
        None => discovery
            .diagnostics
            .push("未设置 CODEX_HOME，也没有用户主目录，跳过本机 Codex 根。".to_owned()),
    }
    let (homes, diagnostics) = discover_wsl_homes();
    discovery.diagnostics.extend(diagnostics);
    for home in homes {
        discovery.roots.push(CodexRoot {
            path: home.unc_home.join(".codex"),
            origin: "wsl",
        });
    }
    discovery
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_reports_wsl_without_failing() {
        let found = discover_codex_roots();
        if cfg!(windows) {
            assert!(
                found.roots.iter().any(|root| root.origin == "native")
                    || !found.diagnostics.is_empty()
            );
        } else {
            assert!(found.diagnostics.iter().any(|line| line.contains("WSL")));
        }
    }
}
