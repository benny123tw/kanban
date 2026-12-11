use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use kanban_core::tools::{
    self, BundleVersion, InstallMode, Recovered, ToolInstallState, ToolsState, RECORD_FILE,
    RECOVERY_FILE,
};

struct Setup {
    _dirs: [tempfile::TempDir; 2],
    home: PathBuf,
    app: PathBuf,
}

impl Setup {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let setup = Setup {
            home: home.path().to_path_buf(),
            app: app.path().to_path_buf(),
            _dirs: [home, app],
        };
        setup.ship(b"kan 1", b"hook 1");
        setup
    }

    fn ship(&self, kan: &[u8], hook: &[u8]) {
        fs::write(self.app.join("kan"), kan).unwrap();
        fs::write(self.app.join("kanban-hook"), hook).unwrap();
    }

    fn bin(&self) -> PathBuf {
        tools::bin_dir(&self.home)
    }

    fn tool(&self, name: &str) -> Vec<u8> {
        fs::read(self.bin().join(name)).unwrap()
    }

    fn install(&self, bundle: &BundleVersion) {
        let results =
            tools::install_tools(&self.app, &self.home, Some(bundle), InstallMode::Replace);
        assert!(
            results.iter().all(|result| result.error.is_none()),
            "{results:?}"
        );
    }

    fn state(&self, bundle: &BundleVersion) -> ToolsState {
        tools::assess(&self.app, &self.home, Some(bundle))
            .unwrap()
            .state
    }

    fn launch(&self, bundle: &BundleVersion) -> tools::LaunchUpdate {
        tools::update_at_launch(&self.app, &self.home, Some(bundle)).unwrap()
    }

    fn hand_copy(&self, kan: &[u8], hook: &[u8]) {
        fs::create_dir_all(self.bin()).unwrap();
        for (name, bytes) in [("kan", kan), ("kanban-hook", hook)] {
            let path = self.bin().join(name);
            fs::write(&path, bytes).unwrap();
            #[cfg(unix)]
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}

fn bundle(version: &str, build: u64) -> BundleVersion {
    BundleVersion {
        version: version.into(),
        build,
    }
}

#[test]
fn newer_versions_and_builds_order_as_numbers() {
    assert!(bundle("0.1.1", 0).is_newer_than(&bundle("0.1.0", 9)));
    assert!(bundle("0.10.0", 0).is_newer_than(&bundle("0.9.0", 0)));
    assert!(bundle("0.1.0", 2001).is_newer_than(&bundle("0.1.0", 1001)));
    assert!(!bundle("0.1.0", 1001).is_newer_than(&bundle("0.1.0", 1001)));
    assert!(!bundle("0.1.0", 1001).is_newer_than(&bundle("0.2.0", 1)));
    assert!(!bundle("0.1", 9).is_newer_than(&bundle("0.1.0", 1)));
}

#[test]
fn an_empty_bin_waits_for_the_guide_and_launch_changes_nothing() {
    let setup = Setup::new();
    let launch = setup.launch(&bundle("0.1.0", 1));
    assert_eq!(launch.assessment.state, ToolsState::Missing);
    assert!(!launch.updated);
    assert!(!setup.bin().exists());
}

#[test]
fn install_records_the_pair_and_matches_the_app() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));

    let assessment = tools::assess(&setup.app, &setup.home, Some(&bundle("0.1.0", 1))).unwrap();
    assert_eq!(assessment.state, ToolsState::Current);
    let record = assessment.record.unwrap();
    assert_eq!(record.bundle(), bundle("0.1.0", 1));
    assert_eq!(record.updated_from, None);
    assert_eq!(record.sha256.len(), 2);
    assert!(!setup.bin().join(RECOVERY_FILE).exists());
    #[cfg(unix)]
    for name in ["kan", "kanban-hook"] {
        let mode = fs::metadata(setup.bin().join(name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o7777, 0o755);
    }
}

#[test]
fn launch_replaces_the_recorded_pair_with_a_newer_build() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1001));
    setup.ship(b"kan 2", b"hook 2");

    let newer = bundle("0.1.0", 2001);
    assert_eq!(setup.state(&newer), ToolsState::Upgradable);
    let launch = setup.launch(&newer);
    assert!(launch.updated);
    assert_eq!(launch.assessment.state, ToolsState::Current);
    let record = launch.assessment.record.unwrap();
    assert_eq!(record.bundle(), newer);
    assert_eq!(record.updated_from, Some(bundle("0.1.0", 1001)));
    assert_eq!(setup.tool("kan"), b"kan 2");
    assert_eq!(setup.tool("kanban-hook"), b"hook 2");
}

#[test]
fn an_equal_or_older_build_replaces_nothing() {
    for app in [
        bundle("0.1.0", 1001),
        bundle("0.1.0", 1),
        bundle("0.0.9", 9999),
    ] {
        let setup = Setup::new();
        setup.install(&bundle("0.1.0", 1001));
        setup.ship(b"kan other", b"hook other");

        assert_eq!(setup.state(&app), ToolsState::NotNewer);
        let launch = setup.launch(&app);
        assert!(!launch.updated);
        assert_eq!(setup.tool("kan"), b"kan 1");
    }
}

#[test]
fn a_hand_copied_pair_waits_for_replace_tools() {
    let setup = Setup::new();
    setup.hand_copy(b"kan old", b"hook old");

    let newer = bundle("9.0.0", 1);
    assert_eq!(setup.state(&newer), ToolsState::NotRecorded);
    assert!(!setup.launch(&newer).updated);
    assert_eq!(setup.tool("kan"), b"kan old");

    setup.install(&newer);
    assert_eq!(setup.state(&newer), ToolsState::Current);
    assert_eq!(setup.tool("kan"), b"kan 1");
}

#[test]
fn an_edited_or_mixed_pair_waits_for_replace_tools() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    fs::write(setup.bin().join("kanban-hook"), b"wrapper").unwrap();
    setup.ship(b"kan 2", b"hook 2");

    let newer = bundle("0.2.0", 1);
    assert_eq!(setup.state(&newer), ToolsState::Changed);
    assert!(!setup.launch(&newer).updated);
    assert_eq!(setup.tool("kanban-hook"), b"wrapper");
}

#[test]
fn one_missing_tool_waits_for_replace_tools() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    fs::remove_file(setup.bin().join("kan")).unwrap();
    setup.ship(b"kan 2", b"hook 2");

    assert_eq!(setup.state(&bundle("0.2.0", 1)), ToolsState::Changed);
}

#[cfg(unix)]
#[test]
fn a_linked_tool_waits_for_replace_tools() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    let elsewhere = setup.home.join("my-kan");
    fs::rename(setup.bin().join("kan"), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, setup.bin().join("kan")).unwrap();
    setup.ship(b"kan 2", b"hook 2");

    let newer = bundle("0.2.0", 1);
    assert_eq!(setup.state(&newer), ToolsState::NotAFile);
    assert!(!setup.launch(&newer).updated);
    assert!(fs::symlink_metadata(setup.bin().join("kan"))
        .unwrap()
        .file_type()
        .is_symlink());
}

#[test]
fn an_unreadable_record_counts_as_no_record() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    fs::write(setup.bin().join(RECORD_FILE), b"{").unwrap();
    setup.ship(b"kan 2", b"hook 2");

    assert_eq!(setup.state(&bundle("0.2.0", 1)), ToolsState::NotRecorded);
}

#[test]
fn a_missing_app_copy_changes_neither_tool() {
    let setup = Setup::new();
    setup.hand_copy(b"kan old", b"hook old");
    fs::remove_file(setup.app.join("kanban-hook")).unwrap();
    let results = tools::install_tools(
        &setup.app,
        &setup.home,
        Some(&bundle("0.1.0", 1)),
        InstallMode::Replace,
    );
    assert!(results[0].error.as_deref().unwrap().contains("kanban-hook"));
    assert_eq!(results[1].state, Some(ToolInstallState::MissingSource));
    assert_eq!(setup.tool("kan"), b"kan old");
    assert!(!setup.bin().join(RECORD_FILE).exists());
    assert_eq!(setup.state(&bundle("0.1.0", 1)), ToolsState::NoSource);
}

#[test]
fn reinstalling_corrects_the_mode_and_reports_same_for_matching_tools() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    #[cfg(unix)]
    {
        fs::set_permissions(setup.bin().join("kan"), fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(setup.state(&bundle("0.1.0", 1)), ToolsState::NotNewer);
    }
    let results = tools::install_tools(
        &setup.app,
        &setup.home,
        Some(&bundle("0.1.0", 1)),
        InstallMode::Replace,
    );
    #[cfg(unix)]
    assert_eq!(results[0].state, Some(ToolInstallState::Installed));
    assert_eq!(results[1].state, Some(ToolInstallState::Same));
    assert_eq!(setup.state(&bundle("0.1.0", 1)), ToolsState::Current);
}

fn fail_second_rename() -> impl FnMut(&Path, &Path) -> io::Result<()> {
    let mut count = 0;
    move |from, to| {
        count += 1;
        if count == 2 {
            Err(io::Error::other("injected failure"))
        } else {
            fs::rename(from, to)
        }
    }
}

#[test]
fn a_failed_second_rename_is_finished_at_the_next_launch() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    setup.ship(b"kan 2", b"hook 2");
    let newer = bundle("0.2.0", 1);

    let mut rename = fail_second_rename();
    let error = tools::update_at_launch_with(&setup.app, &setup.home, Some(&newer), &mut rename);
    assert!(error.is_err());
    assert_eq!(setup.tool("kan"), b"kan 2");
    assert_eq!(setup.tool("kanban-hook"), b"hook 1");
    assert!(setup.bin().join(RECOVERY_FILE).exists());

    let launch = setup.launch(&newer);
    assert_eq!(launch.recovered, Some(Recovered::Finished));
    assert_eq!(launch.assessment.state, ToolsState::Current);
    let record = launch.assessment.record.unwrap();
    assert_eq!(record.bundle(), newer);
    assert_eq!(record.updated_from, Some(bundle("0.1.0", 1)));
    assert_eq!(setup.tool("kanban-hook"), b"hook 2");
    assert!(!setup.bin().join(RECOVERY_FILE).exists());
    assert!(!setup.bin().join("kanban-hook.kanban-tmp").exists());
}

#[test]
fn another_app_finishes_an_interrupted_replacement_then_updates_it() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    setup.ship(b"kan 2", b"hook 2");
    let mut rename = fail_second_rename();
    let _ = tools::update_at_launch_with(
        &setup.app,
        &setup.home,
        Some(&bundle("0.2.0", 1)),
        &mut rename,
    );

    setup.ship(b"kan 3", b"hook 3");
    let launch = setup.launch(&bundle("0.3.0", 1));
    assert_eq!(launch.recovered, Some(Recovered::Finished));
    assert!(
        launch.updated,
        "the finished build 2 pair is recorded, so build 3 replaces it"
    );
    assert_eq!(setup.tool("kan"), b"kan 3");
    assert_eq!(setup.tool("kanban-hook"), b"hook 3");
    let record = launch.assessment.record.unwrap();
    assert_eq!(record.bundle(), bundle("0.3.0", 1));
    assert_eq!(record.updated_from, Some(bundle("0.2.0", 1)));
    assert!(!setup.bin().join(RECOVERY_FILE).exists());
}

#[test]
fn an_interruption_without_its_staged_file_is_rolled_back() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    setup.ship(b"kan 2", b"hook 2");
    let mut rename = fail_second_rename();
    let _ = tools::update_at_launch_with(
        &setup.app,
        &setup.home,
        Some(&bundle("0.2.0", 1)),
        &mut rename,
    );
    fs::remove_file(setup.bin().join("kanban-hook.kanban-tmp")).unwrap();

    setup.ship(b"kan 3", b"hook 3");
    let launch = setup.launch(&bundle("0.1.0", 1));
    assert_eq!(launch.recovered, Some(Recovered::RolledBack));
    assert_eq!(setup.tool("kan"), b"kan 1");
    assert_eq!(setup.tool("kanban-hook"), b"hook 1");
    assert!(!setup.bin().join("kan.kanban-previous").exists());
    assert!(!setup.bin().join(RECOVERY_FILE).exists());
}

#[test]
fn a_tool_changed_after_an_interruption_is_left_alone() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    setup.ship(b"kan 2", b"hook 2");
    let newer = bundle("0.2.0", 1);
    let mut rename = fail_second_rename();
    let _ = tools::update_at_launch_with(&setup.app, &setup.home, Some(&newer), &mut rename);
    fs::write(setup.bin().join("kanban-hook"), b"wrapper").unwrap();

    let launch = setup.launch(&newer);
    assert_eq!(launch.recovered, Some(Recovered::Abandoned));
    assert!(!launch.updated);
    assert_eq!(setup.tool("kanban-hook"), b"wrapper");
    assert_eq!(launch.assessment.state, ToolsState::Changed);
    assert!(!setup.bin().join(RECOVERY_FILE).exists());
    assert!(!setup.bin().join("kanban-hook.kanban-tmp").exists());
}

#[cfg(unix)]
#[test]
fn a_link_to_the_apps_copy_is_not_installed_and_replace_tools_replaces_it() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    let copy = setup.home.join("kan-copy");
    fs::copy(setup.bin().join("kan"), &copy).unwrap();
    fs::remove_file(setup.bin().join("kan")).unwrap();
    std::os::unix::fs::symlink(&copy, setup.bin().join("kan")).unwrap();

    assert_eq!(setup.state(&bundle("0.1.0", 1)), ToolsState::NotAFile);
    setup.install(&bundle("0.1.0", 1));
    let metadata = fs::symlink_metadata(setup.bin().join("kan")).unwrap();
    assert!(metadata.is_file());
    assert_eq!(setup.state(&bundle("0.1.0", 1)), ToolsState::Current);
}

#[cfg(unix)]
#[test]
fn launch_never_writes_through_a_linked_bin_folder() {
    let setup = Setup::new();
    let shared = setup.home.join("shared-bin");
    setup.install(&bundle("0.1.0", 1));
    fs::rename(setup.bin(), &shared).unwrap();
    std::os::unix::fs::symlink(&shared, setup.bin()).unwrap();
    setup.ship(b"kan 2", b"hook 2");

    let launch = setup.launch(&bundle("0.2.0", 1));
    assert!(!launch.updated);
    assert_eq!(launch.assessment.state, ToolsState::LinkedFolder);
    assert_eq!(fs::read(shared.join("kan")).unwrap(), b"kan 1");

    let results = tools::install_tools(
        &setup.app,
        &setup.home,
        Some(&bundle("0.2.0", 1)),
        InstallMode::Replace,
    );
    assert!(results.iter().all(|result| result.error.is_some()));
    assert_eq!(fs::read(shared.join("kan")).unwrap(), b"kan 1");
}

#[cfg(unix)]
#[test]
fn the_guide_never_installs_into_a_linked_folder() {
    let setup = Setup::new();
    let elsewhere = setup.home.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, setup.home.join(".kanban")).unwrap();

    assert_eq!(setup.state(&bundle("0.1.0", 1)), ToolsState::LinkedFolder);
    let results = tools::install_tools(
        &setup.app,
        &setup.home,
        Some(&bundle("0.1.0", 1)),
        InstallMode::IfMissing,
    );
    assert!(results.iter().all(|result| result.error.is_some()));
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

fn journal(setup: &Setup) -> serde_json::Value {
    serde_json::from_slice(&fs::read(setup.bin().join(RECOVERY_FILE)).unwrap()).unwrap()
}

#[cfg(unix)]
#[test]
fn a_staged_file_that_is_not_executable_is_restaged_before_finishing() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    setup.ship(b"kan 2", b"hook 2");
    let newer = bundle("0.2.0", 1);
    let mut fail_all = |_: &Path, _: &Path| Err(io::Error::other("injected failure"));
    let _ = tools::update_at_launch_with(&setup.app, &setup.home, Some(&newer), &mut fail_all);
    let staged = setup.bin().join("kan.kanban-tmp");
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o600)).unwrap();

    let launch = setup.launch(&newer);
    assert_eq!(launch.recovered, Some(Recovered::Finished));
    let mode = fs::metadata(setup.bin().join("kan"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7777, 0o755);
    assert_eq!(launch.assessment.state, ToolsState::Current);
}

#[test]
fn a_crash_right_after_the_journal_is_recovered_twice_over() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    setup.ship(b"kan 2", b"hook 2");
    let newer = bundle("0.2.0", 1);
    let mut fail_all = |_: &Path, _: &Path| Err(io::Error::other("injected failure"));
    let _ = tools::update_at_launch_with(&setup.app, &setup.home, Some(&newer), &mut fail_all);
    for name in ["kan", "kanban-hook"] {
        for suffix in [".kanban-tmp", ".kanban-previous"] {
            fs::remove_file(setup.bin().join(format!("{name}{suffix}"))).unwrap();
        }
    }

    // Recovery from the app's copies crashes after its first rename.
    let mut rename = fail_second_rename();
    assert!(
        tools::update_at_launch_with(&setup.app, &setup.home, Some(&newer), &mut rename).is_err()
    );
    assert_eq!(setup.tool("kan"), b"kan 2");
    assert!(setup.bin().join("kan.kanban-previous").exists());

    // Without the staged hook, a different app cannot finish, so it rolls back from the copy recovery kept.
    fs::remove_file(setup.bin().join("kanban-hook.kanban-tmp")).unwrap();
    setup.ship(b"kan 3", b"hook 3");
    let launch = setup.launch(&bundle("0.1.0", 1));
    assert_eq!(launch.recovered, Some(Recovered::RolledBack));
    assert_eq!(setup.tool("kan"), b"kan 1");
    assert_eq!(setup.tool("kanban-hook"), b"hook 1");
}

#[cfg(unix)]
#[test]
fn a_tool_that_became_a_link_to_its_old_copy_is_left_alone() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    setup.ship(b"kan 2", b"hook 2");
    let newer = bundle("0.2.0", 1);
    let mut rename = fail_second_rename();
    let _ = tools::update_at_launch_with(&setup.app, &setup.home, Some(&newer), &mut rename);
    let copy = setup.home.join("old-hook");
    fs::copy(setup.bin().join("kanban-hook"), &copy).unwrap();
    fs::remove_file(setup.bin().join("kanban-hook")).unwrap();
    std::os::unix::fs::symlink(&copy, setup.bin().join("kanban-hook")).unwrap();

    let launch = setup.launch(&newer);
    assert_eq!(launch.recovered, Some(Recovered::Abandoned));
    assert!(fs::symlink_metadata(setup.bin().join("kanban-hook"))
        .unwrap()
        .file_type()
        .is_symlink());
}

#[cfg(unix)]
#[test]
fn rolling_back_restores_a_dangling_link() {
    let setup = Setup::new();
    setup.hand_copy(b"kan old", b"hook old");
    fs::remove_file(setup.bin().join("kan")).unwrap();
    std::os::unix::fs::symlink("/nowhere/kan", setup.bin().join("kan")).unwrap();
    let mut rename = fail_second_rename();
    let _ = tools::install_with(
        &setup.app,
        &setup.home,
        Some(&bundle("0.1.0", 1)),
        InstallMode::Replace,
        &mut rename,
    );
    assert_eq!(journal(&setup)["previous"]["kan"]["kind"], "link");
    fs::remove_file(setup.bin().join("kanban-hook.kanban-tmp")).unwrap();

    setup.ship(b"kan 3", b"hook 3");
    let launch = setup.launch(&bundle("0.1.0", 1));
    assert_eq!(launch.recovered, Some(Recovered::RolledBack));
    assert_eq!(
        fs::read_link(setup.bin().join("kan")).unwrap(),
        Path::new("/nowhere/kan")
    );
    assert_eq!(setup.tool("kanban-hook"), b"hook old");
}

#[test]
fn a_failed_record_write_waits_for_replace_tools() {
    let setup = Setup::new();
    setup.hand_copy(b"kan old", b"hook old");
    fs::create_dir(setup.bin().join(RECORD_FILE)).unwrap();
    let results = tools::install_tools(
        &setup.app,
        &setup.home,
        Some(&bundle("0.1.0", 1)),
        InstallMode::Replace,
    );
    assert!(results.iter().all(|result| result.error.is_some()));
    assert_eq!(setup.state(&bundle("0.1.0", 1)), ToolsState::Interrupted);

    fs::remove_dir(setup.bin().join(RECORD_FILE)).unwrap();
    setup.install(&bundle("0.1.0", 1));
    assert_eq!(setup.state(&bundle("0.1.0", 1)), ToolsState::Current);
    assert!(setup.bin().join(RECORD_FILE).is_file());
}

#[cfg(unix)]
#[test]
fn an_unreadable_record_does_not_block_replace_tools() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    fs::write(setup.bin().join("kan"), b"edited").unwrap();
    let record = setup.bin().join(RECORD_FILE);
    fs::set_permissions(&record, fs::Permissions::from_mode(0o000)).unwrap();

    assert_eq!(setup.state(&bundle("0.1.0", 1)), ToolsState::NotRecorded);
    fs::set_permissions(&record, fs::Permissions::from_mode(0o644)).unwrap();
}

#[test]
fn the_guides_install_keeps_a_pair_that_appeared_meanwhile() {
    let setup = Setup::new();
    setup.hand_copy(b"kan other", b"hook other");
    let results = tools::install_tools(
        &setup.app,
        &setup.home,
        Some(&bundle("0.1.0", 1)),
        InstallMode::IfMissing,
    );
    assert!(results
        .iter()
        .all(|result| result.state == Some(ToolInstallState::Kept)));
    assert_eq!(setup.tool("kan"), b"kan other");
}

#[test]
fn concurrent_installs_leave_one_recorded_pair() {
    let setup = Setup::new();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| setup.install(&bundle("0.1.0", 1)));
        }
    });
    assert_eq!(setup.state(&bundle("0.1.0", 1)), ToolsState::Current);
    let leftovers: Vec<_> = fs::read_dir(setup.bin())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| {
            name.contains("kanban-tmp") || name.contains("previous") || name == RECOVERY_FILE
        })
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[cfg(unix)]
#[test]
fn an_unreadable_journal_keeps_its_copies_for_later() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    setup.ship(b"kan 2", b"hook 2");
    let newer = bundle("0.2.0", 1);
    let mut rename = fail_second_rename();
    let _ = tools::update_at_launch_with(&setup.app, &setup.home, Some(&newer), &mut rename);
    let journal = setup.bin().join(RECOVERY_FILE);
    fs::set_permissions(&journal, fs::Permissions::from_mode(0o000)).unwrap();

    assert!(tools::update_at_launch(&setup.app, &setup.home, Some(&newer)).is_err());
    assert!(setup.bin().join("kan.kanban-previous").exists());
    assert!(setup.bin().join("kanban-hook.kanban-tmp").exists());

    fs::set_permissions(&journal, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(setup.launch(&newer).recovered, Some(Recovered::Finished));
    assert_eq!(setup.state(&newer), ToolsState::Current);
}

#[test]
fn replacing_the_same_pair_keeps_how_it_got_there() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    setup.ship(b"kan 2", b"hook 2");
    let newer = bundle("0.2.0", 1);
    assert!(setup.launch(&newer).updated);

    setup.install(&newer);
    let record = tools::assess(&setup.app, &setup.home, Some(&newer))
        .unwrap()
        .record
        .unwrap();
    assert_eq!(record.updated_from, Some(bundle("0.1.0", 1)));
}

#[test]
fn a_record_for_other_files_does_not_describe_the_pair() {
    let setup = Setup::new();
    setup.install(&bundle("0.1.0", 1));
    setup.ship(b"kan 2", b"hook 2");
    setup.hand_copy(b"kan 2", b"hook 2");

    let assessment = tools::assess(&setup.app, &setup.home, Some(&bundle("0.2.0", 1))).unwrap();
    assert_eq!(assessment.state, ToolsState::Current);
    assert!(!assessment.record_matches);
}
