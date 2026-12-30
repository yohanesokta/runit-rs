use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

use crate::{
    global::{PROCESS_DATA, service_dirs},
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

/// If a YAML defines a template (`service.name` ends with `@`, e.g. `postgresql@`)
/// but is loaded via a concrete filename/symlink like `postgresql@17-main.yaml`,
/// instantiate it automatically with instance `17-main`.
fn maybe_instantiate_from_filename(path: &Path, cfg: Config) -> Config {
    if !cfg.is_template() {
        return cfg;
    }
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return cfg;
    };
    if let Some(instance) = stem.strip_prefix(&cfg.service.name) {
        if !instance.is_empty() {
            return cfg.instantiate(instance);
        }
    }
    cfg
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
                    Ok(raw_cfg) => {
                        let cfg = maybe_instantiate_from_filename(path, raw_cfg);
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
    let normalized = name
        .strip_suffix(".yaml")
        .or_else(|| name.strip_suffix(".yml"))
        .unwrap_or(name);

    // 1. Exact match by service.name
    if let Some(found) = entries
        .iter()
        .find(|e| e.config.service.name == name || e.config.service.name == normalized)
    {
        return Some(found.clone());
    }

    // 2. Match by relative path without extension (e.g. web/nginx)
    let dirs = service_dirs();
    if let Some(found) = entries.iter().find(|e| {
        dirs.iter().any(|dir| {
            if let Ok(rel) = e.path.strip_prefix(dir) {
                let rel_no_ext = rel.with_extension("");
                rel_no_ext.to_string_lossy() == normalized
            } else {
                false
            }
        })
    }) {
        return Some(found.clone());
    }

    // 3. Template instantiation fallback: `<prefix>@<instance>` -> find template `<prefix>@`
    if let Some((prefix, instance)) = normalized.split_once('@') {
        if !prefix.is_empty() && !instance.is_empty() {
            let template_name = format!("{prefix}@");
            if let Some(template) = entries
                .iter()
                .find(|e| e.config.service.name == template_name)
            {
                return Some(LoadedConfig {
                    path: template.path.clone(),
                    config: template.config.instantiate(instance),
                });
            }
        }
    }

    None
}

pub fn load_config_by_name(name: &str) -> Option<Config> {
    load_config_entry_by_name(name).map(|e| e.config)
}

pub fn load_service() -> Result<(), Box<dyn std::error::Error>> {
    let all_entries = load_all_config_entries();
    let all_by_name: HashMap<String, LoadedConfig> = all_entries
        .iter()
        .map(|e| (e.config.service.name.clone(), e.clone()))
        .collect();

    // Select only services with startup: true (and never raw templates ending with '@').
    // Also pull in transitive `requires` dependencies.
    let mut plan: HashMap<String, LoadedConfig> = HashMap::new();
    let mut queue: Vec<LoadedConfig> = all_entries
        .into_iter()
        .filter(|e| e.config.service.startup && !e.config.is_template())
        .collect();

    while let Some(entry) = queue.pop() {
        let name = entry.config.service.name.clone();
        if plan.contains_key(&name) {
            continue;
        }
        let reqs = entry.config.service.requires.clone();
        plan.insert(name, entry);

        for req in reqs {
            if !plan.contains_key(&req) {
                if let Some(dep) = all_by_name
                    .get(&req)
                    .cloned()
                    .or_else(|| load_config_entry_by_name(&req))
                {
                    if !dep.config.is_template() {
                        queue.push(dep);
                    }
                }
            }
        }
    }

    let planned_names: HashSet<String> = plan.keys().cloned().collect();
    let mut pending: Vec<LoadedConfig> = plan.into_values().collect();
    pending.sort_by(|a, b| a.config.service.name.cmp(&b.config.service.name));

    let mut data = PROCESS_DATA.lock().unwrap();
    let mut started: HashSet<String> = data.keys().cloned().collect();
    let mut failed: HashSet<String> = HashSet::new();

    while !pending.is_empty() {
        let (ready, waiting): (Vec<_>, Vec<_>) = pending.into_iter().partition(|e| {
            // `requires`: dependency must have been started and not failed.
            let reqs_ok = e
                .config
                .service
                .requires
                .iter()
                .all(|r| started.contains(r) && !failed.contains(r));

            // `after`: only wait for dependencies that are actually part of this boot plan.
            let after_ok = e.config.service.after.iter().all(|a| {
                if !planned_names.contains(a) {
                    true
                } else {
                    started.contains(a) || failed.contains(a)
                }
            });

            reqs_ok && after_ok
        });

        if ready.is_empty() {
            for e in &waiting {
                eprintln!(
                    "[\x1b[1;31mFAIL\x1b[0m] Cannot start '{}' (unmet dependencies: after=[{}], requires=[{}])",
                    e.config.service.name,
                    e.config.service.after.join(", "),
                    e.config.service.requires.join(", ")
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
                        started.insert(name.clone());
                    }
                    data.insert(name, process);
                }
                Err(e) => {
                    eprintln!(
                        "[\x1b[1;31mFAIL\x1b[0m] Failed to initialize {}: {}",
                        name, e
                    );
                    failed.insert(name);
                }
            }
        }
    }
    Ok(())
}
