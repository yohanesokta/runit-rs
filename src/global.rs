use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use crate::process::manager::ProcessManager;
pub static PROCESS_DATA: LazyLock<Mutex<HashMap<String, ProcessManager>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));