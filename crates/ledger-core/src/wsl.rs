//! WSL2 home discovery. Failure here is a diagnostic, never a failed native scan.
//!
//! This layer only lists `\\wsl.localhost\<distro>\home\<user>`. It does not start
//! `wsl.exe` and it does not read `auth.json`.

#[cfg(windows)]
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WslHome {
    pub distro: String,
    pub unc_home: PathBuf,
}

pub fn discover_wsl_homes() -> (Vec<WslHome>, Vec<String>) {
    #[cfg(windows)]
    {
        discover_windows()
    }
    #[cfg(not(windows))]
    {
        (
            Vec::new(),
            vec![
                "WSL2 路径发现只在 Windows 上枚举 \\\\wsl.localhost。当前系统没有 WSL 枚举器，已跳过，不阻断本机目录扫描。"
                    .to_owned(),
            ],
        )
    }
}

#[cfg(windows)]
fn discover_windows() -> (Vec<WslHome>, Vec<String>) {
    let mut homes = Vec::new();
    let mut diagnostics = Vec::new();
    let root = PathBuf::from(r"\\wsl.localhost");
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) => {
            diagnostics.push(format!(
                "无法读取 \\\\wsl.localhost（{error}）。请确认 WSL 实例已启动。已跳过 WSL 目录，本机扫描继续。"
            ));
            return (homes, diagnostics);
        }
    };
    for entry in entries {
        let Ok(entry) = entry else {
            diagnostics.push("枚举 \\\\wsl.localhost 时有一项无法读取，已跳过该项。".to_owned());
            continue;
        };
        let distro = entry.file_name().to_string_lossy().into_owned();
        let home_root = entry.path().join("home");
        match fs::read_dir(&home_root) {
            Ok(users) => {
                for user in users.flatten() {
                    if user.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                        homes.push(WslHome {
                            distro: distro.clone(),
                            unc_home: user.path(),
                        });
                    }
                }
            }
            Err(error) => diagnostics.push(format!(
                "无法读取 \\\\wsl.localhost\\{distro}\\home（{error}）。"
            )),
        }
    }
    (homes, diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_windows_discovery_degrades_with_a_diagnostic() {
        let (homes, diagnostics) = discover_wsl_homes();
        if cfg!(windows) {
            let _ = (homes, diagnostics);
        } else {
            assert!(homes.is_empty());
            assert!(diagnostics.iter().any(|line| line.contains("WSL")));
        }
    }
}
