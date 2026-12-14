use json::object;
use crate::cli::ipc_call::socket_ipc;

pub fn execute(units: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    for unit in units {
            let data = object! {
                task : "stop",
                service : unit
            };
            let data_string = data.dump();
            let result =  socket_ipc(data_string.as_bytes());
            match result {
                Ok(response) => {
                    println!("{}", response.message);
                }
                Err(error) => {
                    eprintln!("\x1b[1;31merror:\x1b[0m {}", error);
                }
            }
        }
    Ok(())
}