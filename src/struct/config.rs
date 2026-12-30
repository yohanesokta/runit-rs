use serde::{Deserialize, Deserializer};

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
    #[serde(default)]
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
    #[serde(default, deserialize_with = "deserialize_opt_string_or_int")]
    pub user: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_int")]
    pub group: Option<String>,
}

fn deserialize_opt_string_or_int<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StringOrInt {
        Str(String),
        Int(u64),
    }

    match Option::<StringOrInt>::deserialize(deserializer)? {
        None => Ok(None),
        Some(StringOrInt::Str(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        Some(StringOrInt::Int(n)) => Ok(Some(n.to_string())),
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RestartConfig {
    pub policy: String,
    pub delay: String,
    pub max_retries: u32,
}


