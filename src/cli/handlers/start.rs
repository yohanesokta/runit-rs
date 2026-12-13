use std::os::unix::net::UnixStream;
use std::io::prelude::*;

use json::object;

struct  SocketReturn {
    status : bool,
    message : String
}

fn socket_ipc(data : &[u8]) -> SocketReturn {  
    let mut stream = UnixStream::connect("/dev/shm/runitrs.sock").expect("failed to connect unix socket");
    stream.write_all(data).expect("failed to write stream socket");
    return  SocketReturn { status:true, message: String::from("Hello WOrld") }
}


pub fn execute(units: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    for unit in units {
        let data = object! {
            task : "start",
            service : unit
        };

        let data_string = data.dump();
        let result =  socket_ipc(data_string.as_bytes());
        println!("status: {}",result.status);
        println!("message: {}",result.message);
        }
    Ok(())
}