use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;
use crate::{
    global::{service_dirs, PROCESS_DATA},
    process::manager::ProcessManager,
    r#struct::config::Config,
};

#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub path: PathBuf,
    pub config: Config,
}

fn is_yaml_service_file(path: &Path) -> bool {
    let is_yaml = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"));

    is_yaml && path.file_stem().and_then(|e| e.to_str()) != Some("example")
}

pub fn load_all_config_entries() -> Vec<LoadedConfig> {
    let mut entries = Vec::new();
    let mut seen_names = HashSet::new();

    for dir in service_dirs() {
        for entry in WalkDir::new(&dir)
            .follow_links(true)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
        {
            let path = entry.path();
            if !is_yaml_service_file(path) {
                continue;
            }

            match fs::read_to_string(path) {
                Ok(content) => match serde_yaml::from_str::<Config>(&content) {
                    Ok(cfg) => {
                        if !seen_names.insert(cfg.service.name.clone()) {
                            eprintln!(
                                "Duplicate service '{}' in {}, ignoring",
                                cfg.service.name,
                                path.display()
                            );
                            continue;
                        }
                        entries.push(LoadedConfig {
                            path: path.to_path_buf(),
                            config: cfg,
                        });
                    }
                    Err(e) => eprintln!("Failed to parse {}: {}", path.display(), e),
                },
                Err(e) => eprintln!("Failed to read {}: {}", path.display(), e),
            }
        }
    }

    entries
}

pub fn load_all_configs() -> Vec<Config> {
    load_all_config_entries()
        .into_iter()
        .map(|e| e.config)
        .collect()
}

pub fn load_config_entry_by_name(name: &str) -> Option<LoadedConfig> {
    let entries = load_all_config_entries();
    if let Some(found) = entries.iter().find(|e| e.config.service.name == name) {
        return Some(found.clone());
    }

    let normalized = name
        .strip_suffix(".yaml")
        .or_else(|| name.strip_suffix(".yml"))
        .unwrap_or(name);

    let dirs = service_dirs();
    entries.into_iter().find(|e| {
        dirs.iter().any(|dir| {
            if let Ok(rel) = e.path.strip_prefix(dir) {
                let rel_no_ext = rel.with_extension("");
                rel_no_ext.to_string_lossy() == normalized
            } else {
                false
            }
        })
    })
}

pub fn load_config_by_name(name: &str) -> Option<Config> {
    load_config_entry_by_name(name).map(|e| e.config)
}

pub fn load_service() -> Result<(), Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    let mut pending = load_all_config_entries();
    let mut failed = HashSet::new();

    while !pending.is_empty() {
        let (ready, waiting): (Vec<_>, Vec<_>) = pending.into_iter().partition(|e| {
            e.config
                .service
                .after
                .iter()
                .all(|a| data.contains_key(a) && !failed.contains(a))
        });

        if ready.is_empty() {
            for e in &waiting {
                eprintln!(
                    "[\x1b[1;31mFAIL\x1b[0m] Cannot start '{}' (unmet dependencies: {})",
                    e.config.service.name,
                    e.config.service.after.join(", ")
                );
            }
            break;
        }

        pending = waiting;

        for entry in ready {
            let name = entry.config.service.name.clone();

            match ProcessManager::new(entry.config) {
                Ok(process) => {
                    let mut process = process.with_config_path(entry.path);
                    if let Err(e) = process.start() {
                        eprintln!("[\x1b[1;31mFAIL\x1b[0m] Failed to start {}: {}", name, e);
                        failed.insert(name.clone());
                    } else {
                        println!("[\x1b[1;32mOK\x1b[0m]   Started {}", name);
                    }
                    data.insert(name, process);
                }
                Err(e) => {
                    eprintln!("[\x1b[1;31mFAIL\x1b[0m] Failed to initialize {}: {}", name, e);
                    failed.insert(name);
                }
            }
        }
    }
    Ok(())
}
