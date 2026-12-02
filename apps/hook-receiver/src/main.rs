//! Future Antigravity `statusLine` receiver.
//!
//! This binary does not read stdin payloads into the ledger and does not create,
//! backup, or edit `~/.gemini/antigravity-cli/settings.json`. Installing the hook
//! is a later explicit-authorization step.

fn main() {
    let code = run();
    std::process::exit(code);
}

fn run() -> i32 {
    eprintln!(
        "agent-ledger-hook is not installed in this build. Refusing to read or write Antigravity CLI config."
    );
    2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_without_a_config_path() {
        assert_eq!(run(), 2);
    }
}
