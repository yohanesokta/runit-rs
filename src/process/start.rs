use crate::{global::PROCESS_DATA, process::manager::ProcessManager, r#struct::config::Config};

pub fn start_with_name(processname: String) -> Result<(),Box<dyn std::error::Error>> {
    // let mut data = PROCESS_DATA.lock().unwrap();
    // if !data.contains_key(&processname) {
    //     // let process = ProcessManager::spawn("ping",&["8.8.8.8"],&processname)?;
    //     data.insert(processname.to_string(), process);
    // }
    Ok(())
}

pub fn start_yaml(process_data: Config ) -> Result<(),Box<dyn std::error::Error>> {
    let mut data = PROCESS_DATA.lock().unwrap();
    let process_name = process_data.service.name.to_string();
    if !data.contains_key(&process_name) {
        let mut process = ProcessManager::new(process_data)?;
        process.start()?;
        data.insert(process_name, process);    
    }
    Ok(())
}