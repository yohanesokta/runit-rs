use std::fs;
use walkdir::WalkDir;
use crate::{
    global::{PROCESS_DATA, SERVICE_PATH},
    process::manager::ProcessManager,
    r#struct::config::Config,
};

pub fn load_all_configs() -> Vec<Config> {
    let mut configs = Vec::new();
    for entry in WalkDir::new(SERVICE_PATH)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
    {
        let path = entry.path();
        if !matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("yaml" | "yml"),
        ) || path.file_stem().and_then(|e| e.to_str()) == Some("example")
        {
            continue;
        }

        match fs::read_to_string(path) {
            Ok(content) => match serde_yaml::from_str::<Config>(&content) {
                Ok(cfg) => configs.push(cfg),
                Err(e) => eprintln!("Failed to parse {}: {}", path.display(), e),
            },
            Err(e) => eprintln!("Failed to read {}: {}", path.display(), e),
        }
    }
    configs
}

pub fn load_config_by_name(name: &str) -> Option<Config> {
    load_all_configs()
        .into_iter()
        .find(|c| c.service.name == name)
}

pub fn load_service() -> Result<(), Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    for config in load_all_configs() {
        if config.service.startup && !data.contains_key(&config.service.name) {
            let name = config.service.name.clone();
            match ProcessManager::new(config) {
                Ok(mut process) => {
                    if let Err(e) = process.start() {
                        eprintln!("Failed to start startup service '{}': {}", name, e);
                    } else {
                        println!("Started startup service: {}", name);
                    }
                    data.insert(name, process);
                }
                Err(e) => {
                    eprintln!("Failed to initialize service '{}': {}", name, e);
                }
            }
        }
    }
    Ok(())
}
