//! Live quota probes are intentionally stubs in this slice.
//!
//! Codex P0 quota comes from session-log `rate_limits` (`source_kind = log_snapshot`)
//! inside `collector-codex`. It is a snapshot with `sampled_at`, not a live reading.
//!
//! A future probe process must use Windows `CREATE_NO_WINDOW` (`0x08000000`), a hard
//! timeout, a single-flight lock, and a Job Object so the child cannot outlive the
//! parent. This crate does not spawn `codex app-server` and does not write
//! Antigravity `statusLine` config. It never reads `auth.json`.

use std::time::Duration;

/// `CREATE_NO_WINDOW` from the Windows process creation flags.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const PROBE_TIMEOUT: Duration = Duration::from_millis(4000);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// No live probe ran. Callers should keep the newest log snapshot.
    Unsupported { reason: &'static str },
}

pub trait QuotaProbe {
    fn id(&self) -> &'static str;
    fn probe(&self) -> ProbeOutcome;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CodexAppServerProbe;

impl QuotaProbe for CodexAppServerProbe {
    fn id(&self) -> &'static str {
        "codex-app-server"
    }

    fn probe(&self) -> ProbeOutcome {
        ProbeOutcome::Unsupported {
            reason:
                "codex app-server is not started in this build; use the log_snapshot quota rows",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AntigravityStatusLineProbe;

impl QuotaProbe for AntigravityStatusLineProbe {
    fn id(&self) -> &'static str {
        "antigravity-statusline"
    }

    fn probe(&self) -> ProbeOutcome {
        ProbeOutcome::Unsupported {
            reason: "statusLine installation is not implemented; CLI config is left untouched",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_do_not_pretend_to_be_live() {
        assert_eq!(CREATE_NO_WINDOW, 0x0800_0000);
        assert_eq!(PROBE_TIMEOUT.as_millis(), 4000);
        for probe in [
            CodexAppServerProbe.probe(),
            AntigravityStatusLineProbe.probe(),
        ] {
            match probe {
                ProbeOutcome::Unsupported { reason } => {
                    assert!(!reason.is_empty());
                    assert!(!reason.to_ascii_lowercase().contains("live reading"));
                }
            }
        }
    }
}
