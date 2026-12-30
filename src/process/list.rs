use std::collections::{BTreeSet, HashMap};

use crate::{
    global::PROCESS_DATA,
    process::{loader::load_all_configs, manager::ServiceState, status::format_uptime},
    r#struct::sock::SocketReturn,
};

struct Row {
    service_plain: String,
    service_colored: String,
    pid: String,
    status_plain: String,
    status_colored: String,
    uptime: String,
    retries: String,
    command: String,
}

fn truncate(s: &str, max_len: usize) -> String {
    if s.chars().count() <= max_len {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_len.saturating_sub(3)).collect();
        out.push_str("...");
        out
    }
}

fn sanitize_single_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn format_cmd(command: &str, args: &[String]) -> String {
    let raw = if args.is_empty() {
        command.to_string()
    } else {
        format!("{} {}", command, args.join(" "))
    };
    let clean = sanitize_single_line(&raw);
    truncate(&clean, 40)
}

fn colorize_service_name(name: &str, state: &ServiceState) -> String {
    match state {
        ServiceState::Running { .. } | ServiceState::ActiveExited => {
            format!("\x1b[1;32m{}\x1b[0m", name)
        }
        ServiceState::Failed(_) => format!("\x1b[1;31m{}\x1b[0m", name),
        ServiceState::Restarting { .. } => format!("\x1b[1;33m{}\x1b[0m", name),
        ServiceState::Inactive | ServiceState::Stopped => name.to_string(),
    }
}

pub fn list_processes() -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let yaml_configs: HashMap<String, _> = load_all_configs()
        .into_iter()
        .map(|c| (c.service.name.clone(), c))
        .collect();

    let data = PROCESS_DATA.lock().unwrap();
    let mut names: BTreeSet<String> = data.keys().cloned().collect();
    names.extend(yaml_configs.keys().cloned());

    let mut rows = Vec::with_capacity(names.len());
    for name in names {
        if let Some(process) = data.get(&name) {
            let st = process.status();
            let cfg = process.config();

            let pid = st
                .pid
                .map(|p| p.to_string())
                .unwrap_or_else(|| "-".to_string());

            let (status_plain, color) = match &st.state {
                ServiceState::Running { .. } => ("active (running)".to_string(), "\x1b[1;32m"),
                ServiceState::ActiveExited => ("active (exited)".to_string(), "\x1b[1;32m"),
                ServiceState::Restarting { attempt } => {
                    (format!("restarting (#{attempt})"), "\x1b[1;33m")
                }
                ServiceState::Stopped => ("stopped".to_string(), "\x1b[2m"),
                ServiceState::Inactive => ("inactive".to_string(), "\x1b[2m"),
                ServiceState::Failed(why) => (
                    truncate(&sanitize_single_line(&format!("failed ({why})")), 28),
                    "\x1b[1;31m",
                ),
            };

            let service_colored = colorize_service_name(&st.name, &st.state);

            rows.push(Row {
                service_plain: st.name,
                service_colored,
                pid,
                status_colored: format!("{}{}\x1b[0m", color, status_plain),
                status_plain,
                uptime: st
                    .uptime
                    .map(format_uptime)
                    .unwrap_or_else(|| "-".to_string()),
                retries: st.retries.to_string(),
                command: format_cmd(&cfg.process.command, &cfg.process.args),
            });
        } else if let Some(cfg) = yaml_configs.get(&name) {
            let status_plain = if cfg.is_template() {
                "template".to_string()
            } else {
                "inactive".to_string()
            };
            let service_plain = cfg.service.name.clone();
            rows.push(Row {
                service_colored: service_plain.clone(),
                service_plain,
                pid: "-".to_string(),
                status_colored: format!("\x1b[2m{}\x1b[0m", status_plain),
                status_plain,
                uptime: "-".to_string(),
                retries: "0".to_string(),
                command: format_cmd(&cfg.process.command, &cfg.process.args),
            });
        }
    }

    let w_service = rows
        .iter()
        .map(|r| r.service_plain.chars().count())
        .max()
        .unwrap_or(0)
        .max(7);
    let w_pid = rows.iter().map(|r| r.pid.len()).max().unwrap_or(0).max(3);
    let w_status = rows
        .iter()
        .map(|r| r.status_plain.chars().count())
        .max()
        .unwrap_or(0)
        .max(6);
    let w_uptime = rows.iter().map(|r| r.uptime.len()).max().unwrap_or(0).max(6);
    let w_retries = rows.iter().map(|r| r.retries.len()).max().unwrap_or(0).max(7);

    let mut lines = Vec::with_capacity(rows.len() + 1);
    lines.push(format!(
        "\x1b[1m{:<w_service$}   {:<w_pid$}   {:<w_status$}   {:<w_uptime$}   {:<w_retries$}   {}\x1b[0m",
        "SERVICE", "PID", "STATUS", "UPTIME", "RETRIES", "COMMAND"
    ));

    for r in rows {
        let service_pad = " ".repeat(w_service.saturating_sub(r.service_plain.chars().count()));
        let status_pad = " ".repeat(w_status.saturating_sub(r.status_plain.chars().count()));
        lines.push(format!(
            "{}{}   {:<w_pid$}   {}{}   {:<w_uptime$}   {:<w_retries$}   {}",
            r.service_colored,
            service_pad,
            r.pid,
            r.status_colored,
            status_pad,
            r.uptime,
            r.retries,
            r.command
        ));
    }

    Ok(SocketReturn {
        status: true,
        message: lines.join("\n"),
        log_path: None,
    })
}
