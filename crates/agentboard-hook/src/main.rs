//! agentboard-hook: hook shim for Claude Code / Codex (DESIGN §4).
//!
//! Guarantees:
//! - Print `{}` and flush immediately, so stdout is valid JSON no matter what happens later (panic, timeout, write failure).
//!   ✅ Codex `Stop` / `Interrupt` require JSON on stdout when exiting 0.
//! - 800ms watchdog; always exit 0.
//! - If `AGENTBOARD_INTERNAL` is set, record nothing (prevents a summarizer loop).
//! - Data dir: `AGENTBOARD_HOME` wins, otherwise the platform default (see agentboard_core::paths).
//! - Write exactly one line (a single write + O_APPEND, ≤ 8KB); new files are mode 0600.
//!
//! Usage: `agentboard-hook --agent claude|codex`

use agentboard_core::schema::{normalize, to_line, EnvInfo, NormalizeOptions};
use agentboard_core::{now_ms, paths};
use serde_json::Value;
use std::io::{Read, Write};
use std::time::Duration;

const WATCHDOG_MS: u64 = 800;
const MAX_STDIN: u64 = 1 << 20;

fn main() {
    // 1) Emit valid JSON first
    {
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(b"{}\n");
        let _ = out.flush();
    }
    // 2) watchdog
    let ms = std::env::var("AGENTBOARD_HOOK_WATCHDOG_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(WATCHDOG_MS);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        std::process::exit(0);
    });
    // 3) Main work; swallow panics (release used to be panic=abort, which would exit non-zero, so the body avoids unwrap)
    let _ = std::panic::catch_unwind(run);
    std::process::exit(0);
}

fn arg_agent() -> String {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--agent" {
            return args.next().unwrap_or_default();
        }
        if let Some(v) = a.strip_prefix("--agent=") {
            return v.to_string();
        }
    }
    String::new()
}

fn env_flag(name: &str) -> bool {
    std::env::var_os(name).map(|v| !v.is_empty() && v != "0").unwrap_or(false)
}

fn run() {
    let mut buf = Vec::new();
    let _ = std::io::stdin().take(MAX_STDIN).read_to_end(&mut buf);
    if env_flag("AGENTBOARD_INTERNAL") {
        return;
    }
    let Ok(payload) = serde_json::from_slice::<Value>(&buf) else { return };
    let agent = arg_agent();
    let env = EnvInfo {
        tmux_pane: std::env::var("TMUX_PANE").ok(),
        term_program: std::env::var("TERM_PROGRAM").ok(),
    };
    let opts = NormalizeOptions { store_text: !env_flag("AGENTBOARD_NO_TEXT") };
    let Some(ev) = normalize(&agent, &payload, now_ms(), env, &opts) else { return };

    let dir = paths::data_dir();
    if std::fs::create_dir_all(&dir).is_ok() {
        if let Ok(mut f) = agentboard_core::task::open_append(&dir.join(paths::EVENTS_FILE)) {
            let _ = f.write_all(to_line(&ev).as_bytes()); // single write
        }
    }

    // Claude: on SessionStart, append the session key to CLAUDE_ENV_FILE so later
    // `agentboard` commands know which session they are (✅ docs: SessionStart hooks may write this file;
    // ⚠️ unverified, and an async hook may be too late; the README recommends a synchronous SessionStart).
    if ev.event == "SessionStart" && ev.agent == "claude" && !ev.session_id.is_empty() {
        if let Some(p) = std::env::var_os("CLAUDE_ENV_FILE").filter(|p| !p.is_empty()) {
            if ev.session_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
                    let _ = writeln!(f, "export AGENTBOARD_SESSION=claude:{}", ev.session_id);
                }
            }
        }
    }
}
