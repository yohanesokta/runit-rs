use std::fs;

use crate::{
    global::PROCESS_DATA,
    process::{loader::load_config_entry_by_name, start::start_with_name},
    r#struct::sock::SocketReturn,
};

pub fn restart_process(processname: String) -> Result<SocketReturn, Box<dyn std::error::Error>> {
    // Stop existing process if present in PROCESS_DATA.
    let had_entry = {
        let mut data = PROCESS_DATA.lock().unwrap();
        if let Some(process) = data.get_mut(&processname) {
            process.stop()?;
            true
        } else {
            false
        }
    };

    // Prefer reloading latest config from disk when available.
    if load_config_entry_by_name(&processname).is_some() {
        let res = start_with_name(processname.clone())?;
        if res.status {
            let pid_str = {
                let data = PROCESS_DATA.lock().unwrap();
                data.get(&processname)
                    .and_then(|p| p.id())
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "-".to_string())
            };
            let log_path_str = res.log_path.clone().unwrap_or_else(|| "-".to_string());
            let message = format!(
                "\x1b[1;32m●\x1b[0m \x1b[1m{}.yaml\x1b[0m\n     Status: \x1b[1;32mrestarted\x1b[0m\n        PID: {}\n        Log: {}",
                processname, pid_str, log_path_str
            );
            return Ok(SocketReturn {
                status: true,
                message,
                log_path: res.log_path,
            });
        }
        return Ok(res);
    }

    if had_entry {
        let mut data = PROCESS_DATA.lock().unwrap();
        if let Some(process) = data.get_mut(&processname) {
            process.start()?;
            let pid_str = process
                .id()
                .map(|p| p.to_string())
                .unwrap_or_else(|| "-".to_string());
            let raw_log = process.log_path();
            let resolved_log = fs::canonicalize(&raw_log)
                .unwrap_or(raw_log)
                .to_string_lossy()
                .to_string();
            let message = format!(
                "\x1b[1;32m●\x1b[0m \x1b[1m{}.yaml\x1b[0m\n     Status: \x1b[1;32mrestarted\x1b[0m\n        PID: {}\n        Log: {}",
                processname, pid_str, resolved_log
            );
            return Ok(SocketReturn {
                status: true,
                message,
                log_path: Some(resolved_log),
            });
        }
    }

    start_with_name(processname)
}
