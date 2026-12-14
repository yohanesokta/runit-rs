use std::{fs, path::Path};
use crate::{global::{PROCESS_DATA, SERVICE_PATH}, process::manager::ProcessManager, r#struct::{config::Config, sock::SocketReturn}};

pub fn start_with_name(processname: String) -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let config_path = format!("{}/{}.yaml", SERVICE_PATH, processname);
    let config_is_exist : bool = Path::new(&config_path).exists();
    if !config_is_exist {
        println!("Config file not found: {}", config_path);
        return Err(Box::new(std::io::Error::new(std::io::ErrorKind::NotFound, format!("Config file not found: {}", config_path))));
    }
    let read_config = fs::read_to_string(&config_path)?;
    let process_data: Config = serde_yaml::from_str(&read_config)?;
    let process_name = process_data.service.name.clone();
    start_yaml(process_data)?;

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
        "\x1b[1;32m●\x1b[0m \x1b[1m{}.service\x1b[0m\n     Status: \x1b[1;32mstarted\x1b[0m\n        PID: {}\n        Log: {}",
        processname, pid_str, log_path_str
    );

    Ok(SocketReturn {
        status: true,
        message,
        log_path: Some(log_path_str),
    })
}

pub fn start_yaml(process_data: Config ) -> Result<(),Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    let process_name = process_data.service.name.to_string();
    if !data.contains_key(&process_name) {
        let mut process = ProcessManager::new(process_data)?;
        process.start()?;
        data.insert(process_name, process);    
    }
    Ok(())
}