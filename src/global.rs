use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use crate::process::manager::ProcessManager;

pub static PROCESS_DATA: LazyLock<Mutex<HashMap<String, ProcessManager>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
pub static PROCESS_STACK: Vec<ProcessManager> = Vec::new();

#[cfg(debug_assertions)]
pub const SERVICE_PATH: &str = "./services";

#[cfg(not(debug_assertions))]
pub const SERVICE_PATH: &str = "/etc/runitrs/services";

#[cfg(debug_assertions)]
pub const LOG_PATH: &str = "./log";

#[cfg(not(debug_assertions))]
pub const LOG_PATH: &str = "/var/log/runitrs";

pub const SOCKET_PATH: &str = "/dev/shm/runitrs.sock";

pub fn socket_path() -> String {
    std::env::var("RUNITRS_SOCKET_PATH")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| SOCKET_PATH.to_string())
}

pub fn log_dir() -> PathBuf {
    std::env::var("RUNITRS_LOG_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(LOG_PATH))
}

/// Returns the ordered list of directories searched for service YAML files.
///
/// If `RUNITRS_SERVICE_DIRS` is set (colon-separated on Unix), those directories
/// are used. Otherwise, the primary `SERVICE_PATH` and alternative directories
/// are returned.
pub fn service_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    if let Some(env_dirs) = std::env::var_os("RUNITRS_SERVICE_DIRS") {
        if !env_dirs.is_empty() {
            for p in std::env::split_paths(&env_dirs) {
                if !p.as_os_str().is_empty() {
                    dirs.push(p);
                }
            }
        }
    }

    if dirs.is_empty() {
        dirs.push(PathBuf::from(SERVICE_PATH));

        #[cfg(debug_assertions)]
        {
            dirs.push(PathBuf::from("./services.d"));
        }

        #[cfg(not(debug_assertions))]
        {
            dirs.push(PathBuf::from("/etc/runitrs/services.d"));
            dirs.push(PathBuf::from("/usr/local/etc/runitrs/services"));
            if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
                dirs.push(PathBuf::from(xdg).join("runitrs/services"));
            } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
                dirs.push(PathBuf::from(home).join(".config/runitrs/services"));
            }
        }
    }

    let mut seen = HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}
