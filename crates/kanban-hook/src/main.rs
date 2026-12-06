use kanban_core::schema::{
    enforce_line_cap, normalize, to_line, EnvInfo, Kind, NormalizeOptions, MAX_LINE_BYTES,
};
use kanban_core::{git, now_ms, paths};
use serde_json::Value;
use std::io::{Read, Write};
use std::time::Duration;

const WATCHDOG_MS: u64 = 800;
const MAX_STDIN: u64 = 1 << 20;

fn main() {
    // Codex Stop and Interrupt require valid JSON on stdout even if the rest of the hook fails.
    {
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(b"{}\n");
        let _ = out.flush();
    }
    let ms = std::env::var("KANBAN_HOOK_WATCHDOG_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(WATCHDOG_MS);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        std::process::exit(0);
    });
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
    std::env::var_os(name)
        .map(|v| !v.is_empty() && v != "0")
        .unwrap_or(false)
}

fn run() {
    let mut buf = Vec::new();
    let _ = std::io::stdin().take(MAX_STDIN).read_to_end(&mut buf);
    // A summarizer's own agent calls would otherwise generate more events to summarize.
    if env_flag("KANBAN_INTERNAL") {
        return;
    }
    let Ok(payload) = serde_json::from_slice::<Value>(&buf) else {
        return;
    };
    let agent = arg_agent();
    let env = EnvInfo {
        tmux_pane: std::env::var("TMUX_PANE").ok(),
        term_program: std::env::var("TERM_PROGRAM").ok(),
    };
    let opts = NormalizeOptions {
        store_text: !env_flag("KANBAN_NO_TEXT"),
    };
    let Some(mut ev) = normalize(&agent, &payload, now_ms(), env, &opts) else {
        return;
    };
    let clear_kind = match ev.kind() {
        Kind::SessionStart => ev.detail.source.as_deref(),
        Kind::SessionEnd => ev.detail.reason.as_deref(),
        _ => None,
    };
    if clear_kind == Some("clear") {
        ev.worktree = git::worktree_root(&ev.cwd);
        enforce_line_cap(&mut ev, MAX_LINE_BYTES);
    }

    // Exporting KANBAN_SESSION via CLAUDE_ENV_FILE would make nested agents target the parent session.
    let dir = paths::data_dir();
    if std::fs::create_dir_all(&dir).is_ok() {
        if let Ok(mut f) = kanban_core::task::open_append(&dir.join(paths::EVENTS_FILE)) {
            // Concurrent hooks can interleave separate writes, so pass the full line as one buffer.
            let _ = f.write_all(to_line(&ev).as_bytes());
        }
    }
}
