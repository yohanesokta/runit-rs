use std::{fs, path::Path};
use crate::{global::{PROCESS_DATA, SERVICE_PATH}, process::manager::ProcessManager, r#struct::config::{Config}};

pub fn start_with_name(processname: String) -> Result<(),Box<dyn std::error::Error>> {
    let config_path = format!("{}/{}.yaml", SERVICE_PATH, processname);
    let config_is_exist : bool = Path::new(&config_path).exists();
    if !config_is_exist {
        println!("Config file not found: {}", config_path);
        return Err(Box::new(std::io::Error::new(std::io::ErrorKind::NotFound, "Config file not found")));
    }
    let read_config = fs::read_to_string(&config_path)?;
    let process_data: Config = serde_yaml::from_str(&read_config)?;
    start_yaml(process_data)?;
    Ok(())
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