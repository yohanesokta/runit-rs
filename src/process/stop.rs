use crate::global::PROCESS_DATA;

pub fn stop_process(processname: String) -> Result<(),Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    match data.get_mut(&processname) {
        Some(process) => {
            process.stop()?;
            data.remove(&processname);
            println!("Process {} stopped and removed", processname);
        }
        None => {
            println!("Process {} not found", processname);
        }
    }
    Ok(())
}
