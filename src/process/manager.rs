use std::error::Error;
use std::fmt;
use std::fs::OpenOptions;
use std::io;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::global::LOG_PATH;
use crate::r#struct::config::Config;

const STABLE_UPTIME: Duration = Duration::from_secs(10);
const STOP_TIMEOUT: Duration = Duration::from_secs(5);


#[derive(Debug)]
pub enum ServiceError {
    Io(io::Error),
    Disabled(String),
    AlreadyRunning(u32),
    InvalidConfig(String),
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::Disabled(n) => write!(f, "service '{n}' is disabled"),
            Self::AlreadyRunning(pid) => write!(f, "already running (pid {pid})"),
            Self::InvalidConfig(m) => write!(f, "invalid config: {m}"),
        }
    }
}

impl Error for ServiceError {}

impl From<io::Error> for ServiceError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, ServiceError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartPolicy {
    No,
    Always,
    OnFailure,
}

impl RestartPolicy {
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_lowercase().as_str() {
            "no" | "never" => Ok(Self::No),
            "always" => Ok(Self::Always),
            "on-failure" | "on_failure" => Ok(Self::OnFailure),
            other => Err(ServiceError::InvalidConfig(format!(
                "unknown restart policy '{other}' (use: no | always | on-failure)"
            ))),
        }
    }
}
pub fn parse_duration(s: &str) -> Result<Duration> {
    let s = s.trim();
    let err = || ServiceError::InvalidConfig(format!("invalid duration '{s}'"));

    let (num, mult_ms): (&str, u64) = if let Some(n) = s.strip_suffix("ms") {
        (n, 1)
    } else if let Some(n) = s.strip_suffix('s') {
        (n, 1_000)
    } else if let Some(n) = s.strip_suffix('m') {
        (n, 60_000)
    } else if let Some(n) = s.strip_suffix('h') {
        (n, 3_600_000)
    } else {
        (s, 1_000)
    };

    let n: u64 = num.trim().parse().map_err(|_| err())?;
    Ok(Duration::from_millis(n * mult_ms))
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServiceState {
    Inactive,
    Running { pid: u32 },
    Restarting { attempt: u32 },
    Stopped,
    Failed(String),
}

impl fmt::Display for ServiceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inactive => write!(f, "inactive"),
            Self::Running { pid } => write!(f, "active (running) pid {pid}"),
            Self::Restarting { attempt } => write!(f, "activating (auto-restart #{attempt})"),
            Self::Stopped => write!(f, "inactive (dead)"),
            Self::Failed(why) => write!(f, "failed: {why}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ServiceStatus {
    pub name: String,
    pub state: ServiceState,
    pub pid: Option<u32>,
    pub uptime: Option<Duration>,
    pub retries: u32,
}
pub struct ProcessManager {
    config: Config,
    config_path: Option<PathBuf>,
    policy: RestartPolicy,
    delay: Duration,
    log_dir: PathBuf,

    child: Option<Child>,
    state: ServiceState,
    retries: u32,
    started_at: Option<Instant>,
    restart_at: Option<Instant>,
    stop_requested: bool,
}

impl ProcessManager {
    pub fn new(config: Config) -> Result<Self> {
        let policy = RestartPolicy::parse(&config.restart.policy)?;
        let delay = parse_duration(&config.restart.delay)?;
        if config.process.command.trim().is_empty() {
            return Err(ServiceError::InvalidConfig("process.command is empty".into()));
        }

        Ok(Self {
            config,
            config_path: None,
            policy,
            delay,
            log_dir: PathBuf::from("."),
            child: None,
            state: ServiceState::Inactive,
            retries: 0,
            started_at: None,
            restart_at: None,
            stop_requested: false,
        })
    }

    pub fn with_log_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.log_dir = dir.into();
        self
    }

    pub fn with_config_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.config_path = Some(path.into());
        self
    }

    pub fn config_path(&self) -> Option<&PathBuf> {
        self.config_path.as_ref()
    }

    pub fn name(&self) -> &str {
        &self.config.service.name
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn id(&self) -> Option<u32> {
        self.child.as_ref().map(|c| c.id())
    }

    pub fn state(&self) -> &ServiceState {
        &self.state
    }

    pub fn is_running(&mut self) -> bool {
        match self.child.as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        }
    }

    pub fn status(&self) -> ServiceStatus {
        ServiceStatus {
            name: self.name().to_string(),
            state: self.state.clone(),
            pid: self.id(),
            uptime: self.child.as_ref().and(self.started_at).map(|t| t.elapsed()),
            retries: self.retries,
        }
    }


    pub fn start(&mut self) -> Result<()> {
        if self.is_running() {
            return Err(ServiceError::AlreadyRunning(self.id().unwrap_or(0)));
        }

        self.stop_requested = false;
        self.restart_at = None;
        self.retries = 0;

        match self.spawn_child() {
            Ok(()) => Ok(()),
            Err(e) => {
                self.state = ServiceState::Failed(format!("spawn failed: {e}"));
                Err(e)
            }
        }
    }

    pub fn stop(&mut self) -> Result<Option<ExitStatus>> {
        self.stop_requested = true;
        self.restart_at = None;

        let status = match self.child.take() {
            Some(mut child) => Some(Self::terminate(&mut child)?),
            None => None,
        };

        self.started_at = None;
        self.state = ServiceState::Stopped;
        Ok(status)
    }

    pub fn restart(&mut self) -> Result<()> {
        self.stop()?;
        self.start()
    }

    //  supervisor
    /// Panggil berkala (mis. tiap 200-500ms) dari event loop.
    /// Mengecek apakah proses mati dan menerapkan restart policy
    /// tanpa memblokir (delay dijadwalkan lewat Instant).
    
    pub fn tick(&mut self) -> Result<&ServiceState> {
        if self.stop_requested {
            return Ok(&self.state);
        }

        if let Some(at) = self.restart_at {
            if Instant::now() >= at {
                self.restart_at = None;
                self.retries += 1;
                if let Err(e) = self.spawn_child() {
                    self.handle_exit(false, format!("spawn failed: {e}"));
                }
            }
            return Ok(&self.state);
        }

        let exited = match self.child.as_mut() {
            Some(c) => c.try_wait()?,
            None => return Ok(&self.state),
        };

        if let Some(status) = exited {
            self.child = None;
            self.handle_exit(status.success(), format!("exited with {status}"));
        }

        Ok(&self.state)
    }

    #[cfg(unix)]
    pub fn handle_reaped_status(&mut self, raw_status: i32) {
        use std::os::unix::process::ExitStatusExt;
        self.child = None;
        if self.stop_requested {
            self.started_at = None;
            self.state = ServiceState::Stopped;
            return;
        }
        let status = ExitStatus::from_raw(raw_status);
        self.handle_exit(status.success(), format!("exited with {status}"));
    }

    pub fn supervise(&mut self, interval: Duration) -> Result<()> {
        loop {
            self.tick()?;
            match self.state {
                ServiceState::Running { .. } | ServiceState::Restarting { .. } => {
                    sleep(interval)
                }
                _ => return Ok(()),
            }
        }
    }


    pub fn log_path(&self) -> PathBuf {
        self.log_dir.join(format!("{}/process_{}.log",LOG_PATH ,self.name()))
    }

    fn spawn_child(&mut self) -> Result<()> {
        let log_path = self.log_path();
        if let Some(parent) = log_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;

        let p = &self.config.process;
        let mut cmd = Command::new(&p.command);
        cmd.args(&p.args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log));

        for env_entry in &p.environment {
            if let Some((key, val)) = env_entry.split_once('=') {
                let key = key.trim();
                if !key.is_empty() {
                    cmd.env(key, val);
                }
            }
        }

        if !p.working_directory.trim().is_empty() {
            cmd.current_dir(&p.working_directory);
        }

        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            let creds = resolve_credentials(p.user.as_deref(), p.group.as_deref())?;
            if let Some(gid) = creds.gid {
                cmd.gid(gid);
            }
            if let Some(uid) = creds.uid {
                cmd.uid(uid);
            }
            unsafe {
                cmd.pre_exec(|| {
                    if libc::setpgid(0, 0) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }

        let child = cmd.spawn()?;
        self.state = ServiceState::Running { pid: child.id() };
        self.started_at = Some(Instant::now());
        self.child = Some(child);
        Ok(())
    }

    fn handle_exit(&mut self, success: bool, reason: String) {
        if let Some(t) = self.started_at {
            if t.elapsed() >= STABLE_UPTIME {
                self.retries = 0;
            }
        }
        self.started_at = None;

        let should_restart = match self.policy {
            RestartPolicy::No => false,
            RestartPolicy::Always => true,
            RestartPolicy::OnFailure => !success,
        };

        if !should_restart {
            self.state = if success {
                ServiceState::Stopped
            } else {
                ServiceState::Failed(reason)
            };
            return;
        }

        let max = self.config.restart.max_retries;
        if max > 0 && self.retries >= max {
            self.state = ServiceState::Failed(format!("{reason}; max retries ({max}) reached"));
            return;
        }

        self.restart_at = Some(Instant::now() + self.delay);
        self.state = ServiceState::Restarting {
            attempt: self.retries + 1,
        };
    }

    fn terminate(child: &mut Child) -> io::Result<ExitStatus> {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }

        #[cfg(unix)]
        {
            let pid = child.id() as libc::pid_t;
            unsafe {
                libc::kill(-pid, libc::SIGTERM);
            }
            let deadline = Instant::now() + STOP_TIMEOUT;
            while Instant::now() < deadline {
                if let Some(status) = child.try_wait()? {
                    return Ok(status);
                }
                sleep(Duration::from_millis(50));
            }
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }

        child.kill()?;
        child.wait()
    }
}

#[cfg(unix)]
struct ResolvedCredentials {
    uid: Option<u32>,
    gid: Option<u32>,
}

#[cfg(unix)]
fn resolve_credentials(user: Option<&str>, group: Option<&str>) -> Result<ResolvedCredentials> {
    let user = user.map(str::trim).filter(|s| !s.is_empty());
    let group = group.map(str::trim).filter(|s| !s.is_empty());

    let (uid, user_primary_gid) = match user {
        Some(u) => {
            if let Ok(parsed_uid) = u.parse::<u32>() {
                let primary_gid = lookup_passwd_by_uid(parsed_uid);
                (Some(parsed_uid), primary_gid)
            } else {
                let (uid, gid) = lookup_passwd_by_name(u)?;
                (Some(uid), Some(gid))
            }
        }
        None => (None, None),
    };

    let gid = match group {
        Some(g) => {
            if let Ok(parsed_gid) = g.parse::<u32>() {
                Some(parsed_gid)
            } else {
                Some(lookup_group_by_name(g)?)
            }
        }
        None => user_primary_gid,
    };

    Ok(ResolvedCredentials { uid, gid })
}

#[cfg(unix)]
fn lookup_passwd_by_name(name: &str) -> Result<(u32, u32)> {
    use std::ffi::CString;
    let c_name = CString::new(name).map_err(|_| {
        ServiceError::InvalidConfig(format!("invalid user name '{name}'"))
    })?;

    let mut buf_size = 1024usize;
    loop {
        let mut buf = vec![0i8; buf_size];
        let mut pwd = std::mem::MaybeUninit::<libc::passwd>::uninit();
        let mut res: *mut libc::passwd = std::ptr::null_mut();

        let rc = unsafe {
            libc::getpwnam_r(
                c_name.as_ptr(),
                pwd.as_mut_ptr(),
                buf.as_mut_ptr() as *mut libc::c_char,
                buf.len(),
                &mut res,
            )
        };

        if rc == libc::ERANGE && buf_size < 65536 {
            buf_size *= 2;
            continue;
        }
        if rc != 0 && res.is_null() {
            return Err(ServiceError::InvalidConfig(format!(
                "failed to lookup user '{name}': {}",
                io::Error::from_raw_os_error(rc)
            )));
        }
        if res.is_null() {
            return Err(ServiceError::InvalidConfig(format!(
                "unknown user '{name}'"
            )));
        }

        let pwd = unsafe { pwd.assume_init() };
        return Ok((pwd.pw_uid, pwd.pw_gid));
    }
}

#[cfg(unix)]
fn lookup_passwd_by_uid(uid: u32) -> Option<u32> {
    let mut buf_size = 1024usize;
    loop {
        let mut buf = vec![0i8; buf_size];
        let mut pwd = std::mem::MaybeUninit::<libc::passwd>::uninit();
        let mut res: *mut libc::passwd = std::ptr::null_mut();

        let rc = unsafe {
            libc::getpwuid_r(
                uid,
                pwd.as_mut_ptr(),
                buf.as_mut_ptr() as *mut libc::c_char,
                buf.len(),
                &mut res,
            )
        };

        if rc == libc::ERANGE && buf_size < 65536 {
            buf_size *= 2;
            continue;
        }
        if rc != 0 || res.is_null() {
            return None;
        }

        let pwd = unsafe { pwd.assume_init() };
        return Some(pwd.pw_gid);
    }
}

#[cfg(unix)]
fn lookup_group_by_name(name: &str) -> Result<u32> {
    use std::ffi::CString;
    let c_name = CString::new(name).map_err(|_| {
        ServiceError::InvalidConfig(format!("invalid group name '{name}'"))
    })?;

    let mut buf_size = 1024usize;
    loop {
        let mut buf = vec![0i8; buf_size];
        let mut grp = std::mem::MaybeUninit::<libc::group>::uninit();
        let mut res: *mut libc::group = std::ptr::null_mut();

        let rc = unsafe {
            libc::getgrnam_r(
                c_name.as_ptr(),
                grp.as_mut_ptr(),
                buf.as_mut_ptr() as *mut libc::c_char,
                buf.len(),
                &mut res,
            )
        };

        if rc == libc::ERANGE && buf_size < 65536 {
            buf_size *= 2;
            continue;
        }
        if rc != 0 && res.is_null() {
            return Err(ServiceError::InvalidConfig(format!(
                "failed to lookup group '{name}': {}",
                io::Error::from_raw_os_error(rc)
            )));
        }
        if res.is_null() {
            return Err(ServiceError::InvalidConfig(format!(
                "unknown group '{name}'"
            )));
        }

        let grp = unsafe { grp.assume_init() };
        return Ok(grp.gr_gid);
    }
}