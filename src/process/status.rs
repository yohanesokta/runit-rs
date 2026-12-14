use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use crate::{
    global::{LOG_PATH, PROCESS_DATA, SERVICE_PATH},
    process::{loader::load_config_by_name, manager::ServiceState},
    r#struct::{config::Config, sock::SocketReturn},
};

pub(crate) fn format_uptime(d: Duration) -> String {
    let secs = d.as_secs();
    let hours = secs / 3600;
    let mins = (secs % 3600) / 60;
    let rem_secs = secs % 60;

    if hours > 0 {
        format!("{}h {}m {}s", hours, mins, rem_secs)
    } else if mins > 0 {
        format!("{}m {}s", mins, rem_secs)
    } else {
        format!("{}s", rem_secs)
    }
}

fn resolve_log_path(raw: PathBuf) -> String {
    if let Ok(canon) = fs::canonicalize(&raw) {
        return canon.to_string_lossy().to_string();
    }
    if raw.is_relative() {
        if let Ok(cwd) = env::current_dir() {
            return cwd.join(&raw).to_string_lossy().to_string();
        }
    }
    raw.to_string_lossy().to_string()
}

fn build_status_message(
    name: &str,
    cfg: &Config,
    state: &ServiceState,
    pid: Option<u32>,
    uptime: Option<Duration>,
    retries: u32,
    log_path: &str,
) -> (bool, String) {
    let (bullet, state_colored, is_active) = match state {
        ServiceState::Running { .. } => (
            "\x1b[1;32m●\x1b[0m",
            format!("\x1b[1;32m{}\x1b[0m", state),
            true,
        ),
        ServiceState::Failed(_) => (
            "\x1b[1;31m×\x1b[0m",
            format!("\x1b[1;31m{}\x1b[0m", state),
            false,
        ),
        ServiceState::Restarting { .. } => (
            "\x1b[1;33m●\x1b[0m",
            format!("\x1b[1;33m{}\x1b[0m", state),
            false,
        ),
        _ => (
            "\x1b[2m○\x1b[0m",
            format!("\x1b[2m{}\x1b[0m", state),
            false,
        ),
    };

    let loaded_state = if cfg.service.startup {
        "\x1b[32mstartup\x1b[0m"
    } else {
        "\x1b[2mmanual\x1b[0m"
    };
    let service_file = format!("{}/{}.yaml", SERVICE_PATH, name);

    let active_line = match uptime {
        Some(u) => format!("{} \x1b[2m(uptime: {})\x1b[0m", state_colored, format_uptime(u)),
        None => state_colored,
    };

    let mut lines = vec![
        format!("{} \x1b[1m{}.yaml\x1b[0m", bullet, name),
        format!("     Loaded: {} \x1b[2m({})\x1b[0m", loaded_state, service_file),
        format!("     Active: {}", active_line),
    ];

    if let Some(pid) = pid {
        lines.push(format!("   Main PID: {} ({})", pid, cfg.process.command));
    }

    let cmd_str = if cfg.process.args.is_empty() {
        cfg.process.command.clone()
    } else {
        format!("{} {}", cfg.process.command, cfg.process.args.join(" "))
    };

    lines.push(format!("    Retries: {}", retries));
    lines.push(format!(
        "    Restart: {} (delay: {}, max_retries: {})",
        cfg.restart.policy, cfg.restart.delay, cfg.restart.max_retries
    ));
    lines.push(format!("    Command: {}", cmd_str));

    if !cfg.process.working_directory.trim().is_empty() {
        lines.push(format!("    WorkDir: {}", cfg.process.working_directory));
    }

    if !cfg.process.environment.is_empty() {
        lines.push(format!("        Env: {}", cfg.process.environment.join(", ")));
    }

    lines.push(format!("        Log: {}", log_path));

    (is_active, lines.join("\n"))
}

pub fn status(processname: String) -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    if let Some(process) = data.get_mut(&processname) {
        let st = process.status();
        let cfg = process.config();
        let resolved_log_path = resolve_log_path(process.log_path());

        let (is_active, message) = build_status_message(
            &st.name,
            cfg,
            &st.state,
            st.pid,
            st.uptime,
            st.retries,
            &resolved_log_path,
        );
        println!("Process {} status: {}", processname, st.state);

        return Ok(SocketReturn {
            status: is_active,
            message,
            log_path: Some(resolved_log_path),
        });
    }
    drop(data);

    if let Some(cfg) = load_config_by_name(&processname) {
        let raw_log_path = PathBuf::from(format!("{}/process_{}.log", LOG_PATH, cfg.service.name));
        let resolved_log_path = resolve_log_path(raw_log_path);
        let state = ServiceState::Inactive;
        let (is_active, message) = build_status_message(
            &cfg.service.name,
            &cfg,
            &state,
            None,
            None,
            0,
            &resolved_log_path,
        );
        println!("Process {} status: {}", processname, state);

        return Ok(SocketReturn {
            status: is_active,
            message,
            log_path: Some(resolved_log_path),
        });
    }

    let message = format!(
        "\x1b[2m○\x1b[0m \x1b[1m{}.yaml\x1b[0m\n     Loaded: \x1b[31mnot-found\x1b[0m\n     Active: \x1b[2minactive (dead)\x1b[0m",
        processname
    );
    println!("Process {} not found", processname);
    Ok(SocketReturn {
        status: false,
        message,
        log_path: None,
    })
}
