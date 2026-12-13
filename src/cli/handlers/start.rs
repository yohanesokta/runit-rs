use std::os::unix::net::UnixStream;
use std::io::prelude::*;
use json::object;

struct  SocketReturn {
    status : bool,
    message : String
}
fn socket_ipc(data : &[u8]) -> Result<SocketReturn, Box<dyn std::error::Error>> {  
    let mut stream = UnixStream::connect("/dev/shm/runitrs.sock")?;
    stream.write_all(data)?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;

    let parsed = json::parse(&response)?;
    Ok(
        SocketReturn { 
            status: parsed["status"].as_bool().unwrap_or(false), 
            message: parsed["message"].as_str().unwrap_or("").to_string()  
        }
    )
}

pub fn execute(units: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    for unit in units {
            let data = object! {
                task : "start",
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