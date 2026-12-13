use serde::Deserialize;

// implementasi struct untuk yaml serialize dari services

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

