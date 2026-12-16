use std::{fs, path::PathBuf};

use kanban_core::instructions::TEMPLATE;
use kanban_ffi::{
    install_instructions, instructions_status, uninstall_instructions, AgentInstructions,
    BoardError, HookAgent, InstructionsChange, InstructionsChangeKind, InstructionsResult,
    InstructionsState,
};
use tempfile::TempDir;

const AGENTS: [HookAgent; 2] = [HookAgent::Claude, HookAgent::Codex];

/// A home with both agents' config directories and no instructions.
struct Home(TempDir);

impl Home {
    fn new() -> Self {
        let home = Self(tempfile::tempdir().unwrap());
        fs::create_dir(home.path(".claude")).unwrap();
        fs::create_dir(home.path(".codex")).unwrap();
        home
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.path().join(relative)
    }

    fn file(&self, agent: HookAgent) -> PathBuf {
        self.path(match agent {
            HookAgent::Claude => ".claude/rules/kanban.md",
            HookAgent::Codex => ".codex/AGENTS.md",
        })
    }

    fn write(&self, agent: HookAgent, text: &str) {
        let file = self.file(agent);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn read(&self, agent: HookAgent) -> String {
        fs::read_to_string(self.file(agent)).unwrap()
    }

    fn arg(&self) -> String {
        self.0.path().to_str().unwrap().to_owned()
    }

    fn status(&self, agent: HookAgent) -> AgentInstructions {
        instructions_status(self.arg(), None, None)
            .unwrap()
            .into_iter()
            .find(|status| status.agent == agent)
            .unwrap()
    }

    fn change(&self, agent: HookAgent) -> InstructionsChange {
        self.status(agent).change.unwrap()
    }

    fn install(&self, agent: HookAgent, change: &InstructionsChange) -> InstructionsResult {
        let (token, timestamp_ms) = (change.token.clone(), change.timestamp_ms);
        install_instructions(self.arg(), None, None, agent, token, timestamp_ms).unwrap()
    }

    fn uninstall(&self, agent: HookAgent) -> InstructionsResult {
        let token = self.status(agent).installed.unwrap().token;
        uninstall_instructions(self.arg(), None, None, agent, token).unwrap()
    }
}

const DONE: InstructionsResult = InstructionsResult {
    backup_path: None,
    error: None,
};

#[test]
fn a_preview_writes_nothing_and_its_install_writes_what_it_showed() {
    let home = Home::new();
    home.write(HookAgent::Codex, "# Mine\n");
    for agent in AGENTS {
        let status = home.status(agent);
        assert_eq!(status.state, InstructionsState::NotAdded);
        assert_eq!(status.file_path, home.file(agent).to_str().unwrap());
        assert_eq!((status.message, status.installed), (None, None));
        assert_eq!(status.change.unwrap().kind, InstructionsChangeKind::Add);
    }
    assert!(!home.file(HookAgent::Claude).exists());
    assert_eq!(home.read(HookAgent::Codex), "# Mine\n");
    assert!(!home.path(".kanban").exists());

    let rule = home.change(HookAgent::Claude);
    assert_eq!(rule.text, TEMPLATE);
    assert_eq!(rule.backup_path, None);
    assert_eq!(home.install(HookAgent::Claude, &rule), DONE);
    assert_eq!(home.read(HookAgent::Claude), rule.text);

    let block = home.change(HookAgent::Codex);
    assert!(block
        .diff
        .contains("\n # Mine\n+\n+<!-- kanban:begin -->\n"));
    let installed = home.install(HookAgent::Codex, &block);
    assert_eq!(installed.error, None);
    assert_eq!(installed.backup_path, block.backup_path);
    assert_eq!(
        fs::read_to_string(block.backup_path.as_ref().unwrap()).unwrap(),
        "# Mine\n"
    );
    assert_eq!(
        home.read(HookAgent::Codex),
        format!("# Mine\n\n{}\n", block.text)
    );

    for agent in AGENTS {
        let status = home.status(agent);
        assert_eq!(status.state, InstructionsState::Added);
        assert_eq!(status.change, None);
        let added = if agent == HookAgent::Claude {
            &rule
        } else {
            &block
        };
        assert_eq!(status.installed.unwrap().text, added.text);
    }
}

#[test]
fn a_stale_token_writes_nothing_and_a_fresh_preview_installs() {
    let home = Home::new();
    home.write(HookAgent::Codex, "# Mine\n");
    let stale = home.change(HookAgent::Codex);
    home.write(HookAgent::Codex, "# Mine, edited\n");

    let refused = home.install(HookAgent::Codex, &stale);
    assert!(refused.error.unwrap().contains("changed since the preview"));
    assert_eq!(refused.backup_path, None);
    assert_eq!(home.read(HookAgent::Codex), "# Mine, edited\n");
    assert!(!home.path(".kanban").exists());

    let fresh = home.change(HookAgent::Codex);
    assert_eq!(home.install(HookAgent::Codex, &fresh).error, None);
    assert!(home
        .read(HookAgent::Codex)
        .starts_with("# Mine, edited\n\n<!-- kanban:begin -->"));
}

#[test]
fn uninstall_removes_one_agents_text_and_keeps_the_rest() {
    let home = Home::new();
    home.write(HookAgent::Codex, "# Mine\n");
    for agent in AGENTS {
        let change = home.change(agent);
        assert_eq!(home.install(agent, &change).error, None);
    }

    assert_eq!(home.uninstall(HookAgent::Claude), DONE);
    assert!(!home.file(HookAgent::Claude).exists());
    assert_eq!(
        home.status(HookAgent::Claude).state,
        InstructionsState::NotAdded
    );
    assert_eq!(
        home.status(HookAgent::Codex).state,
        InstructionsState::Added
    );

    let removed = home.uninstall(HookAgent::Codex);
    assert_eq!(removed.error, None);
    assert!(PathBuf::from(removed.backup_path.unwrap()).is_file());
    assert_eq!(home.read(HookAgent::Codex), "# Mine\n");
}

#[test]
fn uninstall_refuses_text_the_user_changed_since() {
    let home = Home::new();
    let change = home.change(HookAgent::Claude);
    home.install(HookAgent::Claude, &change);
    let shown = home.status(HookAgent::Claude).installed.unwrap();
    home.write(HookAgent::Claude, "Mine now\n");

    let refused =
        uninstall_instructions(home.arg(), None, None, HookAgent::Claude, shown.token).unwrap();
    assert!(refused.error.unwrap().contains("changed since the preview"));
    assert_eq!(home.read(HookAgent::Claude), "Mine now\n");

    let status = home.status(HookAgent::Claude);
    assert_eq!(status.state, InstructionsState::Edited);
    assert_eq!((status.change, status.installed), (None, None));
    assert!(status.message.unwrap().contains("keeps your version"));
}

#[test]
fn uninstall_refuses_another_profile_than_the_one_shown() {
    let home = Home::new();
    let directories = ["shown", "other"].map(|directory| {
        fs::create_dir(home.path(directory)).unwrap();
        Some(home.path(directory).to_str().unwrap().to_owned())
    });
    let status = |codex_home: &Option<String>| {
        let mut statuses = instructions_status(home.arg(), None, codex_home.clone()).unwrap();
        statuses.remove(1)
    };
    for directory in &directories {
        let change = status(directory).change.unwrap();
        let (token, time) = (change.token, change.timestamp_ms);
        let codex_home = directory.clone();
        let installed =
            install_instructions(home.arg(), None, codex_home, HookAgent::Codex, token, time);
        assert_eq!(installed.unwrap(), DONE);
    }
    let [shown, other] = directories;
    let token = status(&shown).installed.unwrap().token;
    let uninstall = |codex_home: &Option<String>| {
        let (codex_home, token) = (codex_home.clone(), token.clone());
        uninstall_instructions(home.arg(), None, codex_home, HookAgent::Codex, token).unwrap()
    };

    assert!(uninstall(&other).error.is_some());
    assert_eq!(status(&other).state, InstructionsState::Added);
    assert_eq!(uninstall(&shown), DONE);
    assert_eq!(status(&shown).state, InstructionsState::NotAdded);
    assert_eq!(status(&other).state, InstructionsState::Added);
}

#[test]
fn a_conflict_has_a_reason_and_nothing_to_install() {
    let home = Home::new();
    home.write(HookAgent::Claude, "Not Kanban's\n");
    home.write(HookAgent::Codex, "<!-- kanban:begin -->\n");
    for agent in AGENTS {
        let status = home.status(agent);
        assert_eq!(status.state, InstructionsState::Conflict);
        assert_eq!(status.change, None);
        assert!(status.message.is_some());
    }
}

#[test]
fn adoption_is_previewed_and_leaves_the_file_as_it_is() {
    let home = Home::new();
    home.write(HookAgent::Claude, TEMPLATE);
    let status = home.status(HookAgent::Claude);
    assert_eq!(status.state, InstructionsState::Conflict);
    let change = status.change.unwrap();
    assert_eq!(change.kind, InstructionsChangeKind::Adopt);
    assert_eq!((change.diff.as_str(), &change.backup_path), ("", &None));

    assert_eq!(home.install(HookAgent::Claude, &change), DONE);
    assert_eq!(home.read(HookAgent::Claude), TEMPLATE);
    assert_eq!(
        home.status(HookAgent::Claude).state,
        InstructionsState::Added
    );
}

#[test]
fn a_preview_to_add_cannot_adopt_text_that_appeared_since() {
    let home = Home::new();
    let add = home.change(HookAgent::Claude);
    home.write(HookAgent::Claude, TEMPLATE);

    assert!(home.install(HookAgent::Claude, &add).error.is_some());
    assert!(!home.path(".kanban").exists());
}

#[test]
fn warnings_say_whether_the_agent_loads_the_text() {
    let home = Home::new();
    fs::write(home.path(".codex/AGENTS.override.md"), "Only this\n").unwrap();
    fs::write(home.path(".claude/CLAUDE.md"), "Run `kan claim`\n").unwrap();

    let not_loaded = |agent| -> Vec<bool> {
        let warnings = home.status(agent).warnings;
        warnings.iter().map(|warning| warning.not_loaded).collect()
    };
    assert_eq!(not_loaded(HookAgent::Codex), [true]);
    assert_eq!(not_loaded(HookAgent::Claude), [false]);
}

#[test]
fn missing_agents_and_unreadable_records_have_no_change() {
    let home = Home(tempfile::tempdir().unwrap());
    let missing = home.status(HookAgent::Codex);
    assert_eq!(missing.state, InstructionsState::NotFound);
    assert_eq!((missing.change, missing.message), (None, None));

    fs::create_dir_all(home.path(".kanban")).unwrap();
    fs::write(home.path(".kanban/instructions.json"), "{").unwrap();
    for agent in AGENTS {
        let status = home.status(agent);
        assert_eq!(status.state, InstructionsState::Invalid);
        assert_eq!(status.change, None);
        assert!(status.message.unwrap().contains("instructions.json"));
    }
}

#[test]
fn overrides_name_the_files_and_a_relative_path_throws() {
    let home = Home::new();
    let claude = home.path(".claude").to_str().unwrap().to_owned();
    let codex = home.path(".codex").to_str().unwrap().to_owned();
    let elsewhere = tempfile::tempdir().unwrap();
    let elsewhere = elsewhere.path().to_str().unwrap().to_owned();

    let statuses = instructions_status(elsewhere, Some(claude), Some(codex)).unwrap();
    for (status, agent) in statuses.iter().zip(AGENTS) {
        assert_eq!(status.file_path, home.file(agent).to_str().unwrap());
        assert_eq!(status.state, InstructionsState::NotAdded);
    }
    assert!(matches!(
        instructions_status("relative".into(), None, None),
        Err(BoardError::Invalid { .. })
    ));
}
