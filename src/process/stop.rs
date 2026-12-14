use crate::{global::PROCESS_DATA, r#struct::sock::SocketReturn};

pub fn stop_process(processname: String) -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    match data.get_mut(&processname) {
        Some(process) => {
            process.stop()?;
            data.remove(&processname);
            let message = format!(
                "\x1b[1;32m●\x1b[0m \x1b[1m{}.service\x1b[0m stopped",
                processname
            );
            println!("Process {} stopped and removed", processname);
            Ok(SocketReturn {
                status: true,
                message,
                log_path: None,
            })
        }
        None => {
            let message = format!(
                "\x1b[1;31m×\x1b[0m \x1b[1m{}.service\x1b[0m not found",
                processname
            );
            println!("Process {} not found", processname);
            Ok(SocketReturn {
                status: false,
                message,
                log_path: None,
            })
        }
    }
}
