use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

static TEST_LOCK: Mutex<()> = Mutex::new(());

use clap::Parser;
use runit_rs::cli::handlers::list::truncate_ansi_line;
use runit_rs::cli::{Cli, Commands};
use runit_rs::global::{PROCESS_DATA, service_dirs};
use runit_rs::process::list::list_processes;
use runit_rs::process::loader::{load_all_config_entries, load_config_entry_by_name, load_service};
use runit_rs::process::manager::{
    ProcessManager, ServiceError, ServiceState, lookup_supplementary_groups,
};
use runit_rs::process::reload::reload_process;
use runit_rs::process::start::start_with_name;
use runit_rs::process::unixsock::supervise_and_reap;
use runit_rs::r#struct::config::{
    Config, ExecCommand, LimitValue, LimitsConfig, ProcessConfig, ReadinessConfig, RestartConfig,
    RuntimeDirectoryConfig, ServiceConfig, ServiceType,
};

fn make_config(
    name: &str,
    cmd: &str,
    args: Vec<&str>,
    policy: &str,
    delay: &str,
    max_retries: u32,
) -> Config {
    Config {
        version: 1,
        service: ServiceConfig {
            name: name.to_string(),
            startup: false,
            service_type: ServiceType::Simple,
            after: Vec::new(),
            requires: Vec::new(),
            pid_file: None,
            remain_after_exit: None,
            readiness: None,
        },
        process: ProcessConfig {
            command: cmd.to_string(),
            args: args.into_iter().map(String::from).collect(),
            working_directory: String::new(),
            environment: Vec::new(),
            environment_file: Vec::new(),
            user: None,
            group: None,
            runtime_directory: Vec::new(),
            limits: None,
            exec_start_pre: Vec::new(),
            exec_start_post: Vec::new(),
            exec_stop: None,
            exec_reload: None,
            stop_timeout: None,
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

fn clear_process_data() {
    let mut data = PROCESS_DATA.lock().unwrap();
    for (_, mut pm) in data.drain() {
        let _ = pm.stop();
    }
}

#[test]
fn test_on_failure_restart_policy_and_max_retries() {
    let _guard = TEST_LOCK.lock().unwrap();
    let tmp = std::env::temp_dir().join("runit_rs_test_on_failure");
    let cfg = make_config("fail_svc", "sh", vec!["-c", "exit 1"], "on-failure", "80ms", 2);
    let mut pm = ProcessManager::new(cfg).unwrap().with_log_dir(&tmp);
    pm.start().unwrap();
    assert!(matches!(pm.state(), ServiceState::Running { .. }));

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
    let cfg = make_config("always_svc", "sh", vec!["-c", "exit 0"], "always", "50ms", 1);
    let mut pm = ProcessManager::new(cfg).unwrap().with_log_dir(&tmp);
    pm.start().unwrap();

    let reached_failed = wait_until(Duration::from_secs(3), || {
        pm.tick().unwrap();
        matches!(pm.state(), ServiceState::Failed(_))
    });
    assert!(
        reached_failed,
        "expected Failed state after 1 retry, got {:?}",
        pm.state()
    );
    assert_eq!(pm.status().retries, 1);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_process_manager_restart_replaces_pid() {
    let _guard = TEST_LOCK.lock().unwrap();
    let tmp = std::env::temp_dir().join("runit_rs_test_restart");
    let cfg = make_config("sleep_svc", "sleep", vec!["30"], "no", "100ms", 0);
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
    clear_process_data();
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

    clear_process_data();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_cli_parses_restart_and_reload_subcommands() {
    let cli = Cli::try_parse_from(["runitrs", "restart", "nginx", "redis"]).unwrap();
    match cli.command {
        Commands::Restart { units } => assert_eq!(units, vec!["nginx", "redis"]),
        _ => panic!("expected Commands::Restart"),
    }

    let cli_reload = Cli::try_parse_from(["runitrs", "reload", "nginx"]).unwrap();
    match cli_reload.command {
        Commands::Reload { units } => assert_eq!(units, vec!["nginx"]),
        _ => panic!("expected Commands::Reload"),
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
    assert_eq!(legacy.service.service_type, ServiceType::Simple);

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

    let mut cfg_ok = make_config("uid_ok", "sh", vec!["-c", "exit 0"], "no", "50ms", 0);
    let uid = unsafe { libc::getuid() };
    let gid = unsafe { libc::getgid() };
    cfg_ok.process.user = Some(uid.to_string());
    cfg_ok.process.group = Some(gid.to_string());

    let mut pm_ok = ProcessManager::new(cfg_ok).unwrap().with_log_dir(&tmp);
    pm_ok.start().unwrap();
    assert!(matches!(pm_ok.state(), ServiceState::Running { .. }));
    pm_ok.stop().unwrap();

    let mut cfg_bad_user = make_config("bad_user", "sh", vec!["-c", "exit 0"], "no", "50ms", 0);
    cfg_bad_user.process.user = Some("definitely_nonexistent_user_xyz_123".to_string());
    let mut pm_bad_user = ProcessManager::new(cfg_bad_user).unwrap().with_log_dir(&tmp);
    let err = pm_bad_user.start().unwrap_err();
    assert!(matches!(err, ServiceError::InvalidConfig(_)), "got {err:?}");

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
    clear_process_data();
    let base = std::env::temp_dir().join("runit_rs_test_list_fmt");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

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

    let cfg_run = make_config("svc_run", "sleep", vec!["30"], "no", "100ms", 0);
    let mut pm_run = ProcessManager::new(cfg_run).unwrap().with_log_dir(&base);
    pm_run.start().unwrap();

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

    assert_eq!(lines.len(), 4, "unexpected list output:\n{}", res.message);

    let run_line = lines.iter().find(|l| l.contains("svc_run")).unwrap();
    let inactive_line = lines.iter().find(|l| l.contains("svc_inactive")).unwrap();
    let fail_line = lines.iter().find(|l| l.contains("svc_fail")).unwrap();

    assert!(
        run_line.starts_with("\x1b[1;32msvc_run\x1b[0m"),
        "running service should be green: {run_line:?}"
    );
    assert!(
        inactive_line.starts_with("svc_inactive "),
        "inactive service should be normal color: {inactive_line:?}"
    );
    assert!(
        fail_line.starts_with("\x1b[1;31msvc_fail\x1b[0m"),
        "failed service should be red: {fail_line:?}"
    );
    assert!(
        inactive_line.contains("/bin/sh -c echo line1 echo line2"),
        "multiline command should collapse to single line: {inactive_line:?}"
    );

    clear_process_data();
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

    let short = "\x1b[1;31mfail\x1b[0m   -";
    assert_eq!(truncate_ansi_line(short, 40), short);
}

// ============================================================================
// Tahap 1 Feature Tests
// ============================================================================

#[test]
fn test_oneshot_service_with_and_without_remain_after_exit() {
    let _guard = TEST_LOCK.lock().unwrap();
    let tmp = std::env::temp_dir().join("runit_rs_test_oneshot");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let marker = tmp.join("oneshot_ran.txt");

    // 1. Oneshot with remain_after_exit = true
    let mut cfg = make_config(
        "oneshot_remain",
        "sh",
        vec!["-c", &format!("echo ok > {}", marker.display())],
        "no",
        "1s",
        0,
    );
    cfg.service.service_type = ServiceType::Oneshot;
    cfg.service.remain_after_exit = Some(true);

    let mut pm = ProcessManager::new(cfg).unwrap().with_log_dir(&tmp);
    pm.start().unwrap();
    assert_eq!(*pm.state(), ServiceState::ActiveExited);
    assert!(pm.is_active());
    assert_eq!(std::fs::read_to_string(&marker).unwrap().trim(), "ok");

    pm.stop().unwrap();
    assert_eq!(*pm.state(), ServiceState::Stopped);

    // 2. Oneshot with remain_after_exit = false (default)
    let mut cfg2 = make_config("oneshot_plain", "sh", vec!["-c", "exit 0"], "no", "1s", 0);
    cfg2.service.service_type = ServiceType::Oneshot;
    let mut pm2 = ProcessManager::new(cfg2).unwrap().with_log_dir(&tmp);
    pm2.start().unwrap();
    assert_eq!(*pm2.state(), ServiceState::Stopped);

    // 3. Failing oneshot returns error and sets Failed state
    let mut cfg3 = make_config("oneshot_fail", "sh", vec!["-c", "exit 42"], "no", "1s", 0);
    cfg3.service.service_type = ServiceType::Oneshot;
    let mut pm3 = ProcessManager::new(cfg3).unwrap().with_log_dir(&tmp);
    assert!(pm3.start().is_err());
    assert!(matches!(pm3.state(), ServiceState::Failed(_)));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_forking_service_with_pid_file_tracking_and_stop() {
    let _guard = TEST_LOCK.lock().unwrap();
    let tmp = std::env::temp_dir().join("runit_rs_test_forking");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let pid_file = tmp.join("daemon.pid");

    let script = format!(
        "nohup sleep 30 >/dev/null 2>&1 & echo $! > '{}'; exit 0",
        pid_file.display()
    );
    let mut cfg = make_config("forking_svc", "sh", vec!["-c", &script], "no", "100ms", 0);
    cfg.service.service_type = ServiceType::Forking;
    cfg.service.pid_file = Some(pid_file.to_string_lossy().to_string());

    let mut pm = ProcessManager::new(cfg).unwrap().with_log_dir(&tmp);
    pm.start().unwrap();
    let pid = pm.id().expect("forking daemon should have tracked pid");
    assert!(matches!(pm.state(), ServiceState::Running { pid: p } if *p == pid));
    assert!(pm.is_running());

    // Stop should terminate the forked daemon and clean up pid file
    pm.stop().unwrap();
    assert_eq!(*pm.state(), ServiceState::Stopped);
    assert!(!pm.is_running());
    assert!(!pid_file.exists(), "stale pid file should be cleaned up on stop");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_exec_start_pre_post_stop_and_reload() {
    let _guard = TEST_LOCK.lock().unwrap();
    clear_process_data();
    let tmp = std::env::temp_dir().join("runit_rs_test_hooks");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let trace = tmp.join("trace.log");

    // Failing exec_start_pre aborts start unless ignore_failure=true
    let mut cfg_fail = make_config("pre_fail", "sleep", vec!["10"], "no", "1s", 0);
    cfg_fail.process.exec_start_pre.push(ExecCommand {
        command: "sh".to_string(),
        args: vec!["-c".to_string(), "exit 1".to_string()],
        ignore_failure: false,
        run_as_root: false,
    });
    let mut pm_fail = ProcessManager::new(cfg_fail).unwrap().with_log_dir(&tmp);
    assert!(pm_fail.start().is_err());
    assert!(matches!(pm_fail.state(), ServiceState::Failed(_)));

    // Full hook chain: ignore_failure pre, normal pre, post, reload (with MAINPID), stop
    let mut cfg = make_config("hooks_svc", "sleep", vec!["30"], "no", "1s", 0);
    cfg.process.exec_start_pre = vec![
        ExecCommand {
            command: "sh".to_string(),
            args: vec!["-c".to_string(), "exit 1".to_string()],
            ignore_failure: true,
            run_as_root: false,
        },
        ExecCommand {
            command: "sh".to_string(),
            args: vec!["-c".to_string(), format!("echo pre >> '{}'", trace.display())],
            ignore_failure: false,
            run_as_root: false,
        },
    ];
    cfg.process.exec_start_post = vec![ExecCommand {
        command: "sh".to_string(),
        args: vec![
            "-c".to_string(),
            format!("echo post:$MAINPID >> '{}'", trace.display()),
        ],
        ignore_failure: false,
        run_as_root: false,
    }];
    cfg.process.exec_reload = Some(ExecCommand {
        command: "sh".to_string(),
        args: vec![
            "-c".to_string(),
            format!("echo reload:$MAINPID >> '{}'", trace.display()),
        ],
        ignore_failure: false,
        run_as_root: false,
    });
    cfg.process.exec_stop = Some(ExecCommand {
        command: "sh".to_string(),
        args: vec![
            "-c".to_string(),
            format!("echo stop:$MAINPID >> '{}'", trace.display()),
        ],
        ignore_failure: false,
        run_as_root: false,
    });

    let mut pm = ProcessManager::new(cfg).unwrap().with_log_dir(&tmp);
    pm.start().unwrap();
    let pid = pm.id().unwrap();

    // Test reload via reload_process IPC handler as well
    {
        let mut data = PROCESS_DATA.lock().unwrap();
        data.insert("hooks_svc".to_string(), pm);
    }
    let reload_res = reload_process("hooks_svc".to_string()).unwrap();
    assert!(reload_res.status, "reload failed: {}", reload_res.message);

    {
        let mut data = PROCESS_DATA.lock().unwrap();
        let mut pm = data.remove("hooks_svc").unwrap();
        pm.stop().unwrap();
    }

    let content = std::fs::read_to_string(&trace).unwrap();
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(
        lines,
        vec![
            "pre".to_string(),
            format!("post:{pid}"),
            format!("reload:{pid}"),
            format!("stop:{pid}"),
        ]
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_environment_file_and_var_expansion() {
    let _guard = TEST_LOCK.lock().unwrap();
    let tmp = std::env::temp_dir().join("runit_rs_test_envfile");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let env_file = tmp.join("service.env");
    std::fs::write(
        &env_file,
        "# comment line\nexport GREETING=\"hello world\"\nEXTRA_ARGS='--flag1 value1'\nPORT=8080\n",
    )
    .unwrap();
    let out_file = tmp.join("env_out.txt");

    // 1. Optional missing file prefixed with '-' is ignored; env vars are loaded
    let mut cfg = make_config(
        "env_shell_svc",
        "sh",
        vec![
            "-c",
            &format!(
                "printf '%s|%s' \"$GREETING\" \"$PORT\" > '{}'",
                out_file.display()
            ),
        ],
        "no",
        "1s",
        0,
    );
    cfg.service.service_type = ServiceType::Oneshot;
    cfg.process.environment_file = vec![
        format!("-{}", tmp.join("nonexistent.env").display()),
        env_file.to_string_lossy().to_string(),
    ];
    cfg.process.environment = vec!["PORT=9090".to_string()]; // overrides env_file

    let mut pm = ProcessManager::new(cfg).unwrap().with_log_dir(&tmp);
    pm.start().unwrap();
    assert_eq!(
        std::fs::read_to_string(&out_file).unwrap(),
        "hello world|9090"
    );

    // 2. Non-shell binary expands $EXTRA_ARGS and ${PORT} directly
    let mut cfg2 = make_config(
        "env_direct_svc",
        "/bin/echo",
        vec!["$EXTRA_ARGS", "port=${PORT}", "$UNSET_OPTIONAL"],
        "no",
        "1s",
        0,
    );
    cfg2.service.service_type = ServiceType::Oneshot;
    cfg2.process.environment_file = vec![env_file.to_string_lossy().to_string()];
    let mut pm2 = ProcessManager::new(cfg2).unwrap().with_log_dir(&tmp);
    pm2.start().unwrap();
    let log_content = std::fs::read_to_string(pm2.log_path()).unwrap();
    assert!(
        log_content.contains("--flag1 value1 port=8080"),
        "unexpected expanded log: {log_content:?}"
    );
    assert!(!log_content.contains("UNSET_OPTIONAL"));

    // 3. Required missing environment_file fails start
    let mut cfg3 = make_config("env_missing_req", "/bin/true", vec![], "no", "1s", 0);
    cfg3.service.service_type = ServiceType::Oneshot;
    cfg3.process.environment_file = vec![tmp.join("must_exist.env").to_string_lossy().to_string()];
    let mut pm3 = ProcessManager::new(cfg3).unwrap().with_log_dir(&tmp);
    assert!(pm3.start().is_err());

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_runtime_directory_and_limits_applied() {
    let _guard = TEST_LOCK.lock().unwrap();
    let tmp = std::env::temp_dir().join("runit_rs_test_rt_limits");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let rt_dir = tmp.join("run_sub/app");
    let limit_out = tmp.join("nofile.txt");

    let mut cfg = make_config(
        "rt_limits_svc",
        "sh",
        vec!["-c", &format!("ulimit -n > '{}'", limit_out.display())],
        "no",
        "1s",
        0,
    );
    cfg.service.service_type = ServiceType::Oneshot;
    cfg.process.runtime_directory = vec![RuntimeDirectoryConfig {
        path: rt_dir.to_string_lossy().to_string(),
        mode: Some("0750".to_string()),
        user: None,
        group: None,
    }];
    cfg.process.limits = Some(LimitsConfig {
        nofile: Some(LimitValue::Value(512)),
        ..Default::default()
    });

    let mut pm = ProcessManager::new(cfg).unwrap().with_log_dir(&tmp);
    pm.start().unwrap();

    assert!(rt_dir.is_dir(), "runtime directory should be created");
    let mode = std::fs::metadata(&rt_dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o750, "expected mode 0750, got {:o}", mode);

    let applied_nofile: u64 = std::fs::read_to_string(&limit_out)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(applied_nofile, 512);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_initgroups_resolves_supplementary_groups() {
    // Current user should resolve at least their primary gid and any supplementary groups
    let uid = unsafe { libc::getuid() };
    let gid = unsafe { libc::getgid() };
    let user = std::env::var("USER").unwrap_or_else(|_| "root".to_string());
    if uid != 0 || user == "root" {
        let groups = lookup_supplementary_groups(&user, gid).unwrap();
        assert!(
            groups.contains(&gid),
            "expected primary gid {gid} in {groups:?}"
        );
    }
}

#[test]
fn test_template_instantiation_and_symlink() {
    let _guard = TEST_LOCK.lock().unwrap();
    clear_process_data();
    let base = std::env::temp_dir().join("runit_rs_test_templates");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

    let out_file = base.join("instance_out.txt");
    let template_yaml = format!(
        r#"version: 1
service:
  name: worker@
  type: oneshot
  startup: true
process:
  command: sh
  args:
    - -c
    - "echo '%p|%i|%I|%n|%%' > '{}'"
restart:
  policy: no
  delay: 1s
  max_retries: 0
"#,
        out_file.display()
    );
    let tpl_path = base.join("worker@.yaml");
    std::fs::write(&tpl_path, &template_yaml).unwrap();

    unsafe {
        std::env::set_var("RUNITRS_SERVICE_DIRS", &base);
        std::env::set_var("RUNITRS_LOG_DIR", &base);
    }

    // 1. Raw template is NOT auto-started by load_service even if startup: true
    load_service().unwrap();
    {
        let data = PROCESS_DATA.lock().unwrap();
        assert!(
            !data.contains_key("worker@"),
            "template must not be auto-started"
        );
    }

    // 2. Dynamic start of worker@17-main expands %i, %I, %n, %p, %%
    let res = start_with_name("worker@17-main".to_string()).unwrap();
    assert!(res.status, "start instance failed: {}", res.message);
    assert_eq!(
        std::fs::read_to_string(&out_file).unwrap().trim(),
        "worker|17-main|17/main|worker@17-main|%"
    );

    // 3. Symlink worker@auto-1.yaml -> worker@.yaml IS instantiated and auto-started
    clear_process_data();
    let _ = std::fs::remove_file(&out_file);
    std::os::unix::fs::symlink(&tpl_path, base.join("worker@auto-1.yaml")).unwrap();
    load_service().unwrap();
    assert_eq!(
        std::fs::read_to_string(&out_file).unwrap().trim(),
        "worker|auto-1|auto/1|worker@auto-1|%"
    );

    clear_process_data();
    unsafe {
        std::env::remove_var("RUNITRS_SERVICE_DIRS");
        std::env::remove_var("RUNITRS_LOG_DIR");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn test_readiness_path_tcp_command_and_after_ordering() {
    let _guard = TEST_LOCK.lock().unwrap();
    clear_process_data();
    let base = std::env::temp_dir().join("runit_rs_test_readiness");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

    // 1. Readiness path + after ordering: service B runs AFTER service A creates ready file
    let ready_file = base.join("a.ready");
    let b_saw_ready = base.join("b_ok.txt");

    let svc_a = format!(
        r#"version: 1
service:
  name: svc_a
  startup: true
  readiness:
    path: "{}"
    timeout: 5s
    interval: 50ms
process:
  command: sh
  args:
    - -c
    - "sleep 0.25; touch '{}'; sleep 30"
restart:
  policy: no
  delay: 1s
  max_retries: 0
"#,
        ready_file.display(),
        ready_file.display()
    );
    let svc_b = format!(
        r#"version: 1
service:
  name: svc_b
  type: oneshot
  startup: true
  after:
    - svc_a
process:
  command: sh
  args:
    - -c
    - "test -f '{}' && echo ready_seen > '{}'"
restart:
  policy: no
  delay: 1s
  max_retries: 0
"#,
        ready_file.display(),
        b_saw_ready.display()
    );
    let svc_manual = r#"version: 1
service:
  name: svc_manual
  startup: false
process:
  command: /bin/true
restart:
  policy: no
  delay: 1s
  max_retries: 0
"#;
    std::fs::write(base.join("svc_a.yaml"), svc_a).unwrap();
    std::fs::write(base.join("svc_b.yaml"), svc_b).unwrap();
    std::fs::write(base.join("svc_manual.yaml"), svc_manual).unwrap();

    unsafe {
        std::env::set_var("RUNITRS_SERVICE_DIRS", &base);
        std::env::set_var("RUNITRS_LOG_DIR", &base);
    }

    load_service().unwrap();
    assert_eq!(
        std::fs::read_to_string(&b_saw_ready).unwrap().trim(),
        "ready_seen"
    );
    {
        let data = PROCESS_DATA.lock().unwrap();
        assert!(
            !data.contains_key("svc_manual"),
            "startup: false service must not be started by load_service"
        );
    }

    // 2. TCP readiness check against local listener
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let mut cfg_tcp = make_config("tcp_ready", "sleep", vec!["10"], "no", "1s", 0);
    cfg_tcp.service.readiness = Some(ReadinessConfig {
        tcp: Some(addr.to_string()),
        path: None,
        command: None,
        timeout: "2s".to_string(),
        interval: "50ms".to_string(),
    });
    let mut pm_tcp = ProcessManager::new(cfg_tcp).unwrap().with_log_dir(&base);
    pm_tcp.start().unwrap();
    pm_tcp.stop().unwrap();
    drop(listener);

    // 3. Readiness fails fast when process crashes
    let mut cfg_crash = make_config("crash_ready", "sh", vec!["-c", "exit 1"], "no", "1s", 0);
    cfg_crash.service.readiness = Some(ReadinessConfig {
        tcp: None,
        path: Some(base.join("never_created").to_string_lossy().to_string()),
        command: None,
        timeout: "5s".to_string(),
        interval: "50ms".to_string(),
    });
    let start_t = Instant::now();
    let mut pm_crash = ProcessManager::new(cfg_crash).unwrap().with_log_dir(&base);
    assert!(pm_crash.start().is_err());
    assert!(
        start_t.elapsed() < Duration::from_secs(2),
        "readiness should fail fast when process exits"
    );

    clear_process_data();
    unsafe {
        std::env::remove_var("RUNITRS_SERVICE_DIRS");
        std::env::remove_var("RUNITRS_LOG_DIR");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn test_start_on_dead_service_in_process_data_restarts_it() {
    let _guard = TEST_LOCK.lock().unwrap();
    clear_process_data();
    let base = std::env::temp_dir().join("runit_rs_test_restart_dead");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

    let svc_yaml = r#"version: 1
service:
  name: flaky_svc
  startup: false
process:
  command: sleep
  args: ["30"]
restart:
  policy: no
  delay: 1s
  max_retries: 0
"#;
    std::fs::write(base.join("flaky_svc.yaml"), svc_yaml).unwrap();

    unsafe {
        std::env::set_var("RUNITRS_SERVICE_DIRS", &base);
        std::env::set_var("RUNITRS_LOG_DIR", &base);
    }

    // Start once
    let res1 = start_with_name("flaky_svc".to_string()).unwrap();
    assert!(res1.status);
    let pid1 = {
        let data = PROCESS_DATA.lock().unwrap();
        data.get("flaky_svc").unwrap().id().unwrap()
    };

    // Kill the process externally so it dies while still remaining in PROCESS_DATA
    unsafe {
        libc::kill(pid1 as libc::pid_t, libc::SIGKILL);
    }
    let died = wait_until(Duration::from_secs(3), || {
        supervise_and_reap();
        let data = PROCESS_DATA.lock().unwrap();
        matches!(
            data.get("flaky_svc").map(|p| p.state()),
            Some(ServiceState::Failed(_))
        )
    });
    assert!(died, "service should be Failed in PROCESS_DATA");

    // Calling start_with_name again MUST actually start a new process (fixing Audit #4!)
    let res2 = start_with_name("flaky_svc".to_string()).unwrap();
    assert!(res2.status);
    let pid2 = {
        let data = PROCESS_DATA.lock().unwrap();
        data.get("flaky_svc").unwrap().id().expect("expected new PID")
    };
    assert_ne!(pid1, pid2);

    // Calling start_with_name while actually running should return an error
    let res3 = start_with_name("flaky_svc".to_string());
    assert!(res3.is_err(), "starting an already-running service should error");

    clear_process_data();
    unsafe {
        std::env::remove_var("RUNITRS_SERVICE_DIRS");
        std::env::remove_var("RUNITRS_LOG_DIR");
    }
    let _ = std::fs::remove_dir_all(&base);
}
