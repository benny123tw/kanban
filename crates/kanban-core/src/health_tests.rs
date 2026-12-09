use std::ffi::OsString;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::*;

struct Fixture {
    _root: tempfile::TempDir,
    home: HookHome,
    data: PathBuf,
    app_tools: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let home = HookHome {
            home: root.path().join("home"),
            claude_config_dir: None,
            codex_home: None,
        };
        fs::create_dir_all(&home.home).unwrap();
        Fixture {
            data: root.path().join("data"),
            app_tools: root.path().join("Kanban.app/Contents/Helpers"),
            home,
            _root: root,
        }
    }

    fn bin(&self) -> PathBuf {
        self.home.home.join(".kanban/bin")
    }

    fn connect(&self, agent: Agent) {
        let dir = agent.config_path(&self.home);
        fs::create_dir_all(dir.parent().unwrap()).unwrap();
        let report = hooks::install(&self.home, agent, 1);
        assert_eq!(report.state, HookState::Connected, "{:?}", report.error);
    }

    fn logs(&self, events: &str, ops: &str) {
        fs::create_dir_all(&self.data).unwrap();
        fs::write(self.data.join(paths::EVENTS_FILE), events).unwrap();
        fs::write(self.data.join(paths::TASKS_FILE), ops).unwrap();
    }

    fn install_tools(&self, kanban_hook_in_app: &[u8]) {
        fs::create_dir_all(&self.app_tools).unwrap();
        fs::write(self.app_tools.join("kan"), b"kan").unwrap();
        fs::write(self.app_tools.join("kanban-hook"), b"hook").unwrap();
        hooks::install_tools(&self.app_tools, &self.home.home);
        fs::write(self.app_tools.join("kanban-hook"), kanban_hook_in_app).unwrap();
    }

    fn report(&self, reference: bool, path: Option<&OsString>) -> HealthReport {
        report(&HealthOptions {
            hook_home: &self.home,
            data_dir: &self.data,
            reference_tools: reference.then_some(self.app_tools.as_path()),
            path: path.map(|value| (value.as_os_str(), "this shell")),
        })
    }
}

fn codes(report: &HealthReport) -> Vec<(Level, &'static str)> {
    report
        .findings
        .iter()
        .map(|finding| (finding.level, finding.code))
        .collect()
}

fn path_of(dirs: &[&Path]) -> OsString {
    std::env::join_paths(dirs).unwrap()
}

#[test]
fn a_new_mac_reports_missing_tools_and_nothing_else_as_a_problem() {
    let fixture = Fixture::new();
    let report = fixture.report(false, None);

    assert!(!report.data_dir_exists);
    assert!(report.log_files.iter().all(|file| file.bytes.is_none()));
    assert_eq!(
        report
            .agents
            .iter()
            .map(|agent| agent.hook_state)
            .collect::<Vec<_>>(),
        [HookState::NotFound, HookState::NotFound]
    );
    assert!(report
        .tools
        .iter()
        .all(|tool| !tool.present && tool.matches_app.is_none()));
    assert_eq!(
        codes(&report),
        [
            (Level::Warning, "tool_missing"),
            (Level::Warning, "tool_missing"),
            (Level::Info, "no_data_yet"),
            (Level::Info, "agent_not_set_up"),
            (Level::Info, "agent_not_set_up"),
            (Level::Info, "no_app_copy"),
        ]
    );
    assert_eq!(report.warnings(), 2);
}

#[test]
fn reports_last_event_per_agent_bad_lines_and_log_sizes() {
    let fixture = Fixture::new();
    fixture.connect(Agent::Claude);
    let events = r#"{"ts_ms":10,"agent":"claude","session_id":"a","event":"SessionStart"}
{"ts_ms":30,"agent":"claude","session_id":"a","event":"Stop"}
{"ts_ms":20,"agent":"claude","session_id":"b","event":"SessionStart"}
not json
"#;
    fixture.logs(
        events,
        "{\"ts_ms\":1,\"op\":\"create\",\"task\":\"KAN-1\"}\n{\"op\":\"future\"}\n",
    );
    fixture.install_tools(b"hook");

    let report = fixture.report(true, None);

    let claude = &report.agents[0];
    assert_eq!(claude.hook_state, HookState::Connected);
    assert_eq!(claude.last_event_ms, Some(30));
    assert_eq!(report.agents[1].last_event_ms, None);
    assert_eq!(report.bad_event_lines, 1);
    assert_eq!(report.bad_task_lines, 1);
    assert_eq!(report.log_files[0].bytes, Some(events.len() as u64));
    assert_eq!(report.log_files[1].bytes, None);
    assert!(report
        .tools
        .iter()
        .all(|tool| tool.present && tool.executable && tool.matches_app == Some(true)));
    assert_eq!(
        codes(&report),
        [
            (Level::Warning, "bad_event_lines"),
            (Level::Warning, "bad_task_lines"),
            (Level::Info, "agent_not_set_up"),
        ]
    );
}

#[test]
fn a_quiet_log_is_not_a_problem_and_codex_trust_is_never_claimed() {
    let fixture = Fixture::new();
    fixture.connect(Agent::Claude);
    fixture.connect(Agent::Codex);
    fixture.logs(
        "{\"ts_ms\":1,\"agent\":\"claude\",\"session_id\":\"a\",\"event\":\"Stop\"}\n",
        "",
    );
    fixture.install_tools(b"hook");

    let report = fixture.report(true, None);

    assert_eq!(report.agents[0].last_event_ms, Some(1));
    assert_eq!(report.warnings(), 0);
    assert_eq!(
        codes(&report),
        [
            (Level::Info, "codex_trust_unknown"),
            (Level::Info, "no_events_yet"),
        ]
    );
}

#[test]
fn hook_problems_are_warnings_that_name_the_fix() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.home.home.join(".claude")).unwrap();
    fixture.connect(Agent::Codex);
    let codex = Agent::Codex.config_path(&fixture.home);
    fs::write(&codex, "{ not json").unwrap();
    fixture.install_tools(b"hook");

    let report = fixture.report(true, None);

    assert_eq!(report.agents[0].hook_state, HookState::NotConnected);
    assert_eq!(report.agents[1].hook_state, HookState::Invalid);
    let warnings: Vec<_> = report
        .findings
        .iter()
        .filter(|finding| finding.level == Level::Warning)
        .collect();
    assert_eq!(warnings[0].code, "hooks_not_installed");
    assert!(warnings[0]
        .message
        .contains("kan hooks install --agent claude"));
    assert_eq!(warnings[1].code, "hooks_config_invalid");
    assert!(warnings[1].message.contains(&codex.display().to_string()));
}

#[test]
fn tools_are_compared_with_the_app_copy_byte_for_byte() {
    let fixture = Fixture::new();
    fixture.install_tools(b"newer hook");
    #[cfg(unix)]
    fs::set_permissions(fixture.bin().join("kan"), fs::Permissions::from_mode(0o644)).unwrap();

    let report = fixture.report(true, None);

    assert_eq!(report.tools[1].matches_app, Some(false));
    let tool_findings: Vec<_> = report
        .findings
        .iter()
        .filter(|finding| finding.code.starts_with("tool_"))
        .map(|finding| finding.code)
        .collect();
    #[cfg(unix)]
    assert_eq!(
        tool_findings,
        ["tool_not_executable", "tool_differs_from_app"]
    );
    let differs = report
        .findings
        .iter()
        .find(|finding| finding.code == "tool_differs_from_app")
        .unwrap();
    assert!(differs.message.contains("Set Up Agents"));
}

#[test]
fn path_reports_whether_the_tools_directory_is_reachable() {
    let fixture = Fixture::new();
    fixture.install_tools(b"hook");
    let other = fixture.home.home.join("other");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("kan"), b"old").unwrap();
    #[cfg(unix)]
    fs::set_permissions(other.join("kan"), fs::Permissions::from_mode(0o755)).unwrap();

    let first = path_of(&[&fixture.bin()]);
    let report = fixture.report(true, Some(&first));
    let path = report.path.as_ref().unwrap();
    assert!(path.bin_on_path);
    assert_eq!(
        path.kan.as_deref(),
        Some(fixture.bin().join("kan").as_path())
    );
    assert!(!codes(&report)
        .iter()
        .any(|(_, code)| code.contains("path") || *code == "other_kan_first"));

    let shadowed = path_of(&[&other, &fixture.bin()]);
    let report = fixture.report(true, Some(&shadowed));
    assert!(codes(&report).contains(&(Level::Info, "other_kan_first")));

    let missing = path_of(&[&other]);
    let report = fixture.report(true, Some(&missing));
    let finding = report
        .findings
        .iter()
        .find(|finding| finding.code == "bin_not_on_path")
        .unwrap();
    assert_eq!(finding.level, Level::Warning);
    assert!(finding.message.contains("this shell"));
}
