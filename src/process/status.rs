use crate::{global::PROCESS_DATA, r#struct::sock::SocketReturn};

pub fn status(processname: String) -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    match data.get_mut(&processname) {
        Some(process) => {
            let status = process.status();
            let message = format!("Process {} status: {}", processname, status.state);
            println!("{}", message);
            Ok(SocketReturn {
                status: true,
                message,
            })
        }
        None => {
            let message = format!("Process {} not found", processname);
            println!("{}", message);
            Ok(SocketReturn {
                status: false,
                message,
            })
        }
    }
}