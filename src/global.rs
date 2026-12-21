use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use crate::process::manager::ProcessManager;

pub static PROCESS_DATA: LazyLock<Mutex<HashMap<String, ProcessManager>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
pub static PROCESS_STACK : Vec<ProcessManager> = Vec::new();

#[cfg(debug_assertions)]
pub const SERVICE_PATH: &str = "./services";

#[cfg(not(debug_assertions))]
pub const SERVICE_PATH: &str = "/etc/runitrs/services";

#[cfg(debug_assertions)]
pub const LOG_PATH: &str = "./log";

#[cfg(not(debug_assertions))]
pub const LOG_PATH: &str = "/var/log/runitrs";

pub const SOCKET_PATH: &str = "/dev/shm/runitrs.sock";