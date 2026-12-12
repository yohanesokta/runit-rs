use std::io;
use std::process::{Child, Command, ExitStatus, Stdio};

pub struct ProcessManager {
    child: Child,
}

impl ProcessManager {
    pub fn spawn(command: &str, args: &[&str]) -> io::Result<Self> {
        let child = Command::new(command)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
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