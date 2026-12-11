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
        crate::tools::install_tools(
            &self.app_tools,
            &self.home.home,
            None,
            crate::tools::InstallMode::Replace,
        );
        fs::write(self.app_tools.join("kanban-hook"), kanban_hook_in_app).unwrap();
    }

    fn report(&self, reference: bool, path: Option<&OsString>) -> HealthReport {
        report(&HealthOptions {
            hook_home: &self.home,
            data_dir: &self.data,
            reference_tools: reference.then_some(self.app_tools.as_path()),
            path: path.map(|value| (value.as_os_str(), "this shell")),
            reader: "Kanban",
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
    assert!(differs.message.contains("Replace Tools"));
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
    assert!(finding
        .message
        .contains(&other.join("kan").display().to_string()));
}

#[test]
fn a_data_path_that_is_a_file_is_a_problem_not_a_new_mac() {
    let fixture = Fixture::new();
    fixture.connect(Agent::Claude);
    fs::write(&fixture.data, "not a directory").unwrap();
    fixture.install_tools(b"hook");

    let report = fixture.report(true, None);

    assert!(!report.data_dir_exists);
    assert_eq!(
        codes(&report),
        [
            (Level::Warning, "data_dir_not_directory"),
            (Level::Info, "agent_not_set_up"),
        ]
    );
}

#[test]
fn an_unreadable_event_file_keeps_what_the_other_file_shows() {
    let fixture = Fixture::new();
    fixture.connect(Agent::Claude);
    fixture.connect(Agent::Codex);
    fixture.logs(
        "{\"ts_ms\":5,\"agent\":\"claude-code\",\"session_id\":\"a\",\"event\":\"Stop\"}\n",
        "",
    );
    fs::create_dir(fixture.data.join(paths::EVENTS_ROTATED_FILE)).unwrap();
    fixture.install_tools(b"hook");

    let report = fixture.report(true, None);

    assert_eq!(report.agents[0].last_event_ms, Some(5));
    assert_eq!(report.log_files[1].bytes, None);
    assert_eq!(
        codes(&report),
        [
            (Level::Warning, "event_log_unreadable"),
            (Level::Info, "codex_trust_unknown"),
        ]
    );
}

#[cfg(unix)]
#[test]
fn a_fifo_in_place_of_a_log_or_tool_does_not_block_the_report() {
    let fixture = Fixture::new();
    fixture.logs("", "");
    fixture.install_tools(b"hook");
    for path in [
        fixture.data.join(paths::EVENTS_FILE),
        fixture.bin().join("kan"),
    ] {
        fs::remove_file(&path).unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success());
    }

    let report = fixture.report(true, None);

    let found = codes(&report);
    assert!(found.contains(&(Level::Warning, "event_log_unreadable")));
    assert!(found.contains(&(Level::Warning, "tool_not_a_file")));
}

#[test]
fn a_missing_app_copy_is_not_reported_as_a_difference() {
    let fixture = Fixture::new();
    fixture.install_tools(b"hook");
    fs::remove_file(fixture.app_tools.join("kanban-hook")).unwrap();

    let report = fixture.report(true, None);

    assert_eq!(report.tools[0].matches_app, Some(true));
    assert_eq!(report.tools[1].matches_app, None);
    assert!(codes(&report).contains(&(Level::Info, "app_copy_missing")));
    assert_eq!(report.warnings(), 0);
}

#[cfg(unix)]
#[test]
fn a_symlink_to_the_tools_directory_counts_as_the_installed_kan() {
    let fixture = Fixture::new();
    fixture.install_tools(b"hook");
    let link = fixture.home.home.join("linked-bin");
    std::os::unix::fs::symlink(fixture.bin(), &link).unwrap();

    let value = path_of(&[&link]);
    let report = fixture.report(true, Some(&value));

    assert!(report.path.as_ref().unwrap().bin_on_path);
    assert_eq!(report.warnings(), 0);
    assert!(!codes(&report).contains(&(Level::Info, "other_kan_first")));
}

#[test]
fn no_kan_on_path_says_agents_cannot_run_it() {
    let fixture = Fixture::new();
    fixture.install_tools(b"hook");
    let empty = fixture.home.home.join("empty");
    fs::create_dir_all(&empty).unwrap();

    let value = path_of(&[&empty]);
    let report = fixture.report(true, Some(&value));

    assert_eq!(report.path.as_ref().unwrap().kan, None);
    assert_eq!(report.warnings(), 1);
    assert_eq!(codes(&report)[0], (Level::Warning, "kan_not_on_path"));
}

#[test]
fn an_event_log_twice_the_rotation_size_is_a_problem() {
    let fixture = Fixture::new();
    fixture.logs("", "");
    let events = fixture.data.join(paths::EVENTS_FILE);
    let file = fs::File::options().write(true).open(&events).unwrap();
    file.set_len(2 * crate::rotate::ROTATE_BYTES - 1).unwrap();
    assert!(
        !codes(&fixture.report(true, None)).contains(&(Level::Warning, "event_log_not_rotated"))
    );

    file.set_len(2 * crate::rotate::ROTATE_BYTES).unwrap();
    let report = fixture.report(true, None);
    assert!(codes(&report).contains(&(Level::Warning, "event_log_not_rotated")));
    let finding = report
        .findings
        .iter()
        .find(|finding| finding.code == "event_log_not_rotated")
        .unwrap();
    assert!(
        finding.message.contains("holds 20 MB"),
        "{}",
        finding.message
    );
}

fn event_in(folder: &Path, ts_ms: u64) -> String {
    serde_json::json!({
        "ts_ms": ts_ms, "agent": "codex", "session_id": format!("s{ts_ms}"),
        "event": "SessionStart", "cwd": folder,
    })
    .to_string()
}

#[cfg(unix)]
#[test]
fn a_session_folder_that_cannot_be_opened_is_a_warning() {
    let fixture = Fixture::new();
    let open = fixture.home.home.join("open");
    let closed = fixture.home.home.join("closed");
    fs::create_dir_all(&open).unwrap();
    fs::create_dir_all(&closed).unwrap();
    let gone = fixture.home.home.join("gone");
    let events = [event_in(&open, 1), event_in(&closed, 2), event_in(&gone, 3)].join("\n");
    fixture.logs(&events, "");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();

    let report = fixture.report(false, None);
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();

    let denied: Vec<_> = report
        .findings
        .iter()
        .filter(|finding| finding.code == "folder_access_denied")
        .collect();
    assert_eq!(denied.len(), 1, "{:?}", report.findings);
    assert_eq!(denied[0].level, Level::Warning);
    assert!(
        denied[0].message.starts_with(&format!(
            "Kanban does not have permission to open {},",
            closed.display()
        )),
        "{}",
        denied[0].message
    );
    assert!(denied[0].message.contains("Check the permissions"));
}

#[test]
fn a_denied_folder_is_named_by_the_folder_macos_protects() {
    let root = tempfile::tempdir().unwrap();
    let home = resolve_reachable(root.path());
    assert_eq!(
        protected_root(&home.join("Documents/Projects/app"), Some(&home)),
        Some(home.join("Documents"))
    );
    assert_eq!(
        protected_root(
            &home.join("Library/Mobile Documents/com~apple~CloudDocs/x"),
            Some(&home)
        ),
        Some(home.join("Library/Mobile Documents"))
    );
    assert_eq!(protected_root(&home.join("code/app"), Some(&home)), None);
    assert!(on_volume(Path::new("/Volumes/Work/repo")));
    assert!(!on_volume(&home.join("code")));
}

#[cfg(unix)]
#[test]
fn a_link_into_a_protected_folder_is_named_by_that_folder() {
    let root = tempfile::tempdir().unwrap();
    let home = resolve_reachable(root.path());
    fs::create_dir_all(home.join("Documents/project")).unwrap();
    std::os::unix::fs::symlink(home.join("Documents"), home.join("src")).unwrap();
    assert_eq!(
        protected_root(
            &resolve_reachable(&home.join("src/project/missing")),
            Some(&home)
        ),
        Some(home.join("Documents"))
    );
}

#[cfg(unix)]
#[test]
fn a_worktree_whose_git_metadata_cannot_be_opened_is_reported() {
    let root = tempfile::tempdir().unwrap();
    let metadata = root.path().join("repo/.git/worktrees/wt");
    let worktree = root.path().join("wt");
    fs::create_dir_all(&metadata).unwrap();
    fs::create_dir_all(worktree.join("sub")).unwrap();
    fs::write(
        worktree.join(".git"),
        format!("gitdir: {}\n", metadata.display()),
    )
    .unwrap();
    fs::set_permissions(&metadata, fs::Permissions::from_mode(0o000)).unwrap();
    let found = denied(&worktree.join("sub"));
    fs::set_permissions(&metadata, fs::Permissions::from_mode(0o755)).unwrap();

    let (failed, error) = found.expect("the metadata folder is denied");
    assert_eq!(failed, metadata);
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
}

#[cfg(unix)]
#[test]
fn missing_unix_permissions_point_at_the_folder_not_privacy_settings() {
    let root = tempfile::tempdir().unwrap();
    let home = resolve_reachable(root.path());
    let closed = home.join("Documents/closed");
    fs::create_dir_all(&closed).unwrap();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    let mut findings = Vec::new();
    check_folder_access(
        BTreeMap::from([(closed.display().to_string(), 1)]),
        "Kanban Dev",
        Some(&home),
        &mut findings,
    );
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(findings.len(), 1, "{findings:?}");
    let message = &findings[0].message;
    assert!(
        message.starts_with(&format!(
            "Kanban Dev does not have permission to open {},",
            closed.display()
        )),
        "{message}"
    );
    assert!(message.contains("Check the permissions"), "{message}");
    assert!(!message.contains("Files & Folders"), "{message}");
}
