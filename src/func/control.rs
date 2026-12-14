use crate::process::{start::start, status::status};

pub fn control_message(message: String) -> Result<(), Box<dyn std::error::Error>> {
    let message = json::parse(&message)?;

    let task = message["task"].as_str().unwrap_or("");
    let service = message["service"].as_str().unwrap_or("").to_string();

    #[cfg(debug_assertions)]
    println!("Debug mode: task = {}, service = {}", task, service);
    
    match task {
        "start" => {
            start(service)?;
        }
        "status" => {
            status(service)?;
        }
        _ => {
            println!("Unknown task: {}", task);
        }
    }

    Ok(())
}