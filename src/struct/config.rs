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
    #[serde(default)]
    pub startup: bool,
    pub after: Vec<String>,

}

#[derive(Debug, Clone, Deserialize)]
pub struct ProcessConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub working_directory: String,
    #[serde(default)]
    pub environment: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RestartConfig {
    pub policy: String,
    pub delay: String,
    pub max_retries: u32,
}


