use crate::{
    global::PROCESS_DATA,
    process::{manager::ServiceState, status::format_uptime},
    r#struct::sock::SocketReturn,
};

struct Row {
    service: String,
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

pub fn list_processes() -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let data = PROCESS_DATA.lock().unwrap();
    let mut names: Vec<String> = data.keys().cloned().collect();
    names.sort();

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
                ServiceState::Restarting { attempt } => {
                    (format!("restarting (#{attempt})"), "\x1b[1;33m")
                }
                ServiceState::Stopped => ("stopped".to_string(), "\x1b[2m"),
                ServiceState::Inactive => ("inactive".to_string(), "\x1b[2m"),
                ServiceState::Failed(why) => (truncate(&format!("failed ({why})"), 28), "\x1b[1;31m"),
            };
            let status_colored = format!("{}{}\x1b[0m", color, status_plain);

            let uptime = st
                .uptime
                .map(format_uptime)
                .unwrap_or_else(|| "-".to_string());

            let cmd_raw = if cfg.process.args.is_empty() {
                cfg.process.command.clone()
            } else {
                format!("{} {}", cfg.process.command, cfg.process.args.join(" "))
            };
            let command = truncate(&cmd_raw, 40);

            rows.push(Row {
                service: st.name,
                pid,
                status_plain,
                status_colored,
                uptime,
                retries: st.retries.to_string(),
                command,
            });
        }
    }

    let w_service = rows.iter().map(|r| r.service.len()).max().unwrap_or(0).max(7);
    let w_pid = rows.iter().map(|r| r.pid.len()).max().unwrap_or(0).max(3);
    let w_status = rows.iter().map(|r| r.status_plain.len()).max().unwrap_or(0).max(6);
    let w_uptime = rows.iter().map(|r| r.uptime.len()).max().unwrap_or(0).max(6);
    let w_retries = rows.iter().map(|r| r.retries.len()).max().unwrap_or(0).max(7);

    let mut lines = Vec::with_capacity(rows.len() + 1);
    lines.push(format!(
        "\x1b[1m{:<w_service$}   {:<w_pid$}   {:<w_status$}   {:<w_uptime$}   {:<w_retries$}   {}\x1b[0m",
        "SERVICE", "PID", "STATUS", "UPTIME", "RETRIES", "COMMAND"
    ));

    for r in rows {
        let status_pad = " ".repeat(w_status.saturating_sub(r.status_plain.len()));
        lines.push(format!(
            "{:<w_service$}   {:<w_pid$}   {}{}   {:<w_uptime$}   {:<w_retries$}   {}",
            r.service, r.pid, r.status_colored, status_pad, r.uptime, r.retries, r.command
        ));
    }

    Ok(SocketReturn {
        status: true,
        message: lines.join("\n"),
        log_path: None,
    })
}
