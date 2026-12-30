use json::object;
use crate::cli::ipc_call::socket_ipc;

pub fn execute(units: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    let mut failed = false;
    for unit in units {
        let data = object! {
            task: "restart",
            service: unit
        };
        let data_string = data.dump();
        let result = socket_ipc(data_string.as_bytes());
        match result {
            Ok(response) => {
                if response.status {
                    println!("{}", response.message);
                } else {
                    eprintln!("\x1b[1;31m×\x1b[0m {}", response.message);
                    failed = true;
                }
            }
            Err(error) => {
                eprintln!("\x1b[1;31merror:\x1b[0m {}", error);
                failed = true;
            }
        }
    }
    if failed {
        return Err("one or more services failed to restart".into());
    }
    Ok(())
}
