use crate::process::{start::start_with_name, status::status, stop::stop_process};

pub fn control_message(message: String) -> Result<(), Box<dyn std::error::Error>> {
    let message = json::parse(&message)?;

    let task = message["task"].as_str().unwrap_or("");
    let service = message["service"].as_str().unwrap_or("").to_string();

    #[cfg(debug_assertions)]
    println!("Debug mode: task = {}, service = {}", task, service);
    
    match task {
        "start" => {
            start_with_name(service)?;
        }
        "status" => {
            status(service)?;
        }
        "stop" => {
            stop_process(service)?;
        }
        _ => {
            println!("Unknown task: {}", task);
        }
    }

    Ok(())
}