use serde::Deserialize;
use std::fs;
use walkdir::WalkDir;

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    pub version: u32,
    pub service: ServiceConfig,
    pub process: ProcessConfig,
    pub restart: RestartConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ServiceConfig {
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProcessConfig {
    pub command: String,
    pub args: Vec<String>,
    pub working_directory: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RestartConfig {
    pub policy: String,
    pub delay: String,
    pub max_retries: u32,
}

pub fn load_service() -> Result<(), Box<dyn std::error::Error>> {
    for entry in WalkDir::new("./services/")
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
    {
        let path = entry.path();

        if !matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("yaml" | "yml"),
        ) || path.file_stem().and_then(|e| e.to_str()) == Some("example") {
            continue;
        }

        let content = fs::read_to_string(path)?;
        let config: Config = serde_yaml::from_str(&content)?;

        println!("{:#?}", config);
    }
    Ok(())
}