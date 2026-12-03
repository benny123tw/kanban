//! agentboard-hook：Claude Code／Codex 的 hook shim（DESIGN §4）。
//!
//! 保證：
//! - 一開始就印出 `{}` 並 flush，之後不管發生什麼（panic、逾時、寫檔失敗）stdout 都是合法 JSON。
//!   ✅ Codex `Stop`／`Interrupt` 要求 exit 0 時 stdout 是 JSON。
//! - 800ms watchdog，永遠 exit 0。
//! - `AGENTBOARD_INTERNAL` 有設就什麼都不記（防摘要程序遞迴）。
//! - 資料目錄：`AGENTBOARD_HOME` 優先，否則平台預設（見 agentboard_core::paths）。
//! - 只寫一行（單次 write + O_APPEND，≤ 8KB），新檔權限 0600。
//!
//! 用法：`agentboard-hook --agent claude|codex`

use agentboard_core::schema::{normalize, to_line, EnvInfo, NormalizeOptions};
use agentboard_core::{now_ms, paths};
use serde_json::Value;
use std::io::{Read, Write};
use std::time::Duration;

const WATCHDOG_MS: u64 = 800;
const MAX_STDIN: u64 = 1 << 20;

fn main() {
    // 1) 先輸出合法 JSON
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
    // 3) 主要工作；panic 也吞掉（release 是 panic=abort，exit code 會非 0，所以主邏輯不使用 unwrap）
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
            let _ = f.write_all(to_line(&ev).as_bytes()); // 單次 write
        }
    }

    // Claude：SessionStart 時把 session 鍵寫進 CLAUDE_ENV_FILE，之後 agent 跑的
    // `agentboard` 指令就知道自己是哪個 session（✅ 文件：SessionStart hook 可寫此檔；
    // ⚠️ 未實測，且 async hook 可能來不及，README 建議 SessionStart 用同步）。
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
