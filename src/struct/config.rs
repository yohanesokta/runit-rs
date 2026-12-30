use serde::{Deserialize, Deserializer, Serialize, Serializer};

// Single source of truth for runit-rs service YAML configuration.
// All new fields are optional with sensible defaults so legacy YAML files remain valid.

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Config {
    pub version: u32,
    pub service: ServiceConfig,
    pub process: ProcessConfig,
    #[serde(default)]
    pub restart: RestartConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ServiceType {
    #[default]
    Simple,
    Oneshot,
    Forking,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ServiceConfig {
    pub name: String,
    #[serde(default)]
    pub startup: bool,
    #[serde(default, rename = "type", skip_serializing_if = "is_default_service_type")]
    pub service_type: ServiceType,
    #[serde(default)]
    pub after: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remain_after_exit: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readiness: Option<ReadinessConfig>,
}

fn is_default_service_type(t: &ServiceType) -> bool {
    *t == ServiceType::Simple
}

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExecCommand {
    pub command: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub ignore_failure: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub run_as_root: bool,
}

impl<'de> Deserialize<'de> for ExecCommand {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawExec {
            Str(String),
            Map {
                command: String,
                #[serde(default)]
                args: Vec<String>,
                #[serde(default)]
                ignore_failure: bool,
                #[serde(default)]
                run_as_root: bool,
            },
        }

        match RawExec::deserialize(deserializer)? {
            RawExec::Str(s) => {
                let mut trimmed = s.trim();
                let mut ignore_failure = false;
                let mut run_as_root = false;
                while let Some(first) = trimmed.chars().next() {
                    match first {
                        '-' => {
                            ignore_failure = true;
                            trimmed = &trimmed[1..];
                        }
                        '+' => {
                            run_as_root = true;
                            trimmed = &trimmed[1..];
                        }
                        '@' | '!' => {
                            trimmed = &trimmed[1..];
                        }
                        _ => break,
                    }
                }
                let mut parts = split_shell_words(trimmed.trim());
                if parts.is_empty() {
                    return Err(serde::de::Error::custom("exec command string is empty"));
                }
                let command = parts.remove(0);
                Ok(ExecCommand {
                    command,
                    args: parts,
                    ignore_failure,
                    run_as_root,
                })
            }
            RawExec::Map {
                command,
                args,
                ignore_failure,
                run_as_root,
            } => Ok(ExecCommand {
                command,
                args,
                ignore_failure,
                run_as_root,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuntimeDirectoryConfig {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

impl<'de> Deserialize<'de> for RuntimeDirectoryConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawRuntimeDir {
            Str(String),
            Map {
                path: String,
                #[serde(default, deserialize_with = "deserialize_opt_string_or_int")]
                mode: Option<String>,
                #[serde(default, deserialize_with = "deserialize_opt_string_or_int")]
                user: Option<String>,
                #[serde(default, deserialize_with = "deserialize_opt_string_or_int")]
                group: Option<String>,
            },
        }

        match RawRuntimeDir::deserialize(deserializer)? {
            RawRuntimeDir::Str(path) => Ok(RuntimeDirectoryConfig {
                path,
                mode: None,
                user: None,
                group: None,
            }),
            RawRuntimeDir::Map {
                path,
                mode,
                user,
                group,
            } => Ok(RuntimeDirectoryConfig {
                path,
                mode,
                user,
                group,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LimitValue {
    Infinity,
    Value(u64),
    SoftHard { soft: u64, hard: u64 },
}

impl Serialize for LimitValue {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Infinity => serializer.serialize_str("infinity"),
            Self::Value(v) => serializer.serialize_u64(*v),
            Self::SoftHard { soft, hard } => serializer.serialize_str(&format!("{soft}:{hard}")),
        }
    }
}

impl<'de> Deserialize<'de> for LimitValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawLimit {
            Int(u64),
            Str(String),
        }

        match RawLimit::deserialize(deserializer)? {
            RawLimit::Int(n) => Ok(Self::Value(n)),
            RawLimit::Str(s) => Self::parse(&s).map_err(serde::de::Error::custom),
        }
    }
}

impl LimitValue {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("infinity") || s.eq_ignore_ascii_case("unlimited") {
            return Ok(Self::Infinity);
        }
        if let Some((soft_str, hard_str)) = s.split_once(':') {
            let soft = parse_limit_number(soft_str.trim())?;
            let hard = parse_limit_number(hard_str.trim())?;
            return Ok(Self::SoftHard { soft, hard });
        }
        Ok(Self::Value(parse_limit_number(s)?))
    }
}

fn parse_limit_number(s: &str) -> Result<u64, String> {
    if s.eq_ignore_ascii_case("infinity") || s.eq_ignore_ascii_case("unlimited") {
        return Ok(u64::MAX);
    }
    let s = s.trim();
    if let Some(num) = s.strip_suffix('K').or_else(|| s.strip_suffix('k')) {
        return num
            .trim()
            .parse::<u64>()
            .map(|n| n.saturating_mul(1024))
            .map_err(|_| format!("invalid limit value '{s}'"));
    }
    if let Some(num) = s.strip_suffix('M').or_else(|| s.strip_suffix('m')) {
        return num
            .trim()
            .parse::<u64>()
            .map(|n| n.saturating_mul(1024 * 1024))
            .map_err(|_| format!("invalid limit value '{s}'"));
    }
    if let Some(num) = s.strip_suffix('G').or_else(|| s.strip_suffix('g')) {
        return num
            .trim()
            .parse::<u64>()
            .map(|n| n.saturating_mul(1024 * 1024 * 1024))
            .map_err(|_| format!("invalid limit value '{s}'"));
    }
    s.parse::<u64>()
        .map_err(|_| format!("invalid limit value '{s}'"))
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
pub struct LimitsConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nofile: Option<LimitValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nproc: Option<LimitValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memlock: Option<LimitValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub core: Option<LimitValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack: Option<LimitValue>,
}

impl LimitsConfig {
    pub fn is_empty(&self) -> bool {
        self.nofile.is_none()
            && self.nproc.is_none()
            && self.memlock.is_none()
            && self.core.is_none()
            && self.stack.is_none()
    }
}

fn default_readiness_timeout() -> String {
    "15s".to_string()
}

fn default_readiness_interval() -> String {
    "200ms".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ReadinessConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<ExecCommand>,
    #[serde(default = "default_readiness_timeout")]
    pub timeout: String,
    #[serde(default = "default_readiness_interval")]
    pub interval: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ProcessConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub working_directory: String,
    #[serde(default)]
    pub environment: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub environment_file: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string_or_int"
    )]
    pub user: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string_or_int"
    )]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runtime_directory: Vec<RuntimeDirectoryConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<LimitsConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exec_start_pre: Vec<ExecCommand>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exec_start_post: Vec<ExecCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exec_stop: Option<ExecCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exec_reload: Option<ExecCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_timeout: Option<String>,
}

fn deserialize_opt_string_or_int<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StringOrInt {
        Str(String),
        Int(u64),
    }

    match Option::<StringOrInt>::deserialize(deserializer)? {
        None => Ok(None),
        Some(StringOrInt::Str(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        Some(StringOrInt::Int(n)) => Ok(Some(n.to_string())),
    }
}

fn default_restart_policy() -> String {
    "no".to_string()
}

fn default_restart_delay() -> String {
    "3s".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct RestartConfig {
    #[serde(default = "default_restart_policy")]
    pub policy: String,
    #[serde(default = "default_restart_delay")]
    pub delay: String,
    #[serde(default)]
    pub max_retries: u32,
}

impl Default for RestartConfig {
    fn default() -> Self {
        Self {
            policy: default_restart_policy(),
            delay: default_restart_delay(),
            max_retries: 0,
        }
    }
}

impl Config {
    pub fn is_template(&self) -> bool {
        self.service.name.ends_with('@')
    }

    /// Instantiate a template config (e.g. `postgresql@`) with a concrete instance name
    /// (e.g. `17-main`), expanding `%i`, `%I`, `%n`, `%p`, `%%`.
    pub fn instantiate(&self, instance: &str) -> Config {
        let prefix = self
            .service
            .name
            .strip_suffix('@')
            .unwrap_or(&self.service.name);
        let full_name = format!("{prefix}@{instance}");
        let unescaped = unescape_instance(instance);

        let expand = |s: &str| expand_specifiers(s, prefix, instance, &unescaped, &full_name);
        let expand_exec = |cmd: &ExecCommand| ExecCommand {
            command: expand(&cmd.command),
            args: cmd.args.iter().map(|a| expand(a)).collect(),
            ignore_failure: cmd.ignore_failure,
            run_as_root: cmd.run_as_root,
        };

        let mut cfg = self.clone();
        cfg.service.name = full_name.clone();
        cfg.service.after = cfg.service.after.iter().map(|s| expand(s)).collect();
        cfg.service.requires = cfg.service.requires.iter().map(|s| expand(s)).collect();
        cfg.service.pid_file = cfg.service.pid_file.as_deref().map(&expand);
        cfg.service.readiness = cfg.service.readiness.as_ref().map(|r| ReadinessConfig {
            tcp: r.tcp.as_deref().map(&expand),
            path: r.path.as_deref().map(&expand),
            command: r.command.as_ref().map(&expand_exec),
            timeout: r.timeout.clone(),
            interval: r.interval.clone(),
        });

        cfg.process.command = expand(&cfg.process.command);
        cfg.process.args = cfg.process.args.iter().map(|a| expand(a)).collect();
        cfg.process.working_directory = expand(&cfg.process.working_directory);
        cfg.process.environment = cfg.process.environment.iter().map(|e| expand(e)).collect();
        cfg.process.environment_file = cfg
            .process
            .environment_file
            .iter()
            .map(|e| expand(e))
            .collect();
        cfg.process.user = cfg.process.user.as_deref().map(&expand);
        cfg.process.group = cfg.process.group.as_deref().map(&expand);
        cfg.process.runtime_directory = cfg
            .process
            .runtime_directory
            .iter()
            .map(|rd| RuntimeDirectoryConfig {
                path: expand(&rd.path),
                mode: rd.mode.clone(),
                user: rd.user.as_deref().map(&expand),
                group: rd.group.as_deref().map(&expand),
            })
            .collect();
        cfg.process.exec_start_pre = cfg.process.exec_start_pre.iter().map(&expand_exec).collect();
        cfg.process.exec_start_post = cfg
            .process
            .exec_start_post
            .iter()
            .map(&expand_exec)
            .collect();
        cfg.process.exec_stop = cfg.process.exec_stop.as_ref().map(&expand_exec);
        cfg.process.exec_reload = cfg.process.exec_reload.as_ref().map(&expand_exec);

        cfg
    }

    /// Validate config semantics (shared between runit-rs and sysvi).
    pub fn validate(&self) -> Result<(), String> {
        if self.version == 0 {
            return Err("version must be >= 1".to_string());
        }

        let svc_name = self.service.name.trim();
        if svc_name.is_empty()
            || svc_name != self.service.name
            || svc_name.contains('/')
            || svc_name.contains('\\')
            || svc_name.contains("..")
        {
            return Err("service.name must be a valid non-empty identifier".to_string());
        }

        if self.process.command.trim().is_empty() {
            return Err("process.command must not be empty".to_string());
        }

        match self.restart.policy.trim().to_lowercase().as_str() {
            "no" | "never" | "always" | "on-failure" | "on_failure" => {}
            other => {
                return Err(format!(
                    "unknown restart.policy '{other}' (expected: no | never | always | on-failure)"
                ));
            }
        }

        if !is_valid_duration_str(&self.restart.delay) {
            return Err(format!("invalid restart.delay '{}'", self.restart.delay));
        }

        if let Some(ref st) = self.process.stop_timeout {
            if !is_valid_duration_str(st) {
                return Err(format!("invalid process.stop_timeout '{st}'"));
            }
        }

        for env in &self.process.environment {
            if !env.contains('=') {
                return Err(format!(
                    "environment entry '{env}' must be in KEY=VALUE format"
                ));
            }
        }

        for rd in &self.process.runtime_directory {
            let p = rd.path.trim();
            if p.is_empty() || p.split('/').any(|seg| seg == "..") {
                return Err(format!("invalid runtime_directory path '{}'", rd.path));
            }
            if let Some(ref mode) = rd.mode {
                let m = mode.trim();
                if u32::from_str_radix(m.trim_start_matches("0o"), 8).is_err() {
                    return Err(format!("invalid runtime_directory mode '{mode}'"));
                }
            }
        }

        for (label, cmd) in self
            .process
            .exec_start_pre
            .iter()
            .map(|c| ("exec_start_pre", c))
            .chain(
                self.process
                    .exec_start_post
                    .iter()
                    .map(|c| ("exec_start_post", c)),
            )
            .chain(self.process.exec_stop.iter().map(|c| ("exec_stop", c)))
            .chain(self.process.exec_reload.iter().map(|c| ("exec_reload", c)))
        {
            if cmd.command.trim().is_empty() {
                return Err(format!("{label}.command must not be empty"));
            }
        }

        if let Some(ref r) = self.service.readiness {
            if r.tcp.is_none() && r.path.is_none() && r.command.is_none() {
                return Err(
                    "service.readiness must specify at least one of tcp, path, or command"
                        .to_string(),
                );
            }
            if !is_valid_duration_str(&r.timeout) {
                return Err(format!("invalid readiness.timeout '{}'", r.timeout));
            }
            if !is_valid_duration_str(&r.interval) {
                return Err(format!("invalid readiness.interval '{}'", r.interval));
            }
            if let Some(ref cmd) = r.command {
                if cmd.command.trim().is_empty() {
                    return Err("readiness.command.command must not be empty".to_string());
                }
            }
        }

        Ok(())
    }
}

pub fn is_valid_duration_str(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() {
        return false;
    }
    let num = if let Some(n) = s.strip_suffix("ms") {
        n
    } else if let Some(n) = s.strip_suffix('s') {
        n
    } else if let Some(n) = s.strip_suffix('m') {
        n
    } else if let Some(n) = s.strip_suffix('h') {
        n
    } else {
        s
    };
    num.trim().parse::<u64>().is_ok()
}

pub fn unescape_instance(instance: &str) -> String {
    instance.replace('-', "/")
}

pub fn expand_specifiers(
    input: &str,
    prefix: &str,
    instance: &str,
    unescaped: &str,
    full_name: &str,
) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            match chars.peek().copied() {
                Some('i') => {
                    chars.next();
                    out.push_str(instance);
                }
                Some('I') => {
                    chars.next();
                    out.push_str(unescaped);
                }
                Some('n') | Some('N') => {
                    chars.next();
                    out.push_str(full_name);
                }
                Some('p') | Some('P') => {
                    chars.next();
                    out.push_str(prefix);
                }
                Some('%') => {
                    chars.next();
                    out.push('%');
                }
                _ => out.push('%'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn split_shell_words(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some('"') if ch == '\\' => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            Some(_) => current.push(ch),
            None if ch == '\\' => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            None => current.push(ch),
        }
    }

    if !current.is_empty() {
        parts.push(current);
    }
    parts
}
