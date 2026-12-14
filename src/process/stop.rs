use crate::{
    global::PROCESS_DATA,
    process::loader::load_config_by_name,
    r#struct::sock::SocketReturn,
};

pub fn stop_process(processname: String) -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    match data.get_mut(&processname) {
        Some(process) => {
            process.stop()?;
            data.remove(&processname);
            let message = format!(
                "\x1b[1;32m●\x1b[0m \x1b[1m{}.yaml\x1b[0m stopped",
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
            drop(data);
            let message = if load_config_by_name(&processname).is_some() {
                format!(
                    "\x1b[2m○\x1b[0m \x1b[1m{}.yaml\x1b[0m is not running",
                    processname
                )
            } else {
                format!(
                    "\x1b[1;31m×\x1b[0m \x1b[1m{}.yaml\x1b[0m not found",
                    processname
                )
            };
            println!("Process {} not found in active processes", processname);
            Ok(SocketReturn {
                status: false,
                message,
                log_path: None,
            })
        }
    }
}
