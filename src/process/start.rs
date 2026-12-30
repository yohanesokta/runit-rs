use std::collections::HashSet;
use std::{fs, path::PathBuf};

use crate::{
    global::{PROCESS_DATA, service_dirs},
    process::{
        loader::load_config_entry_by_name,
        manager::{ProcessManager, ServiceError},
    },
    r#struct::{config::Config, sock::SocketReturn},
};

pub fn start_with_name(processname: String) -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let mut visited = HashSet::new();
    start_with_name_inner(&processname, &mut visited)
}

fn start_with_name_inner(
    processname: &str,
    visited: &mut HashSet<String>,
) -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let entry = load_config_entry_by_name(processname).ok_or_else(|| {
        let msg = format!(
            "Config file for '{}' not found in {:?}",
            processname,
            service_dirs()
        );
        println!("{}", msg);
        std::io::Error::new(std::io::ErrorKind::NotFound, msg)
    })?;

    if entry.config.is_template() {
        let msg = format!(
            "'{}' is a template service; start an instance instead (e.g. {}<instance>)",
            entry.config.service.name, entry.config.service.name
        );
        return Ok(SocketReturn {
            status: false,
            message: msg,
            log_path: None,
        });
    }

    let process_name = entry.config.service.name.clone();
    if !visited.insert(process_name.clone()) {
        return Err(Box::new(ServiceError::InvalidConfig(format!(
            "circular requires dependency involving '{process_name}'"
        ))));
    }

    // Start required dependencies first if not already active.
    for req in &entry.config.service.requires {
        let already_active = {
            let mut data = PROCESS_DATA.lock().unwrap();
            data.get_mut(req).is_some_and(|p| p.is_active())
        };
        if !already_active {
            let dep_res = start_with_name_inner(req, visited)?;
            if !dep_res.status {
                return Err(Box::new(ServiceError::ExecFailed(format!(
                    "required dependency '{req}' failed to start: {}",
                    dep_res.message
                ))));
            }
        }
    }

    start_yaml_with_path(entry.config, Some(entry.path))?;

    let (pid_str, log_path_str) = {
        let data = PROCESS_DATA.lock().unwrap();
        match data.get(&process_name) {
            Some(proc) => {
                let pid = proc
                    .id()
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "-".to_string());
                let raw_log = proc.log_path();
                let resolved = fs::canonicalize(&raw_log)
                    .unwrap_or(raw_log)
                    .to_string_lossy()
                    .to_string();
                (pid, resolved)
            }
            None => ("-".to_string(), "-".to_string()),
        }
    };

    let message = format!(
        "\x1b[1;32m●\x1b[0m \x1b[1m{}.yaml\x1b[0m\n     Status: \x1b[1;32mstarted\x1b[0m\n        PID: {}\n        Log: {}",
        process_name, pid_str, log_path_str
    );

    Ok(SocketReturn {
        status: true,
        message,
        log_path: Some(log_path_str),
    })
}

pub fn start_yaml(process_data: Config) -> Result<(), Box<dyn std::error::Error>> {
    start_yaml_with_path(process_data, None)
}

pub fn start_yaml_with_path(
    process_data: Config,
    config_path: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    let process_name = process_data.service.name.to_string();

    if let Some(existing) = data.get_mut(&process_name) {
        if existing.is_active() {
            return Err(Box::new(ServiceError::AlreadyRunning(
                existing.id().unwrap_or(0),
            )));
        }
        // Existing entry is dead/stopped/failed: replace with freshly loaded config and start it.
    }

    let mut process = ProcessManager::new(process_data)?;
    if let Some(path) = config_path {
        process = process.with_config_path(path);
    }
    let start_res = process.start();
    data.insert(process_name, process);
    start_res?;
    Ok(())
}
