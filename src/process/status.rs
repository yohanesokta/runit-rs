use std::fs;
use std::time::Duration;

use crate::{
    global::{PROCESS_DATA, SERVICE_PATH},
    process::manager::ServiceState,
    r#struct::sock::SocketReturn,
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

pub fn status(processname: String) -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    match data.get_mut(&processname) {
        Some(process) => {
            let st = process.status();
            let cfg = process.config();

            let (bullet, state_colored, is_active) = match st.state {
                ServiceState::Running { .. } => (
                    "\x1b[1;32m●\x1b[0m",
                    format!("\x1b[1;32m{}\x1b[0m", st.state),
                    true,
                ),
                ServiceState::Failed(_) => (
                    "\x1b[1;31m×\x1b[0m",
                    format!("\x1b[1;31m{}\x1b[0m", st.state),
                    false,
                ),
                ServiceState::Restarting { .. } => (
                    "\x1b[1;33m●\x1b[0m",
                    format!("\x1b[1;33m{}\x1b[0m", st.state),
                    false,
                ),
                _ => (
                    "\x1b[2m○\x1b[0m",
                    format!("\x1b[2m{}\x1b[0m", st.state),
                    false,
                ),
            };

            let loaded_state = if cfg.service.enabled {
                "\x1b[32menabled\x1b[0m"
            } else {
                "\x1b[2mdisabled\x1b[0m"
            };
            let service_file = format!("{}/{}.yaml", SERVICE_PATH, st.name);

            let active_line = match st.uptime {
                Some(u) => format!("{} \x1b[2m(uptime: {})\x1b[0m", state_colored, format_uptime(u)),
                None => state_colored,
            };

            let raw_log_path = process.log_path();
            let resolved_log_path = fs::canonicalize(&raw_log_path)
                .unwrap_or(raw_log_path)
                .to_string_lossy()
                .to_string();

            let mut lines = vec![
                format!("{} \x1b[1m{}.service\x1b[0m", bullet, st.name),
                format!("     Loaded: {} \x1b[2m({})\x1b[0m", loaded_state, service_file),
                format!("     Active: {}", active_line),
            ];

            if let Some(pid) = st.pid {
                lines.push(format!("   Main PID: {} ({})", pid, cfg.process.command));
            }

            let cmd_str = if cfg.process.args.is_empty() {
                cfg.process.command.clone()
            } else {
                format!("{} {}", cfg.process.command, cfg.process.args.join(" "))
            };

            lines.push(format!("    Retries: {}", st.retries));
            lines.push(format!(
                "    Restart: {} (delay: {}, max_retries: {})",
                cfg.restart.policy, cfg.restart.delay, cfg.restart.max_retries
            ));
            lines.push(format!("    Command: {}", cmd_str));

            if !cfg.process.working_directory.trim().is_empty() {
                lines.push(format!("    WorkDir: {}", cfg.process.working_directory));
            }

            lines.push(format!("        Log: {}", resolved_log_path));

            let message = lines.join("\n");
            println!("Process {} status: {}", processname, st.state);

            Ok(SocketReturn {
                status: is_active,
                message,
                log_path: Some(resolved_log_path),
            })
        }
        None => {
            let message = format!(
                "\x1b[2m○\x1b[0m \x1b[1m{}.service\x1b[0m\n     Loaded: \x1b[31mnot-found\x1b[0m\n     Active: \x1b[2minactive (dead)\x1b[0m",
                processname
            );
            println!("Process {} not found", processname);
            Ok(SocketReturn {
                status: false,
                message,
                log_path: None,
            })
        }
    }
}