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

use std::collections::HashSet;

pub fn load_service() -> Result<(), Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    let mut pending = load_all_configs();
    let mut failed = HashSet::new();

    while !pending.is_empty() {
        let (ready, waiting): (Vec<_>, Vec<_>) = pending.into_iter().partition(|c| {
            c.service
                .after
                .iter()
                .all(|a| data.contains_key(a) && !failed.contains(a))
        });

        if ready.is_empty() {
            for c in &waiting {
                eprintln!(
                    "Cannot start '{}', unmet dependencies in: {:?}",
                    c.service.name, c.service.after
                );
            }
            break;
        }

        pending = waiting;

        for config in ready {
            let name = config.service.name.clone();
            println!("\n############ \nStarting : {}", name);

            match ProcessManager::new(config) {
                Ok(mut process) => {
                    if let Err(e) = process.start() {
                        eprintln!("Failed to start startup service '{}': {}", name, e);
                        failed.insert(name.clone());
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
