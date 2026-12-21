use std::sync::Mutex;
use std::time::{Duration, Instant};
use std::thread::sleep;

static TEST_LOCK: Mutex<()> = Mutex::new(());

use clap::Parser;
use runit_rs::cli::{Cli, Commands};
use runit_rs::cli::Commands::List;
use runit_rs::global::PROCESS_DATA;
use runit_rs::process::manager::{ProcessManager, ServiceState};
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
