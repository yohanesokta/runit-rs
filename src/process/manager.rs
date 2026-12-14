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

/// Jika proses hidup minimal selama ini, counter retry di-reset (seperti systemd).
const STABLE_UPTIME: Duration = Duration::from_secs(10);
/// Waktu tunggu setelah SIGTERM sebelum di-SIGKILL.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------- errors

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

// ------------------------------------------------------- restart policy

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

/// Parse "500ms", "5s", "2m", "1h". Angka tanpa suffix dianggap detik.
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

// ---------------------------------------------------------------- state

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

// ------------------------------------------------------ process manager

pub struct ProcessManager {
    config: Config,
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
    /// Validasi config (policy & delay) saat dibuat, bukan saat runtime.
    pub fn new(config: Config) -> Result<Self> {
        let policy = RestartPolicy::parse(&config.restart.policy)?;
        let delay = parse_duration(&config.restart.delay)?;
        if config.process.command.trim().is_empty() {
            return Err(ServiceError::InvalidConfig("process.command is empty".into()));
        }

        Ok(Self {
            config,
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

    pub fn name(&self) -> &str {
        &self.config.service.name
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

    // ---------------------------------------------------------- control

    /// systemctl start
    pub fn start(&mut self) -> Result<()> {
        if !self.config.service.enabled {
            return Err(ServiceError::Disabled(self.name().to_string()));
        }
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

    /// systemctl stop: SIGTERM dulu, kalau timeout baru SIGKILL.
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

    /// systemctl restart
    pub fn restart(&mut self) -> Result<()> {
        self.stop()?;
        self.start()
    }

    // -------------------------------------------------------- supervisor

    /// Panggil berkala (mis. tiap 200-500ms) dari event loop kamu.
    /// Mengecek apakah proses mati dan menerapkan restart policy
    /// tanpa memblokir (delay dijadwalkan lewat Instant).
    pub fn tick(&mut self) -> Result<&ServiceState> {
        if self.stop_requested {
            return Ok(&self.state);
        }

        // 1) Ada restart yang dijadwalkan?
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

        // 2) Cek proses yang sedang jalan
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

    /// Versi blocking: jalan terus sampai service Stopped/Failed.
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

    // --------------------------------------------------------- internals

    fn log_path(&self) -> PathBuf {
        self.log_dir.join(format!("{}/process_{}.log",LOG_PATH ,self.name()))
    }

    fn spawn_child(&mut self) -> Result<()> {
        // append, supaya log tidak hilang saat restart
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.log_path())?;

        let p = &self.config.process;
        let mut cmd = Command::new(&p.command);
        cmd.args(&p.args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log));

        if !p.working_directory.trim().is_empty() {
            cmd.current_dir(&p.working_directory);
        }

        let child = cmd.spawn()?;
        self.state = ServiceState::Running { pid: child.id() };
        self.started_at = Some(Instant::now());
        self.child = Some(child);
        Ok(())
    }

    /// Dipanggil saat proses mati / gagal spawn. Putuskan restart atau tidak.
    fn handle_exit(&mut self, success: bool, reason: String) {
        // proses yang stabil lama -> reset counter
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

        // max_retries == 0 berarti unlimited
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
            // SAFETY: kill() hanya mengirim signal ke pid child kita sendiri.
            unsafe {
                libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
            }
            let deadline = Instant::now() + STOP_TIMEOUT;
            while Instant::now() < deadline {
                if let Some(status) = child.try_wait()? {
                    return Ok(status);
                }
                sleep(Duration::from_millis(50));
            }
        }

        child.kill()?;
        child.wait()
    }
}