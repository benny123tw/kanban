//! 資料目錄。`AGENTBOARD_HOME` 永遠優先（測試一律用它，絕不碰真實目錄）。
//!
//! - macOS：`~/Library/Application Support/AgentBoard`（⚠️ 這個分支在 Linux 上無法執行驗證）
//! - Linux／其他：`$XDG_DATA_HOME/agentboard`，沒設就 `~/.local/share/agentboard`

use std::path::PathBuf;

pub const HOME_ENV: &str = "AGENTBOARD_HOME";
pub const EVENTS_FILE: &str = "events.jsonl";
/// 輪替後的舊檔（M1 尚未實作輪替，只會讀它）。
pub const EVENTS_ROTATED_FILE: &str = "events.1.jsonl";
pub const TASKS_FILE: &str = "tasks.jsonl";
pub const TASKS_LOCK_FILE: &str = "tasks.lock";
/// M0 shell shim 的原始輸出。
pub const RAW_EVENTS_FILE: &str = "raw-events.jsonl";

/// 依環境變數決定資料目錄（不建立）。
pub fn data_dir() -> PathBuf {
    data_dir_from(
        std::env::var_os(HOME_ENV).map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
    )
}

/// 純函式版本，方便測試。
pub fn data_dir_from(
    agentboard_home: Option<PathBuf>,
    home: Option<PathBuf>,
    xdg_data_home: Option<PathBuf>,
) -> PathBuf {
    if let Some(p) = agentboard_home.filter(|p| !p.as_os_str().is_empty()) {
        return p;
    }
    let home = home.unwrap_or_else(|| PathBuf::from("."));
    default_dir(home, xdg_data_home)
}

#[cfg(target_os = "macos")]
fn default_dir(home: PathBuf, _xdg: Option<PathBuf>) -> PathBuf {
    home.join("Library/Application Support/AgentBoard")
}

#[cfg(not(target_os = "macos"))]
fn default_dir(home: PathBuf, xdg: Option<PathBuf>) -> PathBuf {
    match xdg.filter(|p| p.is_absolute()) {
        Some(x) => x.join("agentboard"),
        None => home.join(".local/share/agentboard"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_override_wins() {
        let p = data_dir_from(Some("/tmp/ab".into()), Some("/home/u".into()), None);
        assert_eq!(p, PathBuf::from("/tmp/ab"));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn linux_xdg_default() {
        assert_eq!(
            data_dir_from(None, Some("/home/u".into()), None),
            PathBuf::from("/home/u/.local/share/agentboard")
        );
        assert_eq!(
            data_dir_from(None, Some("/home/u".into()), Some("/xdg".into())),
            PathBuf::from("/xdg/agentboard")
        );
        // 相對路徑的 XDG_DATA_HOME 依規範要忽略
        assert_eq!(
            data_dir_from(None, Some("/home/u".into()), Some("rel".into())),
            PathBuf::from("/home/u/.local/share/agentboard")
        );
    }
}
