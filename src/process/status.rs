use crate::{global::PROCESS_DATA};

pub fn status(processname: String) -> Result<(),Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    match data.get_mut(&processname) {
        Some(process) => {
            // if process.is_running().expect("") {
            //     println!("{} is running", processname);
            // } else {
            //     println!("{} is stopped", processname);
            // }
        }
        None => {
            println!("Process {} not found", processname);
        }
    }
    Ok(())
}