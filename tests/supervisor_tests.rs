use std::sync::Mutex;
use std::time::{Duration, Instant};
use std::thread::sleep;

static TEST_LOCK: Mutex<()> = Mutex::new(());

use clap::Parser;
use runit_rs::cli::handlers::list::truncate_ansi_line;
use runit_rs::cli::{Cli, Commands};
use runit_rs::global::{service_dirs, PROCESS_DATA};
use runit_rs::process::list::list_processes;
use runit_rs::process::loader::{load_all_config_entries, load_config_entry_by_name};
use runit_rs::process::manager::{ProcessManager, ServiceError, ServiceState};
use runit_rs::process::unixsock::supervise_and_reap;
use runit_rs::r#struct::config::{Config, ProcessConfig, RestartConfig, ServiceConfig};

fn make_config(name: &str, cmd: &str, args: Vec<&str>, policy: &str, delay: &str, max_retries: u32) -> Config {
    Config {
        version: 1,
        service: ServiceConfig {
            name: name.to_string(),
            startup: false,
            after: Vec::new(),
        },
        process: ProcessConfig {
            command: cmd.to_string(),
            args: args.into_iter().map(String::from).collect(),
            working_directory: String::new(),
            environment: Vec::new(),
            user: None,
            group: None,
        },
        restart: RestartConfig {
            policy: policy.to_string(),
            delay: delay.to_string(),
            max_retries,
        },
    }
}

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        sleep(Duration::from_millis(20));
    }
    pred()
}

#[test]
fn test_on_failure_restart_policy_and_max_retries() {
    let _guard = TEST_LOCK.lock().unwrap();
    let tmp = std::env::temp_dir().join("runit_rs_test_on_failure");
    let cfg = make_config(
        "fail_svc",
        "sh",
        vec!["-c", "exit 1"],
        "on-failure",
        "80ms",
        2,
    );
    let mut pm = ProcessManager::new(cfg).unwrap().with_log_dir(&tmp);
    pm.start().unwrap();
    assert!(matches!(pm.state(), ServiceState::Running { .. }));

    // Wait until it fails after 2 retries -> Failed
    let reached_failed = wait_until(Duration::from_secs(3), || {
        pm.tick().unwrap();
        matches!(pm.state(), ServiceState::Failed(_))
    });
    assert!(reached_failed, "expected Failed state, got {:?}", pm.state());
    assert_eq!(pm.status().retries, 2);
    if let ServiceState::Failed(msg) = pm.state() {
        assert!(msg.contains("max retries (2) reached"), "unexpected msg: {msg}");
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_always_restart_policy_on_zero_exit() {
    let _guard = TEST_LOCK.lock().unwrap();
    let tmp = std::env::temp_dir().join("runit_rs_test_always");
    let cfg = make_config(
        "always_svc",
        "sh",
        vec!["-c", "exit 0"],
        "always",
        "50ms",
        1,
    );
    let mut pm = ProcessManager::new(cfg).unwrap().with_log_dir(&tmp);
    pm.start().unwrap();

    let reached_failed = wait_until(Duration::from_secs(3), || {
        pm.tick().unwrap();
        matches!(pm.state(), ServiceState::Failed(_))
    });
    assert!(reached_failed, "expected Failed state after 1 retry, got {:?}", pm.state());
    assert_eq!(pm.status().retries, 1);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_process_manager_restart_replaces_pid() {
    let _guard = TEST_LOCK.lock().unwrap();
    let tmp = std::env::temp_dir().join("runit_rs_test_restart");
    let cfg = make_config(
        "sleep_svc",
        "sleep",
        vec!["30"],
        "no",
        "100ms",
        0,
    );
    let mut pm = ProcessManager::new(cfg).unwrap().with_log_dir(&tmp);
    pm.start().unwrap();
    let pid1 = pm.id().expect("expected pid1");

    pm.restart().unwrap();
    let pid2 = pm.id().expect("expected pid2");
    assert_ne!(pid1, pid2);
    assert!(matches!(pm.state(), ServiceState::Running { .. }));

    pm.stop().unwrap();
    assert!(matches!(pm.state(), ServiceState::Stopped));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_supervise_and_reap_updates_managed_service() {
    let _guard = TEST_LOCK.lock().unwrap();
    let tmp = std::env::temp_dir().join("runit_rs_test_supervise");
    let cfg = make_config(
        "supervise_svc",
        "sh",
        vec!["-c", "exit 1"],
        "on-failure",
        "50ms",
        1,
    );
    let mut pm = ProcessManager::new(cfg).unwrap().with_log_dir(&tmp);
    pm.start().unwrap();
    {
        let mut data = PROCESS_DATA.lock().unwrap();
        data.insert("supervise_svc".to_string(), pm);
    }

    let reached_failed = wait_until(Duration::from_secs(3), || {
        supervise_and_reap();
        let data = PROCESS_DATA.lock().unwrap();
        matches!(
            data.get("supervise_svc").map(|p| p.state()),
            Some(ServiceState::Failed(_))
        )
    });
    assert!(reached_failed, "supervise_and_reap did not drive service to Failed");

    let mut data = PROCESS_DATA.lock().unwrap();
    if let Some(mut pm) = data.remove("supervise_svc") {
        let _ = pm.stop();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_cli_parses_restart_subcommand() {
    let cli = Cli::try_parse_from(["runitrs", "restart", "nginx", "redis"]).unwrap();
    match cli.command {
        Commands::Restart { units } => assert_eq!(units, vec!["nginx", "redis"]),
        _ => panic!("expected Commands::Restart"),
    }
}

#[test]
fn test_config_user_group_optional_and_flexible() {
    let legacy_yaml = r#"
version: 1
service:
  name: legacy
  startup: false
  after: []
process:
  command: /bin/true
restart:
  policy: no
  delay: 1s
  max_retries: 0
"#;
    let legacy: Config = serde_yaml::from_str(legacy_yaml).unwrap();
    assert_eq!(legacy.process.user, None);
    assert_eq!(legacy.process.group, None);

    let userspace_yaml = r#"
version: 1
service:
  name: userspace
  startup: false
  after: []
process:
  command: /bin/true
  user: 1000
  group: www-data
restart:
  policy: no
  delay: 1s
  max_retries: 0
"#;
    let userspace: Config = serde_yaml::from_str(userspace_yaml).unwrap();
    assert_eq!(userspace.process.user.as_deref(), Some("1000"));
    assert_eq!(userspace.process.group.as_deref(), Some("www-data"));
}

#[test]
fn test_spawn_with_current_and_invalid_user_group() {
    let _guard = TEST_LOCK.lock().unwrap();
    let tmp = std::env::temp_dir().join("runit_rs_test_userspace");

    // Current numeric uid/gid should succeed without root
    let mut cfg_ok = make_config("uid_ok", "sh", vec!["-c", "exit 0"], "no", "50ms", 0);
    let uid = unsafe { libc::getuid() };
    let gid = unsafe { libc::getgid() };
    cfg_ok.process.user = Some(uid.to_string());
    cfg_ok.process.group = Some(gid.to_string());

    let mut pm_ok = ProcessManager::new(cfg_ok).unwrap().with_log_dir(&tmp);
    pm_ok.start().unwrap();
    assert!(matches!(pm_ok.state(), ServiceState::Running { .. }));
    pm_ok.stop().unwrap();

    // Nonexistent user should fail with InvalidConfig
    let mut cfg_bad_user = make_config("bad_user", "sh", vec!["-c", "exit 0"], "no", "50ms", 0);
    cfg_bad_user.process.user = Some("definitely_nonexistent_user_xyz_123".to_string());
    let mut pm_bad_user = ProcessManager::new(cfg_bad_user).unwrap().with_log_dir(&tmp);
    let err = pm_bad_user.start().unwrap_err();
    assert!(matches!(err, ServiceError::InvalidConfig(_)), "got {err:?}");

    // Nonexistent group should fail with InvalidConfig
    let mut cfg_bad_group = make_config("bad_group", "sh", vec!["-c", "exit 0"], "no", "50ms", 0);
    cfg_bad_group.process.group = Some("definitely_nonexistent_group_xyz_123".to_string());
    let mut pm_bad_group = ProcessManager::new(cfg_bad_group).unwrap().with_log_dir(&tmp);
    let err = pm_bad_group.start().unwrap_err();
    assert!(matches!(err, ServiceError::InvalidConfig(_)), "got {err:?}");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_alternative_service_dirs_and_subfolders() {
    let _guard = TEST_LOCK.lock().unwrap();
    let base = std::env::temp_dir().join("runit_rs_test_alt_dirs");
    let _ = std::fs::remove_dir_all(&base);
    let dir1 = base.join("dir1");
    let dir1_sub = dir1.join("web");
    let dir2 = base.join("dir2");
    let dir2_sub = dir2.join("db/nested");

    std::fs::create_dir_all(&dir1_sub).unwrap();
    std::fs::create_dir_all(&dir2_sub).unwrap();

    let yaml_a = r#"
version: 1
service:
  name: svc_a
  startup: false
  after: []
process:
  command: /bin/true
restart:
  policy: no
  delay: 1s
  max_retries: 0
"#;
    let yaml_b = r#"
version: 1
service:
  name: svc_b
  startup: false
  after: []
process:
  command: /bin/true
restart:
  policy: no
  delay: 1s
  max_retries: 0
"#;
    let yaml_a_dup = r#"
version: 1
service:
  name: svc_a
  startup: false
  after: []
process:
  command: /bin/false
restart:
  policy: no
  delay: 1s
  max_retries: 0
"#;

    let path_a = dir1_sub.join("nginx.yaml");
    let path_b = dir2_sub.join("postgres.yml");
    let path_a_dup = dir2.join("dup_a.yaml");
    std::fs::write(&path_a, yaml_a).unwrap();
    std::fs::write(&path_b, yaml_b).unwrap();
    std::fs::write(&path_a_dup, yaml_a_dup).unwrap();

    let env_val = std::env::join_paths([&dir1, &dir2]).unwrap();
    unsafe {
        std::env::set_var("RUNITRS_SERVICE_DIRS", &env_val);
    }

    let dirs = service_dirs();
    assert_eq!(dirs, vec![dir1.clone(), dir2.clone()]);

    let entries = load_all_config_entries();
    assert_eq!(entries.len(), 2);

    let found_a = load_config_entry_by_name("svc_a").expect("svc_a by service name");
    assert_eq!(found_a.path, path_a);
    assert_eq!(found_a.config.process.command, "/bin/true");

    let found_a_rel = load_config_entry_by_name("web/nginx").expect("svc_a by relative subpath");
    assert_eq!(found_a_rel.config.service.name, "svc_a");

    let found_b = load_config_entry_by_name("svc_b").expect("svc_b in nested dir2");
    assert_eq!(found_b.path, path_b);

    unsafe {
        std::env::remove_var("RUNITRS_SERVICE_DIRS");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn test_service_after_field_default_and_list() {
    let without_after = r#"
version: 1
service:
  name: no_after
process:
  command: /bin/true
restart:
  policy: no
  delay: 1s
  max_retries: 0
"#;
    let cfg: Config = serde_yaml::from_str(without_after).unwrap();
    assert!(cfg.service.after.is_empty());

    let with_after = r#"
version: 1
service:
  name: website
  after:
    - nginx
process:
  command: live-server
restart:
  policy: never
  delay: 3s
  max_retries: 5
"#;
    let cfg2: Config = serde_yaml::from_str(with_after).unwrap();
    assert_eq!(cfg2.service.after, vec!["nginx"]);
}

#[test]
fn test_list_colors_service_names_and_sanitizes_multiline_command() {
    let _guard = TEST_LOCK.lock().unwrap();
    let base = std::env::temp_dir().join("runit_rs_test_list_fmt");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

    // Inactive service (only in yaml dir, not started)
    let inactive_yaml = r#"
version: 1
service:
  name: svc_inactive
  startup: false
process:
  command: /bin/sh
  args:
    - -c
    - |
      echo line1
      echo line2
restart:
  policy: no
  delay: 1s
  max_retries: 0
"#;
    std::fs::write(base.join("svc_inactive.yaml"), inactive_yaml).unwrap();

    unsafe {
        std::env::set_var("RUNITRS_SERVICE_DIRS", &base);
    }

    // Running service
    let cfg_run = make_config("svc_run", "sleep", vec!["30"], "no", "100ms", 0);
    let mut pm_run = ProcessManager::new(cfg_run).unwrap().with_log_dir(&base);
    pm_run.start().unwrap();

    // Failed service
    let cfg_fail = make_config("svc_fail", "sh", vec!["-c", "exit 1"], "no", "50ms", 0);
    let mut pm_fail = ProcessManager::new(cfg_fail).unwrap().with_log_dir(&base);
    pm_fail.start().unwrap();
    let reached_failed = wait_until(Duration::from_secs(3), || {
        pm_fail.tick().unwrap();
        matches!(pm_fail.state(), ServiceState::Failed(_))
    });
    assert!(reached_failed);

    {
        let mut data = PROCESS_DATA.lock().unwrap();
        data.insert("svc_run".to_string(), pm_run);
        data.insert("svc_fail".to_string(), pm_fail);
    }

    let res = list_processes().unwrap();
    let lines: Vec<&str> = res.message.lines().collect();

    // Header + 3 services = exactly 4 lines (no multiline command wrap)
    assert_eq!(lines.len(), 4, "unexpected list output:\n{}", res.message);

    let run_line = lines.iter().find(|l| l.contains("svc_run")).unwrap();
    let inactive_line = lines.iter().find(|l| l.contains("svc_inactive")).unwrap();
    let fail_line = lines.iter().find(|l| l.contains("svc_fail")).unwrap();

    assert!(run_line.starts_with("\x1b[1;32msvc_run\x1b[0m"), "running service should be green: {run_line:?}");
    assert!(inactive_line.starts_with("svc_inactive "), "inactive service should be normal color: {inactive_line:?}");
    assert!(fail_line.starts_with("\x1b[1;31msvc_fail\x1b[0m"), "failed service should be red: {fail_line:?}");
    assert!(inactive_line.contains("/bin/sh -c echo line1 echo line2"), "multiline command should collapse to single line: {inactive_line:?}");

    {
        let mut data = PROCESS_DATA.lock().unwrap();
        if let Some(mut pm) = data.remove("svc_run") {
            let _ = pm.stop();
        }
        data.remove("svc_fail");
    }
    unsafe {
        std::env::remove_var("RUNITRS_SERVICE_DIRS");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn test_truncate_ansi_line_preserves_escapes_and_clips_width() {
    let line = "\x1b[1;32msvc_run\x1b[0m   1234   \x1b[1;32mactive (running)\x1b[0m   /usr/bin/very-long-command --with-many-flags";
    let clipped = truncate_ansi_line(line, 40);
    assert!(clipped.ends_with("...\x1b[0m"), "got: {clipped:?}");
    assert!(clipped.starts_with("\x1b[1;32msvc_run\x1b[0m"));

    // Short line is returned untouched
    let short = "\x1b[1;31mfail\x1b[0m   -";
    assert_eq!(truncate_ansi_line(short, 40), short);
}
