use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::{
    global::{LOG_PATH, PROCESS_DATA, SERVICE_PATH},
    process::{
        loader::load_config_entry_by_name,
        manager::{ServiceState, sanitize_log_name},
    },
    r#struct::{
        config::{Config, ServiceType},
        sock::SocketReturn,
    },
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
    config_path: Option<&Path>,
    state: &ServiceState,
    pid: Option<u32>,
    uptime: Option<Duration>,
    retries: u32,
    log_path: &str,
) -> (bool, String) {
    let (bullet, name_colored, state_colored, is_active) = match state {
        ServiceState::Running { .. } | ServiceState::ActiveExited => (
            "\x1b[1;32m●\x1b[0m",
            format!("\x1b[1;32m{}.yaml\x1b[0m", name),
            format!("\x1b[1;32m{}\x1b[0m", state),
            true,
        ),
        ServiceState::Failed(_) => (
            "\x1b[1;31m×\x1b[0m",
            format!("\x1b[1;31m{}.yaml\x1b[0m", name),
            format!("\x1b[1;31m{}\x1b[0m", state),
            false,
        ),
        ServiceState::Restarting { .. } => (
            "\x1b[1;33m●\x1b[0m",
            format!("\x1b[1;33m{}.yaml\x1b[0m", name),
            format!("\x1b[1;33m{}\x1b[0m", state),
            false,
        ),
        _ => (
            "\x1b[2m○\x1b[0m",
            format!("{}.yaml", name),
            format!("\x1b[2m{}\x1b[0m", state),
            false,
        ),
    };

    let loaded_state = if cfg.is_template() {
        "\x1b[2mtemplate\x1b[0m"
    } else if cfg.service.startup {
        "\x1b[32mstartup\x1b[0m"
    } else {
        "\x1b[2mmanual\x1b[0m"
    };
    let service_file = config_path
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| format!("{}/{}.yaml", SERVICE_PATH, name));

    let active_line = match uptime {
        Some(u) => format!("{} \x1b[2m(uptime: {})\x1b[0m", state_colored, format_uptime(u)),
        None => state_colored,
    };

    let mut lines = vec![
        format!("{} {}", bullet, name_colored),
        format!("     Loaded: {} \x1b[2m({})\x1b[0m", loaded_state, service_file),
        format!("     Active: {}", active_line),
    ];

    if cfg.service.service_type != ServiceType::Simple {
        let type_str = match cfg.service.service_type {
            ServiceType::Simple => "simple",
            ServiceType::Oneshot => "oneshot",
            ServiceType::Forking => "forking",
        };
        lines.push(format!("       Type: {}", type_str));
    }

    if let Some(pid) = pid {
        lines.push(format!("   Main PID: {} ({})", pid, cfg.process.command));
    }

    if let Some(pid_file) = &cfg.service.pid_file {
        lines.push(format!("    PIDFile: {}", pid_file));
    }

    let raw_cmd = if cfg.process.args.is_empty() {
        cfg.process.command.clone()
    } else {
        format!("{} {}", cfg.process.command, cfg.process.args.join(" "))
    };
    let cmd_str = raw_cmd.split_whitespace().collect::<Vec<_>>().join(" ");

    lines.push(format!("    Retries: {}", retries));
    lines.push(format!(
        "    Restart: {} (delay: {}, max_retries: {})",
        cfg.restart.policy, cfg.restart.delay, cfg.restart.max_retries
    ));
    lines.push(format!("    Command: {}", cmd_str));

    if !cfg.process.working_directory.trim().is_empty() {
        lines.push(format!("    WorkDir: {}", cfg.process.working_directory));
    }

    if let Some(user) = &cfg.process.user {
        lines.push(format!("       User: {}", user));
    }

    if let Some(group) = &cfg.process.group {
        lines.push(format!("      Group: {}", group));
    }

    if !cfg.process.environment.is_empty() {
        lines.push(format!("        Env: {}", cfg.process.environment.join(", ")));
    }

    if !cfg.process.environment_file.is_empty() {
        lines.push(format!(
            "    EnvFile: {}",
            cfg.process.environment_file.join(", ")
        ));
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

        let cfg_path = process.config_path().cloned();

        let (is_active, message) = build_status_message(
            &st.name,
            cfg,
            cfg_path.as_deref(),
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

    if let Some(entry) = load_config_entry_by_name(&processname) {
        let cfg = &entry.config;
        let safe = sanitize_log_name(&cfg.service.name);
        let raw_log_path = PathBuf::from(LOG_PATH).join(format!("process_{safe}.log"));
        let resolved_log_path = resolve_log_path(raw_log_path);
        let state = ServiceState::Inactive;
        let (is_active, message) = build_status_message(
            &cfg.service.name,
            cfg,
            Some(entry.path.as_path()),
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
