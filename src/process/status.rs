use crate::{global::PROCESS_DATA};

pub fn status(processname: String) -> Result<(),Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    match data.get_mut(&processname) {
        Some(process) => {
            let status = process.status();
            println!("Process {} status: {}", processname, status.state);
        }
        None => {
            println!("Process {} not found", processname);
        }
    }
    Ok(())
} 