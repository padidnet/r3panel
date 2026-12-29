//! Long-running app validation and pure unit generation helpers.
//!
//! Commands are parsed into argv tokens and executed directly by systemd
//! `ExecStart` (never `/bin/sh -c`). Executables must live under the owning
//! user's home or an approved system prefix.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path};

use crate::config::Config;
use crate::names;

/// Supported app runtime labels.
pub const RUNTIMES: &[&str] = &["python", "node", "lua", "binary", "custom", "php"];
/// Systemd restart policy used for generated app worker units.
pub const APP_RESTART_POLICY: &str = "always";
/// Delay between automatic app worker restarts (seconds).
pub const APP_RESTART_SECONDS: u32 = 3;
/// Maximum Composer deployment runtime (seconds).
pub const DEPLOY_TIMEOUT_SECONDS: u32 = 900;
/// Maximum stored deployment output characters.
pub const DEPLOY_OUTPUT_LIMIT: usize = 8000;
/// Maximum stored app log tail characters for panel diagnostics/log reads.
pub const APP_LOG_TAIL_CHARS: usize = 12000;

/// App validation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppError {
    /// Invalid app slug.
    Name,
    /// Invalid runtime label.
    Runtime(String),
    /// Invalid relative working directory.
    WorkingDir,
    /// Invalid command/executable.
    Command(String),
    /// Invalid environment JSON.
    Env(String),
    /// Invalid port.
    Port,
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name => write!(
                f,
                "app name must be 1-32 lowercase letters, digits, `_` or `-`, starting with a letter or digit"
            ),
            Self::Runtime(value) => write!(
                f,
                "app runtime `{value}` must be one of python, node, lua, binary, custom, php"
            ),
            Self::WorkingDir => write!(
                f,
                "working_dir must be `.` or a relative path under the user home"
            ),
            Self::Command(message) => write!(f, "invalid app command: {message}"),
            Self::Env(message) => write!(f, "invalid app environment: {message}"),
            Self::Port => write!(f, "app port must be between 1024 and 65535"),
        }
    }
}

impl std::error::Error for AppError {}

/// Validate and normalize an app slug.
pub fn validate_name(value: &str) -> Result<String, AppError> {
    let name = value.trim();
    let bytes = name.as_bytes();
    if !(1..=32).contains(&name.len())
        || !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit()
        || !bytes.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
    {
        return Err(AppError::Name);
    }
    Ok(name.to_string())
}

/// Validate an app runtime.
pub fn validate_runtime(value: &str) -> Result<String, AppError> {
    let runtime = value.trim();
    if RUNTIMES.contains(&runtime) {
        Ok(runtime.to_string())
    } else {
        Err(AppError::Runtime(runtime.to_string()))
    }
}

/// Validate and normalize a relative working directory (`"."` allowed).
pub fn validate_working_dir(value: &str) -> Result<String, AppError> {
    let dir = value.trim();
    if dir.is_empty() || dir.len() > 512 || dir == "." {
        return if dir == "." || dir.is_empty() {
            Ok(".".to_string())
        } else {
            Err(AppError::WorkingDir)
        };
    }
    if dir.starts_with('/') || dir.ends_with('/') || dir.contains("//") {
        return Err(AppError::WorkingDir);
    }
    for component in dir.split('/') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || !component
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        {
            return Err(AppError::WorkingDir);
        }
    }
    Ok(dir.to_string())
}

/// Validate a TCP port usable for an app or domain target.
pub fn validate_port(port: i64) -> Result<u16, AppError> {
    if (1024..=65_535).contains(&port) {
        Ok(port as u16)
    } else {
        Err(AppError::Port)
    }
}

/// Resolve the configured PHP CLI binary for one user PHP version.
pub fn php_cli_bin(config: &Config, php_version: &str) -> Result<String, AppError> {
    if !config
        .php_versions
        .iter()
        .any(|version| version == php_version)
    {
        return Err(AppError::Command(format!(
            "PHP version {php_version} is not configured"
        )));
    }
    let binary = config.php_cli_bin.replace("{version}", php_version);
    if binary.is_empty()
        || !binary.starts_with('/')
        || binary.len() > 4096
        || binary.chars().any(|ch| ch.is_control() || ch == '\0')
    {
        return Err(AppError::Command(
            "configured PHP CLI binary must be an absolute path".to_string(),
        ));
    }
    let name = Path::new(&binary)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if is_shell_name(name) {
        return Err(AppError::Command(
            "shell executables are not allowed; run the interpreter/program directly".to_string(),
        ));
    }
    Ok(binary)
}

fn is_shell_name(name: &str) -> bool {
    matches!(
        name,
        "sh" | "bash" | "dash" | "zsh" | "ksh" | "fish" | "csh" | "tcsh"
    )
}

/// Validate and resolve a PHP runtime worker command against the configured
/// PHP CLI binary. `php` is accepted as a portable alias for the configured
/// versioned CLI; the resulting argv always executes the configured binary.
pub fn app_argv_for(
    username: &str,
    user_root: &Path,
    runtime: &str,
    command: &str,
    php_bin: Option<&str>,
) -> Result<Vec<String>, AppError> {
    let mut tokens = tokenize_command(command)?;
    if runtime == "php" {
        let Some(php_bin) = php_bin else {
            return Err(AppError::Command(
                "php runtime requires a configured PHP CLI binary".to_string(),
            ));
        };
        if !php_bin.starts_with('/') || php_bin.chars().any(|ch| ch.is_control() || ch == '\0') {
            return Err(AppError::Command(
                "configured PHP CLI binary must be an absolute path".to_string(),
            ));
        }
        let php_name = Path::new(php_bin)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if is_shell_name(php_name) {
            return Err(AppError::Command(
                "shell executables are not allowed".to_string(),
            ));
        }
        let first = tokens[0].as_str();
        if first != "php" && first != php_name && first != php_bin {
            return Err(AppError::Command(format!(
                "php runtime command must start with `php` or `{php_name}`"
            )));
        }
        tokens[0] = php_bin.to_string();
        return Ok(tokens);
    }
    let executable = resolve_executable(username, user_root, &tokens[0])?;
    tokens[0] = executable;
    Ok(tokens)
}

/// Parsed `systemctl show` properties for one app unit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnitStatus {
    /// systemd `ActiveState`.
    pub state: String,
    /// systemd `SubState`.
    pub sub_state: String,
    /// systemd `MainPID`.
    pub pid: u32,
    /// systemd `NRestarts`.
    pub restarts: u32,
    /// systemd `Result`.
    pub result: String,
    /// systemd `ExecMainStatus`.
    pub exit_code: i32,
    /// systemd `MemoryCurrent`.
    pub memory_bytes: u64,
    /// systemd `TasksCurrent`.
    pub tasks: u64,
}

/// Parse `systemctl show` key=value output for app worker diagnostics.
pub fn parse_systemctl_show(output: &str) -> UnitStatus {
    let mut status = UnitStatus {
        state: "unknown".to_string(),
        ..UnitStatus::default()
    };
    for line in output.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "ActiveState" if !value.is_empty() => {
                status.state = value.chars().take(32).collect();
            }
            "SubState" => status.sub_state = value.chars().take(64).collect(),
            "MainPID" => status.pid = value.parse().unwrap_or(0),
            "NRestarts" => status.restarts = value.parse().unwrap_or(0),
            "Result" => status.result = value.chars().take(64).collect(),
            "ExecMainStatus" => status.exit_code = value.parse().unwrap_or(0),
            "MemoryCurrent" => status.memory_bytes = value.parse().unwrap_or(0),
            "TasksCurrent" => status.tasks = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    status
}

/// Bound helper deployment/status output to the newest `max_chars` characters.
pub fn tail_chars(input: &str, max_chars: usize) -> String {
    let count = input.chars().count();
    if count <= max_chars {
        return input.to_string();
    }
    input.chars().skip(count - max_chars).collect()
}

/// Tokenize a command like a minimal shell (quotes/escapes, no expansions).
pub fn tokenize_command(command: &str) -> Result<Vec<String>, AppError> {
    let text = command.trim();
    if text.is_empty() || text.len() > 1024 {
        return Err(AppError::Command("must be 1-1024 bytes".to_string()));
    }
    if text.chars().any(|ch| ch.is_control()) {
        return Err(AppError::Command(
            "control characters are not allowed".to_string(),
        ));
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut started = false;
    for ch in text.chars() {
        if escaped {
            if ch == '\n' || ch == '\r' {
                return Err(AppError::Command("invalid escape".to_string()));
            }
            current.push(ch);
            escaped = false;
            started = true;
            continue;
        }
        match quote {
            Some(q) => {
                if ch == '\\' && q == '"' {
                    escaped = true;
                } else if ch == q {
                    quote = None;
                } else {
                    current.push(ch);
                }
                started = true;
            }
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    started = true;
                }
                '\\' => {
                    escaped = true;
                    started = true;
                }
                c if c.is_whitespace() => {
                    if started {
                        tokens.push(std::mem::take(&mut current));
                        started = false;
                    }
                }
                c => {
                    current.push(c);
                    started = true;
                }
            },
        }
    }
    if escaped || quote.is_some() {
        return Err(AppError::Command(
            "unterminated quote or escape".to_string(),
        ));
    }
    if started {
        tokens.push(current);
    }
    if tokens.is_empty() {
        return Err(AppError::Command("executable is required".to_string()));
    }
    if tokens.len() > 128 {
        return Err(AppError::Command("too many arguments".to_string()));
    }
    if tokens
        .iter()
        .any(|token| token.len() > 4096 || token.contains('\0'))
    {
        return Err(AppError::Command("argument is too long".to_string()));
    }
    Ok(tokens)
}

fn cleaned_absolute(path: &str) -> Option<Vec<String>> {
    if !path.starts_with('/') {
        return None;
    }
    let mut parts = Vec::new();
    for component in Path::new(path).components() {
        match component {
            Component::RootDir => {}
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::CurDir | Component::ParentDir | Component::Prefix(_) => return None,
        }
    }
    Some(parts)
}

fn path_under(parts: &[String], prefix: &[String]) -> bool {
    parts.len() >= prefix.len() && parts.iter().zip(prefix).all(|(left, right)| left == right)
}

/// Resolve the executable token to an absolute approved path.
pub fn resolve_executable(
    username: &str,
    user_root: &Path,
    token: &str,
) -> Result<String, AppError> {
    if token.is_empty() || token.len() > 4096 || token.chars().any(|ch| ch.is_control()) {
        return Err(AppError::Command("executable is invalid".to_string()));
    }
    let shell_name = token.rsplit('/').next().is_some_and(is_shell_name);
    if shell_name {
        return Err(AppError::Command(
            "shell executables are not allowed; run the interpreter/program directly".to_string(),
        ));
    }
    if token.starts_with('/') {
        let Some(parts) = cleaned_absolute(token) else {
            return Err(AppError::Command(
                "executable path must not contain `.` or `..`".to_string(),
            ));
        };
        let home = names::home(user_root, username);
        let home_parts: Vec<String> = home
            .components()
            .filter_map(|component| match component {
                Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect();
        let allowed = path_under(&parts, &home_parts)
            || path_under(&parts, &["usr".into(), "bin".into()])
            || path_under(&parts, &["usr".into(), "local".into(), "bin".into()])
            || path_under(&parts, &["opt".into()]);
        if !allowed {
            return Err(AppError::Command(format!(
                "executable `{token}` must be under /home/{username}, /usr/bin, /usr/local/bin or /opt"
            )));
        }
        Ok(format!("/{}", parts.join("/")))
    } else {
        if token.contains('/') || token == "." || token == ".." {
            return Err(AppError::Command(
                "use an absolute executable path or a bare system binary name".to_string(),
            ));
        }
        if !token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'+' | b'-'))
        {
            return Err(AppError::Command("executable name is invalid".to_string()));
        }
        Ok(format!("/usr/bin/{token}"))
    }
}

/// Parse and resolve an app command into argv.
pub fn app_argv(username: &str, user_root: &Path, command: &str) -> Result<Vec<String>, AppError> {
    let mut tokens = tokenize_command(command)?;
    let executable = resolve_executable(username, user_root, &tokens[0])?;
    tokens[0] = executable;
    Ok(tokens)
}

/// Render argv as a systemd `ExecStart` value with specifier escaping.
pub fn systemd_exec_start(argv: &[String]) -> String {
    argv.iter()
        .map(|arg| {
            let escaped = arg
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('%', "%%");
            format!("\"{escaped}\"")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Validate a JSON object of environment variables and canonicalize it.
pub fn validate_env_json(raw: &str) -> Result<String, AppError> {
    if raw.trim().is_empty() {
        return Ok("{}".to_string());
    }
    let parsed: serde_json::Value = serde_json::from_str(raw)
        .map_err(|_| AppError::Env("must be a JSON object".to_string()))?;
    let serde_json::Value::Object(object) = parsed else {
        return Err(AppError::Env("must be a JSON object".to_string()));
    };
    if object.len() > 128 {
        return Err(AppError::Env("too many variables".to_string()));
    }
    let mut values = BTreeMap::new();
    for (key, value) in object {
        let valid_key = !key.is_empty()
            && key.len() <= 128
            && (key
                .bytes()
                .next()
                .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_'))
            && key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
        if !valid_key {
            return Err(AppError::Env(format!("invalid key `{key}`")));
        }
        let text = match value {
            serde_json::Value::String(text) => text,
            serde_json::Value::Number(number) => number.to_string(),
            serde_json::Value::Bool(flag) => flag.to_string(),
            _ => {
                return Err(AppError::Env(format!(
                    "value for `{key}` must be a string, number or boolean"
                )))
            }
        };
        if text.len() > 4096
            || text
                .chars()
                .any(|ch| ch == '\n' || ch == '\r' || ch == '\0' || ch.is_control())
        {
            return Err(AppError::Env(format!("value for `{key}` is invalid")));
        }
        values.insert(key, text);
    }
    serde_json::to_string(&values).map_err(|_| AppError::Env("serialize failed".to_string()))
}

/// Parse validated env JSON into a sorted map.
pub fn parse_env(raw: &str) -> Result<BTreeMap<String, String>, AppError> {
    let canonical = validate_env_json(raw)?;
    serde_json::from_str(&canonical).map_err(|_| AppError::Env("parse failed".to_string()))
}

/// Render a systemd EnvironmentFile (`KEY="value"`, root-owned 0600 in the runtime tree).
pub fn render_env_file(raw: &str) -> Result<String, AppError> {
    let values = parse_env(raw)?;
    let mut out = String::new();
    for (key, value) in values {
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        out.push_str(&format!("{key}=\"{escaped}\"\n"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_runtimes_and_paths_are_validated() {
        assert_eq!(validate_name("bot-1").unwrap(), "bot-1");
        for bad in ["", "-bad", "Bad", "a/b", "a b", &"a".repeat(33)] {
            assert!(validate_name(bad).is_err(), "{bad}");
        }
        assert_eq!(validate_runtime("node").unwrap(), "node");
        assert_eq!(validate_runtime("php").unwrap(), "php");
        assert!(validate_runtime("ruby").is_err());
        assert_eq!(validate_working_dir(".").unwrap(), ".");
        assert_eq!(validate_working_dir("app/server").unwrap(), "app/server");
        for bad in ["/app", "../app", "a/../b", "a//b", "a b"] {
            assert!(validate_working_dir(bad).is_err(), "{bad}");
        }
        assert_eq!(validate_port(8080).unwrap(), 8080);
        assert!(validate_port(80).is_err());
    }

    #[test]
    fn commands_are_tokenized_without_a_shell_and_resolved() {
        let argv = app_argv(
            "shop",
            Path::new("/home"),
            "python3 \"app.py\" --name 'Bot One'",
        )
        .unwrap();
        assert_eq!(
            argv,
            vec![
                "/usr/bin/python3".to_string(),
                "app.py".to_string(),
                "--name".to_string(),
                "Bot One".to_string()
            ]
        );
        let home_bin = app_argv("shop", Path::new("/home"), "/home/shop/bin/bot --flag=1").unwrap();
        assert_eq!(home_bin[0], "/home/shop/bin/bot");
        for bad in [
            "sh -c 'rm -rf /'",
            "relative/binary",
            "/etc/passwd",
            "/home/other/bin/bot",
            "python3 \"unclosed",
            "",
        ] {
            assert!(app_argv("shop", Path::new("/home"), bad).is_err(), "{bad}");
        }
        assert!(resolve_executable("shop", Path::new("/home"), "/opt/app/bin/run").is_ok());
        let rendered =
            systemd_exec_start(&["/usr/bin/python3".into(), "a b".into(), "100%".into()]);
        assert!(rendered.contains("\"a b\""));
        assert!(rendered.contains("100%%"));
    }

    #[test]
    fn env_json_is_bounded_and_rendered() {
        let raw = validate_env_json(r#"{"TOKEN":"abc","PORT":8080,"DEBUG":true}"#).unwrap();
        assert!(raw.contains("TOKEN"));
        assert!(parse_env(&raw).unwrap().get("PORT").unwrap() == "8080");
        assert!(validate_env_json(r#"{"1BAD":"x"}"#).is_err());
        assert!(validate_env_json(r#"{"OK":"line\nbreak"}"#).is_err());
        assert!(validate_env_json("[]").is_err());
        let file = render_env_file(r#"{"A":"x\"y","B":"ok"}"#).unwrap();
        assert!(file.contains("A=\"x\\\"y\""));
    }
    #[test]
    fn php_runtime_uses_configured_cli_and_status_parser_reads_systemd() {
        let config = Config::default();
        let php = php_cli_bin(&config, "8.2").unwrap();
        assert_eq!(php, "/usr/bin/php8.2");
        let argv = app_argv_for(
            "shop",
            Path::new("/home"),
            "php",
            "php worker.php --flag 'a b'",
            Some(&php),
        )
        .unwrap();
        assert_eq!(
            argv,
            vec![
                "/usr/bin/php8.2".to_string(),
                "worker.php".to_string(),
                "--flag".to_string(),
                "a b".to_string()
            ]
        );
        assert!(app_argv_for(
            "shop",
            Path::new("/home"),
            "php",
            "python3 worker.py",
            Some(&php)
        )
        .is_err());
        assert!(php_cli_bin(&config, "7.4").is_err());

        let status = parse_systemctl_show(
            "ActiveState=active\nSubState=running\nMainPID=4321\nNRestarts=2\nResult=success\nExecMainStatus=0\nMemoryCurrent=1048576\nTasksCurrent=4\n",
        );
        assert_eq!(status.state, "active");
        assert_eq!(status.sub_state, "running");
        assert_eq!(status.pid, 4321);
        assert_eq!(status.restarts, 2);
        assert_eq!(status.memory_bytes, 1_048_576);
        assert_eq!(status.tasks, 4);
        let missing = parse_systemctl_show("MemoryCurrent=[not set]\nMainPID=0\n");
        assert_eq!(missing.state, "unknown");
        assert_eq!(missing.memory_bytes, 0);
        assert_eq!(tail_chars("abcdef", 3), "def");
        assert_eq!(tail_chars("abc", 3), "abc");
    }
}
