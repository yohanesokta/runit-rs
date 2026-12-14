use std::fs::File;
use std::io;
use std::process::{Child, Command, ExitStatus, Stdio};

pub struct ProcessManager {
    child: Child,
}

impl ProcessManager {
    pub fn spawn(command: &str, args: &[&str],processname: &str) -> io::Result<Self> {
        let log_name = format!("process_{}.log", processname);
        let log = File::create(log_name).expect("file log create failed");
        let child = Command::new(command)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone().expect("file log clone failed")))
            .stderr(Stdio::from(log.try_clone().expect("file log clone failed")))
            .spawn()?;
        Ok(Self { child })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn is_running(&mut self) -> io::Result<bool> {
        Ok(self.child.try_wait()?.is_none())
    }

    pub fn stop(&mut self) -> io::Result<ExitStatus> {
        self.child.kill()?;
        self.child.wait()
    }
    
    // pub fn wait(&mut self) -> io::Result<ExitStatus> {
    //     self.child.wait()
    // }
}