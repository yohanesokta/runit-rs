 use json::object;
use crate::cli::ipc_call::socket_ipc;

pub fn execute() -> Result<(), Box<dyn std::error::Error>> {
    let data = object! {
        task: "list",
        service: ""
    };
    let data_string = data.dump();
    match socket_ipc(data_string.as_bytes()) {
        Ok(response) => {
            println!("{}", response.message);
        }
        Err(error) => {
            eprintln!("\x1b[1;31merror:\x1b[0m {}", error);
        }
    }
    Ok(())
}
