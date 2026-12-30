use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::global::log_dir;
use crate::r#struct::config::{
    Config, ExecCommand, LimitValue, LimitsConfig, ReadinessConfig, RuntimeDirectoryConfig,
    ServiceType, split_shell_words,
};

const STABLE_UPTIME: Duration = Duration::from_secs(10);
const DEFAULT_STOP_TIMEOUT: Duration = Duration::from_secs(5);
const FORK_SPAWNER_TIMEOUT: Duration = Duration::from_secs(30);
const PID_FILE_WAIT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub enum ServiceError {
    Io(io::Error),
    Disabled(String),
    AlreadyRunning(u32),
    NotRunning(String),
    InvalidConfig(String),
    ExecFailed(String),
    ReadinessFailed(String),
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::Disabled(n) => write!(f, "service '{n}' is disabled"),
            Self::AlreadyRunning(pid) => write!(f, "already running (pid {pid})"),
            Self::NotRunning(n) => write!(f, "service '{n}' is not running"),
            Self::InvalidConfig(m) => write!(f, "invalid config: {m}"),
            Self::ExecFailed(m) => write!(f, "command failed: {m}"),
            Self::ReadinessFailed(m) => write!(f, "readiness check failed: {m}"),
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceState {
    Inactive,
    Running { pid: u32 },
    ActiveExited,
    Restarting { attempt: u32 },
    Stopped,
    Failed(String),
}

impl fmt::Display for ServiceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inactive => write!(f, "inactive"),
            Self::Running { pid } => write!(f, "active (running) pid {pid}"),
            Self::ActiveExited => write!(f, "active (exited)"),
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
    stop_timeout: Duration,
    log_dir: PathBuf,

    child: Option<Child>,
    tracked_pid: Option<u32>,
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
        let stop_timeout = match &config.process.stop_timeout {
            Some(s) => parse_duration(s)?,
            None => DEFAULT_STOP_TIMEOUT,
        };
        if config.process.command.trim().is_empty() {
            return Err(ServiceError::InvalidConfig(
                "process.command is empty".into(),
            ));
        }

        Ok(Self {
            config,
            config_path: None,
            policy,
            delay,
            stop_timeout,
            log_dir: log_dir(),
            child: None,
            tracked_pid: None,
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
        self.child.as_ref().map(|c| c.id()).or(self.tracked_pid)
    }

    pub fn state(&self) -> &ServiceState {
        &self.state
    }

    pub fn is_active(&mut self) -> bool {
        if self.is_running() {
            return true;
        }
        matches!(self.state, ServiceState::ActiveExited)
    }

    pub fn is_running(&mut self) -> bool {
        if let Some(c) = self.child.as_mut() {
            return matches!(c.try_wait(), Ok(None));
        }
        if let Some(pid) = self.tracked_pid {
            return is_pid_alive(pid);
        }
        false
    }

    pub fn status(&self) -> ServiceStatus {
        let active_uptime = match self.state {
            ServiceState::Running { .. } | ServiceState::ActiveExited => {
                self.started_at.map(|t| t.elapsed())
            }
            _ => None,
        };
        ServiceStatus {
            name: self.name().to_string(),
            state: self.state.clone(),
            pid: self.id(),
            uptime: active_uptime,
            retries: self.retries,
        }
    }

    pub fn start(&mut self) -> Result<()> {
        if self.is_running() {
            return Err(ServiceError::AlreadyRunning(self.id().unwrap_or(0)));
        }
        if matches!(self.state, ServiceState::ActiveExited) {
            return Err(ServiceError::AlreadyRunning(0));
        }

        self.stop_requested = false;
        self.restart_at = None;
        self.retries = 0;

        match self.start_sequence() {
            Ok(()) => Ok(()),
            Err(e) => {
                self.state = ServiceState::Failed(format!("{e}"));
                Err(e)
            }
        }
    }

    fn start_sequence(&mut self) -> Result<()> {
        self.prepare_runtime_directories()?;
        let env_map = self.load_environment()?;

        // Run exec_start_pre commands sequentially
        let pre_cmds = self.config.process.exec_start_pre.clone();
        for cmd in &pre_cmds {
            self.run_exec_command(cmd, &env_map, None)?;
        }

        match self.config.service.service_type {
            ServiceType::Simple => {
                self.spawn_main_simple(&env_map)?;
            }
            ServiceType::Oneshot => {
                self.run_main_oneshot(&env_map)?;
            }
            ServiceType::Forking => {
                self.spawn_main_forking(&env_map)?;
            }
        }

        // Run exec_start_post commands sequentially
        let post_cmds = self.config.process.exec_start_post.clone();
        let main_pid = self.id();
        for cmd in &post_cmds {
            if let Err(e) = self.run_exec_command(cmd, &env_map, main_pid) {
                let _ = self.stop_internal();
                return Err(e);
            }
        }

        // Run readiness check if configured
        if let Some(readiness) = self.config.service.readiness.clone() {
            if let Err(e) = self.wait_for_readiness(&readiness, &env_map) {
                let _ = self.stop_internal();
                return Err(e);
            }
        }

        Ok(())
    }

    pub fn stop(&mut self) -> Result<Option<ExitStatus>> {
        self.stop_requested = true;
        self.restart_at = None;
        self.stop_internal()
    }

    fn stop_internal(&mut self) -> Result<Option<ExitStatus>> {
        let was_active =
            self.child.is_some() || self.tracked_pid.is_some() || self.state == ServiceState::ActiveExited;

        if was_active {
            if let Some(exec_stop) = self.config.process.exec_stop.clone() {
                let env_map = self.load_environment().unwrap_or_default();
                let main_pid = self.id();
                if let Err(e) = self.run_exec_command(&exec_stop, &env_map, main_pid) {
                    eprintln!(
                        "Warning: exec_stop for '{}' failed: {}",
                        self.name(),
                        e
                    );
                } else {
                    // Wait briefly for graceful exit triggered by exec_stop
                    let deadline = Instant::now() + self.stop_timeout;
                    while Instant::now() < deadline {
                        if !self.is_running() {
                            break;
                        }
                        sleep(Duration::from_millis(50));
                    }
                }
            }
        }

        let status = if let Some(mut child) = self.child.take() {
            Some(Self::terminate_child(&mut child, self.stop_timeout)?)
        } else if let Some(pid) = self.tracked_pid.take() {
            Self::terminate_pid(pid, self.stop_timeout);
            self.cleanup_stale_pid_file(pid);
            None
        } else {
            None
        };

        self.started_at = None;
        self.state = ServiceState::Stopped;
        Ok(status)
    }

    pub fn restart(&mut self) -> Result<()> {
        self.stop()?;
        self.start()
    }

    pub fn reload(&mut self) -> Result<()> {
        if !self.is_active() {
            return Err(ServiceError::NotRunning(self.name().to_string()));
        }
        let Some(exec_reload) = self.config.process.exec_reload.clone() else {
            return Err(ServiceError::InvalidConfig(format!(
                "service '{}' has no exec_reload configured",
                self.name()
            )));
        };
        let env_map = self.load_environment()?;
        let main_pid = self.id();
        self.run_exec_command(&exec_reload, &env_map, main_pid)
    }

    /// Periodic supervisor tick (called every ~250ms or on SIGCHLD).
    pub fn tick(&mut self) -> Result<&ServiceState> {
        if self.stop_requested {
            return Ok(&self.state);
        }

        if let Some(at) = self.restart_at {
            if Instant::now() >= at {
                self.restart_at = None;
                self.retries += 1;
                if let Err(e) = self.start_sequence() {
                    self.handle_exit(false, format!("{e}"));
                }
            }
            return Ok(&self.state);
        }

        if let Some(c) = self.child.as_mut() {
            if let Some(status) = c.try_wait()? {
                self.child = None;
                self.handle_exit(status.success(), format!("exited with {status}"));
            }
            return Ok(&self.state);
        }

        if let Some(pid) = self.tracked_pid {
            match poll_pid_exit(pid) {
                PidState::Alive => {}
                PidState::Exited(status) => {
                    self.tracked_pid = None;
                    let (ok, reason) = match status {
                        Some(st) => (st.success(), format!("exited with {st}")),
                        None => (false, format!("tracked pid {pid} exited")),
                    };
                    self.handle_exit(ok, reason);
                }
            }
        }

        Ok(&self.state)
    }

    #[cfg(unix)]
    pub fn handle_reaped_status(&mut self, raw_status: i32) {
        use std::os::unix::process::ExitStatusExt;
        self.child = None;
        self.tracked_pid = None;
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
                ServiceState::Running { .. } | ServiceState::Restarting { .. } => sleep(interval),
                _ => return Ok(()),
            }
        }
    }

    pub fn log_path(&self) -> PathBuf {
        let safe_name = sanitize_log_name(self.name());
        self.log_dir.join(format!("process_{safe_name}.log"))
    }

    fn open_log_file(&self) -> Result<std::fs::File> {
        let log_path = self.log_path();
        if let Some(parent) = log_path.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?)
    }

    fn prepare_runtime_directories(&self) -> Result<()> {
        for rd in &self.config.process.runtime_directory {
            let dir_path = resolve_runtime_dir_path(rd)?;
            fs::create_dir_all(&dir_path)?;

            let mode = parse_octal_mode(rd.mode.as_deref().unwrap_or("0755"))?;
            #[cfg(unix)]
            {
                use std::ffi::CString;
                use std::os::unix::ffi::OsStrExt;
                let c_path = CString::new(dir_path.as_os_str().as_bytes()).map_err(|_| {
                    ServiceError::InvalidConfig(format!(
                        "invalid runtime_directory path '{}'",
                        dir_path.display()
                    ))
                })?;
                if unsafe { libc::chmod(c_path.as_ptr(), mode as libc::mode_t) } == -1 {
                    return Err(ServiceError::Io(io::Error::last_os_error()));
                }

                let owner_user = rd.user.as_deref().or(self.config.process.user.as_deref());
                let owner_group = rd.group.as_deref().or(self.config.process.group.as_deref());
                if (owner_user.is_some() || owner_group.is_some()) && unsafe { libc::geteuid() } == 0
                {
                    let creds = resolve_credentials(owner_user, owner_group)?;
                    let uid = creds.uid.map(|u| u as libc::uid_t).unwrap_or(u32::MAX);
                    let gid = creds.gid.map(|g| g as libc::gid_t).unwrap_or(u32::MAX);
                    if unsafe { libc::chown(c_path.as_ptr(), uid, gid) } == -1 {
                        return Err(ServiceError::Io(io::Error::last_os_error()));
                    }
                }
            }
        }
        Ok(())
    }

    fn load_environment(&self) -> Result<BTreeMap<String, String>> {
        let mut env_map = BTreeMap::new();

        for raw_path in &self.config.process.environment_file {
            let trimmed = raw_path.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (optional, path_str) = match trimmed.strip_prefix('-') {
                Some(rest) => (true, rest.trim()),
                None => (false, trimmed),
            };
            match fs::read_to_string(path_str) {
                Ok(content) => {
                    for (k, v) in parse_env_file_content(&content) {
                        env_map.insert(k, v);
                    }
                }
                Err(e) if optional && e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => {
                    return Err(ServiceError::InvalidConfig(format!(
                        "failed to read environment_file '{path_str}': {e}"
                    )));
                }
            }
        }

        for env_entry in &self.config.process.environment {
            if let Some((key, val)) = env_entry.split_once('=') {
                let key = key.trim();
                if !key.is_empty() {
                    env_map.insert(key.to_string(), val.to_string());
                }
            }
        }

        Ok(env_map)
    }

    fn build_command(
        &self,
        program: &str,
        raw_args: &[String],
        env_map: &BTreeMap<String, String>,
        main_pid: Option<u32>,
        run_as_root: bool,
        apply_limits: bool,
    ) -> Result<Command> {
        let mut effective_env = env_map.clone();
        if let Some(pid) = main_pid {
            effective_env.insert("MAINPID".to_string(), pid.to_string());
        }

        let has_env_files = !self.config.process.environment_file.is_empty();
        let (resolved_prog, resolved_args) =
            expand_command_and_args(program, raw_args, &effective_env, has_env_files);

        let log = self.open_log_file()?;
        let mut cmd = Command::new(&resolved_prog);
        cmd.args(&resolved_args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log));

        for (k, v) in &effective_env {
            cmd.env(k, v);
        }

        if !self.config.process.working_directory.trim().is_empty() {
            cmd.current_dir(&self.config.process.working_directory);
        }

        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            let creds = if run_as_root {
                ResolvedCredentials::default()
            } else {
                resolve_credentials(
                    self.config.process.user.as_deref(),
                    self.config.process.group.as_deref(),
                )?
            };
            let limits = if apply_limits {
                self.config.process.limits.clone()
            } else {
                None
            };

            unsafe {
                cmd.pre_exec(move || {
                    if let Some(ref lim) = limits {
                        apply_rlimits(lim)?;
                    }
                    if libc::setpgid(0, 0) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    apply_credentials(&creds)?;
                    Ok(())
                });
            }
        }

        Ok(cmd)
    }

    fn run_exec_command(
        &self,
        exec: &ExecCommand,
        env_map: &BTreeMap<String, String>,
        main_pid: Option<u32>,
    ) -> Result<()> {
        let mut cmd = self.build_command(
            &exec.command,
            &exec.args,
            env_map,
            main_pid,
            exec.run_as_root,
            false,
        )?;
        let status = match cmd.status() {
            Ok(s) => s,
            Err(e) => {
                if exec.ignore_failure {
                    return Ok(());
                }
                return Err(ServiceError::ExecFailed(format!(
                    "'{}' failed to spawn: {e}",
                    exec.command
                )));
            }
        };
        if !status.success() && !exec.ignore_failure {
            return Err(ServiceError::ExecFailed(format!(
                "'{}' exited with {status}",
                exec.command
            )));
        }
        Ok(())
    }

    fn spawn_main_simple(&mut self, env_map: &BTreeMap<String, String>) -> Result<()> {
        let mut cmd = self.build_command(
            &self.config.process.command,
            &self.config.process.args,
            env_map,
            None,
            false,
            true,
        )?;
        let child = cmd.spawn()?;
        self.state = ServiceState::Running { pid: child.id() };
        self.started_at = Some(Instant::now());
        self.child = Some(child);
        self.tracked_pid = None;
        Ok(())
    }

    fn run_main_oneshot(&mut self, env_map: &BTreeMap<String, String>) -> Result<()> {
        let mut cmd = self.build_command(
            &self.config.process.command,
            &self.config.process.args,
            env_map,
            None,
            false,
            true,
        )?;
        let status = cmd.status()?;
        if !status.success() {
            return Err(ServiceError::ExecFailed(format!(
                "oneshot '{}' exited with {status}",
                self.config.process.command
            )));
        }
        self.child = None;
        self.tracked_pid = None;
        if self.config.service.remain_after_exit.unwrap_or(false) {
            self.started_at = Some(Instant::now());
            self.state = ServiceState::ActiveExited;
        } else {
            self.started_at = None;
            self.state = ServiceState::Stopped;
        }
        Ok(())
    }

    fn spawn_main_forking(&mut self, env_map: &BTreeMap<String, String>) -> Result<()> {
        // Clean stale pid_file if it points to a dead PID
        if let Some(ref pid_path) = self.config.service.pid_file {
            if let Some(old_pid) = read_pid_file(pid_path) {
                if !is_pid_alive(old_pid) {
                    let _ = fs::remove_file(pid_path);
                }
            }
        }

        let mut cmd = self.build_command(
            &self.config.process.command,
            &self.config.process.args,
            env_map,
            None,
            false,
            true,
        )?;
        let mut spawner = cmd.spawn()?;
        let deadline = Instant::now() + FORK_SPAWNER_TIMEOUT;
        let exit_status = loop {
            if let Some(st) = spawner.try_wait()? {
                break st;
            }
            if Instant::now() >= deadline {
                let _ = Self::terminate_child(&mut spawner, Duration::from_secs(2));
                return Err(ServiceError::ExecFailed(format!(
                    "forking command '{}' did not exit within {}s",
                    self.config.process.command,
                    FORK_SPAWNER_TIMEOUT.as_secs()
                )));
            }
            sleep(Duration::from_millis(50));
        };

        if !exit_status.success() {
            return Err(ServiceError::ExecFailed(format!(
                "forking command '{}' exited with {exit_status}",
                self.config.process.command
            )));
        }

        if let Some(ref pid_path) = self.config.service.pid_file {
            let pid_deadline = Instant::now() + PID_FILE_WAIT_TIMEOUT;
            let pid = loop {
                if let Some(pid) = read_pid_file(pid_path) {
                    if is_pid_alive(pid) {
                        break pid;
                    }
                }
                if Instant::now() >= pid_deadline {
                    return Err(ServiceError::ExecFailed(format!(
                        "pid_file '{}' did not yield a live PID within {}s",
                        pid_path,
                        PID_FILE_WAIT_TIMEOUT.as_secs()
                    )));
                }
                sleep(Duration::from_millis(50));
            };
            self.child = None;
            self.tracked_pid = Some(pid);
            self.started_at = Some(Instant::now());
            self.state = ServiceState::Running { pid };
        } else {
            self.child = None;
            self.tracked_pid = None;
            self.started_at = Some(Instant::now());
            self.state = ServiceState::ActiveExited;
        }

        Ok(())
    }

    fn wait_for_readiness(
        &mut self,
        readiness: &ReadinessConfig,
        env_map: &BTreeMap<String, String>,
    ) -> Result<()> {
        let timeout = parse_duration(&readiness.timeout)?;
        let interval = parse_duration(&readiness.interval)?.max(Duration::from_millis(25));
        let deadline = Instant::now() + timeout;

        loop {
            // Fail fast if a long-running service died before becoming ready
            if self.config.service.service_type != ServiceType::Oneshot && !self.is_running() {
                return Err(ServiceError::ReadinessFailed(
                    "process exited before becoming ready".to_string(),
                ));
            }

            let tcp_ok = match &readiness.tcp {
                Some(addr) => check_tcp_ready(addr, Duration::from_millis(300)),
                None => true,
            };
            let path_ok = match &readiness.path {
                Some(p) => Path::new(p).exists(),
                None => true,
            };
            let cmd_ok = match &readiness.command {
                Some(cmd) => self.run_exec_command(cmd, env_map, self.id()).is_ok(),
                None => true,
            };

            if tcp_ok && path_ok && cmd_ok {
                return Ok(());
            }

            if Instant::now() >= deadline {
                return Err(ServiceError::ReadinessFailed(format!(
                    "timed out after {}",
                    readiness.timeout
                )));
            }
            sleep(interval);
        }
    }

    fn cleanup_stale_pid_file(&self, stopped_pid: u32) {
        if let Some(ref pid_path) = self.config.service.pid_file {
            if read_pid_file(pid_path) == Some(stopped_pid) {
                let _ = fs::remove_file(pid_path);
            }
        }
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

    fn terminate_child(child: &mut Child, timeout: Duration) -> io::Result<ExitStatus> {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }

        #[cfg(unix)]
        {
            let pid = child.id() as libc::pid_t;
            unsafe {
                libc::kill(-pid, libc::SIGTERM);
            }
            let deadline = Instant::now() + timeout;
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

    fn terminate_pid(pid: u32, timeout: Duration) {
        #[cfg(unix)]
        {
            let pid_t = pid as libc::pid_t;
            if !is_pid_alive(pid) {
                return;
            }
            unsafe {
                let pgid = libc::getpgid(pid_t);
                if pgid == pid_t {
                    libc::kill(-pid_t, libc::SIGTERM);
                } else {
                    libc::kill(pid_t, libc::SIGTERM);
                }
            }
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if !is_pid_alive(pid) {
                    return;
                }
                sleep(Duration::from_millis(50));
            }
            unsafe {
                let pgid = libc::getpgid(pid_t);
                if pgid == pid_t {
                    libc::kill(-pid_t, libc::SIGKILL);
                } else {
                    libc::kill(pid_t, libc::SIGKILL);
                }
            }
            let kill_deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < kill_deadline {
                if !is_pid_alive(pid) {
                    return;
                }
                sleep(Duration::from_millis(50));
            }
        }
    }
}

pub fn sanitize_log_name(name: &str) -> String {
    name.replace(['/', '\\'], "_")
}

fn check_tcp_ready(addr: &str, timeout: Duration) -> bool {
    let Ok(addrs) = addr.to_socket_addrs() else {
        return false;
    };
    for sock_addr in addrs {
        if TcpStream::connect_timeout(&sock_addr, timeout).is_ok() {
            return true;
        }
    }
    false
}

fn read_pid_file(path: &str) -> Option<u32> {
    let content = fs::read_to_string(path).ok()?;
    content
        .split_whitespace()
        .next()
        .and_then(|tok| tok.parse::<u32>().ok())
        .filter(|&pid| pid > 0)
}

enum PidState {
    Alive,
    Exited(Option<ExitStatus>),
}

#[cfg(unix)]
fn poll_pid_exit(pid: u32) -> PidState {
    use std::os::unix::process::ExitStatusExt;
    let pid_t = pid as libc::pid_t;
    let mut raw_status: libc::c_int = 0;
    let rc = unsafe { libc::waitpid(pid_t, &mut raw_status, libc::WNOHANG) };
    if rc == pid_t {
        return PidState::Exited(Some(ExitStatus::from_raw(raw_status)));
    }
    if rc == 0 {
        return PidState::Alive;
    }
    // ECHILD: not our direct child, fall back to kill(pid, 0) + zombie check
    if is_pid_alive_nonchild(pid_t) {
        PidState::Alive
    } else {
        PidState::Exited(None)
    }
}

#[cfg(unix)]
fn is_pid_alive(pid: u32) -> bool {
    let pid_t = pid as libc::pid_t;
    let mut raw_status: libc::c_int = 0;
    let rc = unsafe { libc::waitpid(pid_t, &mut raw_status, libc::WNOHANG) };
    if rc == pid_t {
        return false;
    }
    if rc == 0 {
        return true;
    }
    is_pid_alive_nonchild(pid_t)
}

#[cfg(unix)]
fn is_pid_alive_nonchild(pid_t: libc::pid_t) -> bool {
    let rc = unsafe { libc::kill(pid_t, 0) };
    if rc == -1 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(libc::EPERM) {
            return false;
        }
    }
    // On Linux, a zombie process still responds to kill(pid, 0); check /proc/<pid>/stat.
    if let Ok(stat) = fs::read_to_string(format!("/proc/{pid_t}/stat")) {
        if let Some(rparen) = stat.rfind(')') {
            let after = stat[rparen + 1..].trim_start();
            if after.starts_with('Z') || after.starts_with('X') {
                return false;
            }
        }
    }
    true
}

fn resolve_runtime_dir_path(rd: &RuntimeDirectoryConfig) -> Result<PathBuf> {
    let trimmed = rd.path.trim();
    if trimmed.is_empty() || trimmed.split('/').any(|seg| seg == "..") {
        return Err(ServiceError::InvalidConfig(format!(
            "invalid runtime_directory path '{}'",
            rd.path
        )));
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        Ok(p.to_path_buf())
    } else {
        Ok(Path::new("/run").join(p))
    }
}

fn parse_octal_mode(mode_str: &str) -> Result<u32> {
    let s = mode_str.trim().trim_start_matches("0o");
    u32::from_str_radix(s, 8)
        .map_err(|_| ServiceError::InvalidConfig(format!("invalid octal mode '{mode_str}'")))
}

pub fn parse_env_file_content(content: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let body = trimmed
            .strip_prefix("export ")
            .map(str::trim_start)
            .unwrap_or(trimmed);
        let Some((raw_key, raw_val)) = body.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        if key.is_empty() {
            continue;
        }
        let val = unquote_env_value(raw_val.trim());
        out.push((key.to_string(), val));
    }
    out
}

fn unquote_env_value(raw: &str) -> String {
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let inner = &raw[1..raw.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        out
    } else if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        raw[1..raw.len() - 1].to_string()
    } else {
        raw.to_string()
    }
}

fn is_shell_program(program: &str) -> bool {
    let base = Path::new(program)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(program);
    matches!(base, "sh" | "bash" | "dash" | "ash" | "zsh")
}

fn expand_command_and_args(
    program: &str,
    raw_args: &[String],
    env_map: &BTreeMap<String, String>,
    has_env_files: bool,
) -> (String, Vec<String>) {
    if is_shell_program(program) {
        return (program.to_string(), raw_args.to_vec());
    }

    let resolved_prog = expand_inline_vars(program, env_map, has_env_files);
    let mut resolved_args = Vec::with_capacity(raw_args.len());

    for arg in raw_args {
        // Standalone systemd-style $VAR performs word splitting (e.g. $DAEMON_ARGS)
        if let Some(var_name) = arg.strip_prefix('$') {
            if !var_name.is_empty()
                && var_name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                if let Some(val) = env_map.get(var_name) {
                    resolved_args.extend(split_shell_words(val));
                    continue;
                } else if has_env_files {
                    // Unset variable from optional EnvironmentFile expands to no arguments
                    continue;
                }
            }
        }

        let expanded = expand_inline_vars(arg, env_map, has_env_files);
        resolved_args.push(expanded);
    }

    (resolved_prog, resolved_args)
}

fn expand_inline_vars(
    input: &str,
    env_map: &BTreeMap<String, String>,
    drop_unknown: bool,
) -> String {
    if !input.contains('$') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && i + 1 < chars.len() {
            if chars[i + 1] == '$' {
                out.push('$');
                i += 2;
                continue;
            }
            if chars[i + 1] == '{' {
                if let Some(end) = chars[i + 2..].iter().position(|&c| c == '}') {
                    let var_name: String = chars[i + 2..i + 2 + end].iter().collect();
                    if let Some(val) = env_map.get(&var_name) {
                        out.push_str(val);
                    } else if !drop_unknown {
                        out.push_str(&format!("${{{var_name}}}"));
                    }
                    i += 3 + end;
                    continue;
                }
            } else if chars[i + 1].is_ascii_alphabetic() || chars[i + 1] == '_' {
                let mut j = i + 1;
                while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                    j += 1;
                }
                let var_name: String = chars[i + 1..j].iter().collect();
                if let Some(val) = env_map.get(&var_name) {
                    out.push_str(val);
                } else if !drop_unknown {
                    out.push('$');
                    out.push_str(&var_name);
                }
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

#[cfg(unix)]
fn apply_rlimits(limits: &LimitsConfig) -> io::Result<()> {
    if let Some(ref v) = limits.nofile {
        set_single_rlimit(libc::RLIMIT_NOFILE, v)?;
    }
    if let Some(ref v) = limits.nproc {
        set_single_rlimit(libc::RLIMIT_NPROC, v)?;
    }
    if let Some(ref v) = limits.memlock {
        set_single_rlimit(libc::RLIMIT_MEMLOCK, v)?;
    }
    if let Some(ref v) = limits.core {
        set_single_rlimit(libc::RLIMIT_CORE, v)?;
    }
    if let Some(ref v) = limits.stack {
        set_single_rlimit(libc::RLIMIT_STACK, v)?;
    }
    Ok(())
}

#[cfg(all(unix, target_os = "linux", target_env = "gnu"))]
type RlimitResource = libc::__rlimit_resource_t;

#[cfg(all(unix, not(all(target_os = "linux", target_env = "gnu"))))]
type RlimitResource = libc::c_int;

#[cfg(unix)]
fn set_single_rlimit(resource: RlimitResource, value: &LimitValue) -> io::Result<()> {
    let (mut soft, mut hard) = match value {
        LimitValue::Infinity => (libc::RLIM_INFINITY, libc::RLIM_INFINITY),
        LimitValue::Value(v) => (*v as libc::rlim_t, *v as libc::rlim_t),
        LimitValue::SoftHard { soft, hard } => (*soft as libc::rlim_t, *hard as libc::rlim_t),
    };
    // On Linux, RLIMIT_NOFILE cannot be set to RLIM_INFINITY (kernel returns EPERM even as root);
    // cap to /proc/sys/fs/nr_open (typically 1048576), matching systemd behavior.
    if resource == libc::RLIMIT_NOFILE && (soft == libc::RLIM_INFINITY || hard == libc::RLIM_INFINITY) {
        let nr_open: libc::rlim_t = 1_048_576;
        if soft == libc::RLIM_INFINITY {
            soft = nr_open;
        }
        if hard == libc::RLIM_INFINITY {
            hard = nr_open;
        }
    }
    let desired = libc::rlimit {
        rlim_cur: soft,
        rlim_max: hard,
    };
    let rc = unsafe { libc::setrlimit(resource, &desired) };
    if rc == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    // If unprivileged and desired hard limit exceeds current rlim_max, clamp to current rlim_max.
    if err.raw_os_error() == Some(libc::EPERM) && unsafe { libc::geteuid() } != 0 {
        let mut current = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        if unsafe { libc::getrlimit(resource, &mut current) } == 0 {
            let clamped = libc::rlimit {
                rlim_cur: soft.min(current.rlim_max),
                rlim_max: current.rlim_max,
            };
            if unsafe { libc::setrlimit(resource, &clamped) } == 0 {
                return Ok(());
            }
        }
    }
    Err(err)
}

#[cfg(unix)]
#[derive(Default, Clone)]
struct ResolvedCredentials {
    uid: Option<u32>,
    gid: Option<u32>,
    supplementary_groups: Option<Vec<libc::gid_t>>,
}

#[cfg(unix)]
fn apply_credentials(creds: &ResolvedCredentials) -> io::Result<()> {
    let euid = unsafe { libc::geteuid() };
    let egid = unsafe { libc::getegid() };

    if euid == 0 {
        if let Some(ref groups) = creds.supplementary_groups {
            if unsafe { libc::setgroups(groups.len(), groups.as_ptr()) } == -1 {
                return Err(io::Error::last_os_error());
            }
        }
    }

    if let Some(gid) = creds.gid {
        if euid == 0 || gid != egid {
            if unsafe { libc::setgid(gid) } == -1 {
                return Err(io::Error::last_os_error());
            }
        }
    }

    if let Some(uid) = creds.uid {
        if euid == 0 || uid != euid {
            if unsafe { libc::setuid(uid) } == -1 {
                return Err(io::Error::last_os_error());
            }
        }
    }

    Ok(())
}

#[cfg(unix)]
fn resolve_credentials(user: Option<&str>, group: Option<&str>) -> Result<ResolvedCredentials> {
    let user = user.map(str::trim).filter(|s| !s.is_empty());
    let group = group.map(str::trim).filter(|s| !s.is_empty());

    let (uid, user_primary_gid, username) = match user {
        Some(u) => {
            if let Ok(parsed_uid) = u.parse::<u32>() {
                let info = lookup_passwd_by_uid(parsed_uid);
                let (pgid, uname) = match info {
                    Some((gid, name)) => (Some(gid), Some(name)),
                    None => (None, None),
                };
                (Some(parsed_uid), pgid, uname)
            } else {
                let (uid, gid) = lookup_passwd_by_name(u)?;
                (Some(uid), Some(gid), Some(u.to_string()))
            }
        }
        None => (None, None, None),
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

    let supplementary_groups = match (&username, gid) {
        (Some(uname), Some(primary)) => Some(lookup_supplementary_groups(uname, primary)?),
        _ => None,
    };

    Ok(ResolvedCredentials {
        uid,
        gid,
        supplementary_groups,
    })
}

#[cfg(unix)]
pub fn lookup_supplementary_groups(username: &str, primary_gid: u32) -> Result<Vec<libc::gid_t>> {
    use std::ffi::CString;
    let c_name = CString::new(username)
        .map_err(|_| ServiceError::InvalidConfig(format!("invalid user name '{username}'")))?;

    let mut ngroups: libc::c_int = 32;
    let mut groups: Vec<libc::gid_t> = vec![0; ngroups as usize];

    let rc = unsafe {
        libc::getgrouplist(
            c_name.as_ptr(),
            primary_gid as libc::gid_t,
            groups.as_mut_ptr(),
            &mut ngroups,
        )
    };

    if rc == -1 && ngroups > 0 {
        groups.resize(ngroups as usize, 0);
        let rc2 = unsafe {
            libc::getgrouplist(
                c_name.as_ptr(),
                primary_gid as libc::gid_t,
                groups.as_mut_ptr(),
                &mut ngroups,
            )
        };
        if rc2 == -1 {
            return Err(ServiceError::InvalidConfig(format!(
                "failed to resolve supplementary groups for '{username}'"
            )));
        }
    }

    let len = (ngroups.max(0) as usize).min(groups.len());
    groups.truncate(len);
    if !groups.contains(&(primary_gid as libc::gid_t)) {
        groups.push(primary_gid as libc::gid_t);
    }
    Ok(groups)
}

#[cfg(unix)]
fn lookup_passwd_by_name(name: &str) -> Result<(u32, u32)> {
    use std::ffi::CString;
    let c_name = CString::new(name)
        .map_err(|_| ServiceError::InvalidConfig(format!("invalid user name '{name}'")))?;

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
            return Err(ServiceError::InvalidConfig(format!("unknown user '{name}'")));
        }

        let pwd = unsafe { pwd.assume_init() };
        return Ok((pwd.pw_uid, pwd.pw_gid));
    }
}

#[cfg(unix)]
fn lookup_passwd_by_uid(uid: u32) -> Option<(u32, String)> {
    use std::ffi::CStr;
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
        let uname = unsafe { CStr::from_ptr(pwd.pw_name) }
            .to_string_lossy()
            .into_owned();
        return Some((pwd.pw_gid, uname));
    }
}

#[cfg(unix)]
fn lookup_group_by_name(name: &str) -> Result<u32> {
    use std::ffi::CString;
    let c_name = CString::new(name)
        .map_err(|_| ServiceError::InvalidConfig(format!("invalid group name '{name}'")))?;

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
