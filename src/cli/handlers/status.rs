use json::object;
use crate::cli::ipc_call::socket_ipc;

pub fn execute(units: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    for unit in units {
            let data = object! {
                task : "status",
                service : unit
            };
            let data_string = data.dump();
            let result =  socket_ipc(data_string.as_bytes());
            match result {
                Ok(response) => {
                    println!("status : {}",response.status);
                    println!("message : {}",response.message);
                }
                Err(error) => {
                    println!("error : {}",error.to_string())
                }
            }
        }
    Ok(())
}