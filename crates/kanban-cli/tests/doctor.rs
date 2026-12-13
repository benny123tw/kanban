use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

struct Env {
    _root: tempfile::TempDir,
    home: PathBuf,
    data: PathBuf,
    app: PathBuf,
}

impl Env {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let app = root.path().join("Kanban.app");
        let helpers = app.join("Contents/Helpers");
        let bin = home.join(".kanban/bin");
        fs::create_dir_all(&helpers).unwrap();
        fs::write(app.join("Contents/Info.plist"), "<plist/>").unwrap();
        fs::create_dir_all(&bin).unwrap();
        for (name, bytes) in [("kan", "kan v2"), ("kanban-hook", "hook v2")] {
            fs::write(helpers.join(name), bytes).unwrap();
            fs::write(bin.join(name), bytes).unwrap();
            #[cfg(unix)]
            fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        }
        Env {
            data: root.path().join("data"),
            home,
            app,
            _root: root,
        }
    }

    fn doctor(&self, args: &[&str]) -> Output {
        self.kan(&[&["doctor"], args].concat())
    }

    fn kan(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kan"))
            .args(args)
            .current_dir(self.data.parent().unwrap())
            .env("HOME", &self.home)
            .env("KANBAN_HOME", &self.data)
            .env("KANBAN_NO_TEXT", "1")
            .env("PATH", self.home.join(".kanban/bin"))
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME")
            .output()
            .unwrap()
    }
}

#[test]
fn archives_preserve_list_show_and_agent_health_and_report_disk_usage() {
    use kanban_core::paths::{EVENTS_ARCHIVE_PREFIX, EVENTS_ROTATED_FILE, TASKS_FILE};
    use serde_json::json;

    let env = Env::new();
    fs::create_dir(&env.data).unwrap();
    let raw = env.data.join(EVENTS_ROTATED_FILE);
    let prompt = json!({"ts_ms":1,"session_id":"s","agent":"claude","event":"UserPromptSubmit"});
    let stop = json!({"ts_ms":4,"session_id":"s","agent":"claude","event":"Stop"});
    fs::write(&raw, format!("{prompt}\n{{\"ts_ms\":2,\"session_id\":\"s\",\"agent\":\"claude\",\"event\":\"PreToolUse\"}}\n\
        {{\"ts_ms\":3,\"session_id\":\"s\",\"agent\":\"claude\",\"event\":\"PostToolUse\"}}\n{stop}\n")).unwrap();
    fs::write(
        env.data.join(TASKS_FILE),
        concat!(
            "{\"op\":\"create\",\"task\":\"KAN-1\",\"text\":\"Archive\",\"ts_ms\":1}\n",
            "{\"op\":\"claim\",\"task\":\"KAN-1\",\"session\":\"claude:s\",\"ts_ms\":1}\n",
        ),
    )
    .unwrap();

    let project = || {
        let list = env.kan(&["--json", "list"]);
        let show = env.kan(&["--json", "show", "KAN-1"]);
        assert!(list.status.success() && show.status.success());
        let mut list = self::json(&list);
        list.as_object_mut().unwrap().remove("now_ms");
        (list, self::json(&show))
    };
    let doctor = || self::json(&env.doctor(&["--app", path_str(&env.app), "--json"]));
    let before = project();
    let agents = doctor()["agents"].clone();
    let archive = format!("4\n[0,0,{prompt}]\n[3,2,{stop}]\n");
    let filename = format!(
        "{EVENTS_ARCHIVE_PREFIX}00000000000000000001-00000000000000000004-1-2-ff-00000000000000000000000000000004.jsonl"
    );
    fs::write(env.data.join(&filename), &archive).unwrap();
    fs::remove_file(raw).unwrap();
    assert_eq!(project(), before);
    let report = doctor();
    assert_eq!(report["agents"], agents);
    assert_eq!(report["agents"][0]["last_event_ms"], 4);
    assert_eq!(report["archive_count"], 1);
    assert_eq!(report["archive_bytes"], archive.len());
    let text = String::from_utf8(env.doctor(&["--app", path_str(&env.app)]).stdout).unwrap();
    assert!(text.contains("Archives     1 · "));

    fs::write(env.data.join(&filename), "corrupt archive\n").unwrap();
    assert!(env.kan(&["--json", "list"]).status.success());
    let report = env.doctor(&["--app", path_str(&env.app), "--json"]);
    assert_eq!(report.status.code(), Some(1));
    assert!(self::json(&report)["findings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|finding| {
            finding["level"] == "warning"
                && finding["code"] == "event_archive_unreadable"
                && finding["message"].as_str().unwrap().contains(&filename)
        }));
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

fn path_str(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn a_matching_setup_has_no_problems_and_exits_zero() {
    let env = Env::new();
    let output = env.doctor(&["--app", path_str(&env.app)]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{text}");
    assert!(text.contains("kan          matches the app"), "{text}");
    assert!(
        text.contains("includes ~/.kanban/bin (this shell)"),
        "{text}"
    );
    assert!(text.ends_with("No problems found.\n"), "{text}");

    let report = json(&env.doctor(&["--app", path_str(&env.app), "--json"]));
    assert_eq!(report["ok"], true);
    assert_eq!(report["data_dir"], path_str(&env.data));
    assert_eq!(report["data_dir_exists"], false);
    assert_eq!(report["agents"][0]["hook_state"], "not_found");
    assert_eq!(report["tools"][1]["matches_app"], true);
    assert_eq!(report["path"]["bin_on_path"], true);
}

#[test]
fn a_tool_that_differs_from_the_app_warns_and_exits_one() {
    let env = Env::new();
    fs::write(env.home.join(".kanban/bin/kan"), "kan v1").unwrap();

    let output = env.doctor(&["--app", path_str(&env.app), "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let report = json(&output);
    assert_eq!(report["ok"], false);
    assert_eq!(report["tools"][0]["matches_app"], false);
    assert_eq!(report["findings"][0]["level"], "warning");
    assert_eq!(report["findings"][0]["code"], "tool_differs_from_app");

    let text = String::from_utf8(env.doctor(&["--app", path_str(&env.app)]).stdout).unwrap();
    assert!(text.contains("! "), "{text}");
    assert!(text.ends_with("1 problem found.\n"), "{text}");
}

#[test]
fn an_app_without_bundled_tools_is_an_error() {
    let env = Env::new();
    let empty = env.home.join("Empty.app");
    fs::create_dir_all(&empty).unwrap();
    let output = env.doctor(&["--app", path_str(&empty), "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let result = json(&output);
    assert_eq!(result["ok"], false);
    assert!(result["error"]
        .as_str()
        .unwrap()
        .contains("is not an app bundle"));
}

#[cfg(unix)]
#[test]
fn a_report_that_cannot_be_json_is_a_command_error() {
    use std::os::unix::ffi::OsStrExt;
    let env = Env::new();
    let data = env.home.join(std::ffi::OsStr::from_bytes(b"data-\xff"));
    let output = Command::new(env!("CARGO_BIN_EXE_kan"))
        .args(["doctor", "--json", "--app", path_str(&env.app)])
        .env("HOME", &env.home)
        .env("KANBAN_HOME", &data)
        .env("PATH", env.home.join(".kanban/bin"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let result = json(&output);
    assert_eq!(result["ok"], false);
    assert!(result["error"].as_str().unwrap().contains("JSON"));
}
