#![cfg(unix)]

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::time::{Duration, Instant};

use kanban_core::hooks::{self, Agent, HookHome};
use kanban_core::login_shell::LoginShell;

const FAKE_SHELL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/login_shell.sh");
const TIME: u64 = 1_709_210_096_000;

fn login_shell(dir: &Path, name: &str, startup: &str) -> LoginShell {
    fs::write(dir.join("startup"), startup).unwrap();
    symlink(FAKE_SHELL, dir.join(name)).unwrap();
    LoginShell {
        override_path: Some(dir.join(name)),
        timeout: Duration::from_secs(10),
    }
}

fn ask(startup: &str) -> io::Result<[String; 2]> {
    ask_as("sh", startup)
}

fn ask_as(name: &str, startup: &str) -> io::Result<[String; 2]> {
    let dir = tempfile::tempdir().unwrap();
    login_shell(dir.path(), name, startup)
        .variables(["KANBAN_TEST_ONE", "KANBAN_TEST_TWO"])
        .map(|values| values.map(|value| value.into_string().unwrap()))
}

#[test]
fn values_are_found_between_startup_and_logout_output() {
    assert_eq!(ask("").unwrap(), ["", ""]);
    assert_eq!(
        ask("KANBAN_TEST_ONE='/a b/%s\\0\"$x' KANBAN_TEST_TWO='/é\n/c'").unwrap(),
        ["/a b/%s\\0\"$x", "/é\n/c"]
    );
    assert_eq!(
        ask("KANBAN_TEST_TWO=/two
            head -c 200000 /dev/zero
            printf 'hello\\0KANBAN-SETUP\\0/old\\0/old\\0'
            trap 'echo goodbye' EXIT")
        .unwrap(),
        ["", "/two"]
    );
}

#[test]
fn only_a_complete_answer_counts() {
    for startup in [
        "exit 0",
        "printf '/one\\0/two\\0'; exit 0",
        "printf '\\0KANBAN-SETUP\\0/one\\0'; exit 0",
        "printf '\\0KANBAN-SETUP\\0/one\\0/two'; exit 0",
    ] {
        let error = ask(startup).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{startup}");
    }
    assert!(ask("printf '\\0KANBAN-SETUP\\0/one\\0/two\\0'; exit 1").is_err());
    assert!(ask("kill -9 $$").is_err());
}

#[test]
fn only_zsh_is_interactive() {
    for (name, flags) in [("zsh", "-lic"), ("bash", "-lc"), ("fish", "-lc")] {
        let dir = tempfile::tempdir().unwrap();
        let [value] = login_shell(dir.path(), name, "KANBAN_TEST_ONE=$1")
            .variables(["KANBAN_TEST_ONE"])
            .unwrap();
        assert_eq!(value, flags, "{name}");
    }
}

#[test]
fn unset_variables_are_empty_even_when_the_shell_rejects_them() {
    for name in ["sh", "bash", "zsh"] {
        let values = ask_as(name, "set -u; KANBAN_TEST_ONE=/one").unwrap();
        assert_eq!(values, ["/one", ""], "{name}");
    }
    let rejects_braces_like_fish = "case $2 in *'${'*) exit 127 ;; esac; KANBAN_TEST_ONE=/one";
    assert!(ask_as("bash", rejects_braces_like_fish).is_err());
    assert_eq!(
        ask_as("fish", rejects_braces_like_fish).unwrap(),
        ["/one", ""]
    );
}

#[test]
fn a_background_child_does_not_hold_up_the_answer() {
    let started = Instant::now();
    assert_eq!(ask("sleep 8 & KANBAN_TEST_ONE=/one").unwrap(), ["/one", ""]);
    assert!(started.elapsed() < Duration::from_secs(8));
}

#[test]
fn a_shell_that_hangs_is_given_up_on_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let home = HookHome {
        home: dir.path().to_owned(),
        claude_config_dir: None,
        codex_home: None,
    };
    let config = Agent::Claude.config_path(&home);
    fs::create_dir(config.parent().unwrap()).unwrap();
    assert!(hooks::install(&home, Agent::Claude, TIME).changed);
    let installed = fs::read(&config).unwrap();
    let mut shell = login_shell(dir.path(), "sh", "sleep 30");
    shell.timeout = Duration::from_millis(200);

    let started = Instant::now();
    let error = hooks::uninstall_all(&home, &shell, TIME).unwrap_err();

    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(error.to_string().contains("did not finish within 200ms"));
    assert_eq!(fs::read(&config).unwrap(), installed);
    assert_eq!(fs::read_dir(config.parent().unwrap()).unwrap().count(), 1);
}
