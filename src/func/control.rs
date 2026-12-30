use crate::{
    process::{
        list::list_processes, reload::reload_process, restart::restart_process,
        start::start_with_name, status::status, stop::stop_process,
    },
    r#struct::sock::SocketReturn,
};

pub fn control_message(message: String) -> Result<SocketReturn, Box<dyn std::error::Error>> {
    let message = json::parse(&message)?;

    let task = message["task"].as_str().unwrap_or("");
    let service = message["service"].as_str().unwrap_or("").to_string();

    #[cfg(debug_assertions)]
    println!("Debug mode: task = {}, service = {}", task, service);

    match task {
        "start" => start_with_name(service),
        "restart" => restart_process(service),
        "reload" => reload_process(service),
        "status" => status(service),
        "stop" => stop_process(service),
        "list" => list_processes(),
        _ => {
            let msg = format!("Unknown task: {}", task);
            println!("{}", msg);
            Ok(SocketReturn {
                status: false,
                message: msg,
                log_path: None,
            })
        }
    }
}
