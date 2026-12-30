use std::os::unix::net::UnixStream;
use std::io::prelude::*;
use crate::global::socket_path;
use crate::r#struct::sock::SocketReturn;

pub fn socket_ipc(data : &[u8]) -> Result<SocketReturn, Box<dyn std::error::Error>> {  
    let mut stream = UnixStream::connect(socket_path())?;
    stream.write_all(data)?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;

    let parsed = json::parse(&response)?;
    Ok(
        SocketReturn { 
            status: parsed["status"].as_bool().unwrap_or(false), 
            message: parsed["message"].as_str().unwrap_or("").to_string(),
            log_path: parsed["log_path"].as_str().map(|s| s.to_string()),
        }
    )
}