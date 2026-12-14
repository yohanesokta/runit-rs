use crate::{global::PROCESS_DATA, r#struct::sock::SocketReturn};

pub fn stop_process(processname: String) -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    match data.get_mut(&processname) {
        Some(process) => {
            process.stop()?;
            data.remove(&processname);
            let message = format!("Process {} stopped and removed", processname);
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
