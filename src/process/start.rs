use std::{fs, path::PathBuf};
use crate::{
    global::{service_dirs, PROCESS_DATA},
    process::{loader::load_config_entry_by_name, manager::ProcessManager},
    r#struct::{config::Config, sock::SocketReturn},
};

pub fn start_with_name(processname: String) -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let entry = load_config_entry_by_name(&processname).ok_or_else(|| {
        let msg = format!(
            "Config file for '{}' not found in {:?}",
            processname,
            service_dirs()
        );
        println!("{}", msg);
        std::io::Error::new(std::io::ErrorKind::NotFound, msg)
    })?;

    let process_name = entry.config.service.name.clone();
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
    if !data.contains_key(&process_name) {
        let mut process = ProcessManager::new(process_data)?;
        if let Some(path) = config_path {
            process = process.with_config_path(path);
        }
        process.start()?;
        data.insert(process_name, process);
    }
    Ok(())
}