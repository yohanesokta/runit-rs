use crate::{global::PROCESS_DATA, process::manager::ProcessManager, r#struct::config::Config};

pub fn start(processname: String) -> Result<(),Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    if !data.contains_key(&processname) {
        let process = ProcessManager::spawn("ping",&["8.8.8.8"],&processname)?;
        data.insert(processname.to_string(), process);
    }
    Ok(())
}

pub fn start_yaml(process_data: Config ) -> Result<(),Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    
    Ok(())
}