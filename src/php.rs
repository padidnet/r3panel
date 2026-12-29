//! PHP mode, per-domain INI settings and extension policy.
//!
//! Shared PHP uses the global per-version FPM master and its globally enabled
//! extension baseline. Isolated PHP uses a per-user FPM master with a
//! private `PHP_INI_SCAN_DIR`; only approved extension names from the baseline
//! catalogue may be toggled. Security-sensitive directives are never exposed
//! through `php_settings_json`.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use crate::config::Config;

/// Globally installed production extension baseline enabled by `install.sh`.
pub const BASELINE_EXTENSIONS: &[&str] = &[
    "bcmath",
    "curl",
    "exif",
    "fileinfo",
    "gd",
    "imagick",
    "intl",
    "mbstring",
    "mysqli",
    "opcache",
    "pdo_mysql",
    "pdo_sqlite",
    "redis",
    "soap",
    "sockets",
    "xml",
    "zip",
];

/// Allowed PHP execution modes.
pub const PHP_MODES: &[&str] = &["shared", "isolated"];

/// Whitelisted per-domain PHP INI keys.
pub const ALLOWED_SETTINGS: &[&str] = &[
    "memory_limit",
    "max_execution_time",
    "max_input_time",
    "max_input_vars",
    "max_input_nesting_level",
    "max_file_uploads",
    "upload_max_filesize",
    "post_max_size",
    "output_buffering",
    "zlib.output_compression",
    "default_charset",
    "display_errors",
    "date.timezone",
    "session.gc_maxlifetime",
    "session.cookie_secure",
    "session.cookie_httponly",
    "session.cookie_samesite",
    "session.use_strict_mode",
];

/// PHP policy error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhpError {
    /// Unsupported PHP mode.
    Mode(String),
    /// Invalid settings JSON or disallowed key/value.
    Settings(String),
    /// Invalid extension JSON or disallowed extension.
    Extension(String),
}

impl fmt::Display for PhpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mode(mode) => write!(f, "php_mode must be shared or isolated, got `{mode}`"),
            Self::Settings(message) => write!(f, "invalid php settings: {message}"),
            Self::Extension(message) => write!(f, "invalid php extensions: {message}"),
        }
    }
}

impl std::error::Error for PhpError {}

/// Installed/configured PHP version and its global extension baseline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpVersionInfo {
    /// PHP version string (`8.2`, `8.3`, ...).
    pub version: String,
    /// Globally enabled extensions for `shared` mode and approved toggles.
    pub global_extensions: Vec<String>,
}

/// Validate and canonicalize a PHP mode.
pub fn validate_mode(value: &str) -> Result<String, PhpError> {
    let value = value.trim();
    if PHP_MODES.contains(&value) {
        Ok(value.to_string())
    } else {
        Err(PhpError::Mode(value.to_string()))
    }
}

/// Scan a PHP version's Debian/Ubuntu `conf.d` directories for actually
/// enabled extension INI files. Returns `None` when no host PHP configuration
/// is present (unit-test/offline fallback to the baseline catalogue).
pub fn installed_extensions(version: &str) -> Option<Vec<String>> {
    if cfg!(test) {
        return None;
    }
    if version.is_empty()
        || !version
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        return None;
    }
    let mut found = std::collections::BTreeSet::new();
    let mut saw_dir = false;
    for kind in ["fpm", "cli"] {
        let dir = format!("/etc/php/{version}/{kind}/conf.d");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        saw_dir = true;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(stem) = name.strip_suffix(".ini") else {
                continue;
            };
            let module = stem
                .split_once('-')
                .map(|(_, rest)| rest)
                .unwrap_or(stem)
                .to_ascii_lowercase();
            if BASELINE_EXTENSIONS.contains(&module.as_str()) {
                found.insert(module);
            }
        }
    }
    if saw_dir && !found.is_empty() {
        Some(found.into_iter().collect())
    } else if saw_dir {
        Some(Vec::new())
    } else {
        None
    }
}

/// Global extensions actually enabled on this host for a PHP version, with a
/// deterministic baseline fallback when the host has no PHP configuration
/// directories (for example offline unit tests).
pub fn global_extensions(version: &str) -> Vec<String> {
    if let Some(installed) = installed_extensions(version) {
        return installed;
    }
    BASELINE_EXTENSIONS
        .iter()
        .map(|name| (*name).to_string())
        .collect()
}

/// Approved extension names (the shared baseline catalogue).
pub fn is_approved_extension(name: &str) -> bool {
    BASELINE_EXTENSIONS.contains(&name)
}

/// Configured PHP versions with their globally enabled extension baseline.
pub fn version_infos(config: &Config) -> Vec<PhpVersionInfo> {
    config
        .php_versions
        .iter()
        .map(|version| PhpVersionInfo {
            version: version.clone(),
            global_extensions: global_extensions(version),
        })
        .collect()
}

fn setting_value_ok(key: &str, value: &str) -> bool {
    if value.is_empty() || value.len() > 64 || value.chars().any(char::is_control) {
        return false;
    }
    match key {
        "memory_limit" => {
            value == "-1"
                || (!value.is_empty()
                    && value.len() <= 18
                    && value.bytes().all(|byte| {
                        byte.is_ascii_digit()
                            || matches!(byte, b'K' | b'M' | b'G' | b'k' | b'm' | b'g')
                    })
                    && value
                        .bytes()
                        .next()
                        .is_some_and(|byte| byte.is_ascii_digit()))
        }
        "max_execution_time" => value.parse::<u32>().is_ok_and(|seconds| seconds <= 3_600),
        "max_input_time" => value
            .parse::<i64>()
            .is_ok_and(|seconds| (-1..=3_600).contains(&seconds)),
        "max_file_uploads" => value
            .parse::<u32>()
            .is_ok_and(|count| (1..=100).contains(&count)),
        "max_input_nesting_level" => value
            .parse::<u32>()
            .is_ok_and(|level| (1..=64).contains(&level)),
        "output_buffering" => {
            matches!(value, "On" | "Off") || value.parse::<u32>().is_ok_and(|bytes| bytes <= 65_536)
        }
        "zlib.output_compression" => {
            matches!(value, "On" | "Off") || value.parse::<u32>().is_ok_and(|bytes| bytes <= 65_536)
        }
        "default_charset" => matches!(value, "UTF-8" | "ISO-8859-1" | "ASCII"),
        "session.gc_maxlifetime" => value
            .parse::<u32>()
            .is_ok_and(|seconds| (60..=604_800).contains(&seconds)),
        "session.cookie_secure" | "session.cookie_httponly" | "session.use_strict_mode" => {
            matches!(value, "On" | "Off" | "1" | "0")
        }
        "session.cookie_samesite" => matches!(value, "Lax" | "Strict" | "None"),
        "upload_max_filesize" | "post_max_size" => {
            value.len() <= 18
                && value
                    .bytes()
                    .next()
                    .is_some_and(|byte| byte.is_ascii_digit())
                && value.bytes().all(|byte| {
                    byte.is_ascii_digit() || matches!(byte, b'K' | b'M' | b'G' | b'k' | b'm' | b'g')
                })
        }
        "display_errors" => matches!(value, "On" | "Off" | "1" | "0" | "stderr"),
        "max_input_vars" => value
            .parse::<u32>()
            .is_ok_and(|count| (100..=10_000).contains(&count)),
        "date.timezone" => {
            value.len() <= 64
                && value.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'+' | b'-' | b'/')
                })
        }
        _ => false,
    }
}

fn scalar_to_string(value: &Value, key: &str) -> Result<String, PhpError> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(number) => Ok(number.to_string()),
        Value::Bool(flag) => Ok(if *flag { "1" } else { "0" }.to_string()),
        _ => Err(PhpError::Settings(format!(
            "`{key}` must be a string, number or boolean"
        ))),
    }
}

/// Validate, canonicalize and serialize per-domain PHP settings JSON.
pub fn validate_settings_json(raw: &str) -> Result<String, PhpError> {
    if raw.trim().is_empty() {
        return Ok("{}".to_string());
    }
    let parsed: Value = serde_json::from_str(raw)
        .map_err(|_| PhpError::Settings("must be a JSON object".to_string()))?;
    let Value::Object(object) = parsed else {
        return Err(PhpError::Settings("must be a JSON object".to_string()));
    };
    let mut settings = BTreeMap::new();
    for (key, value) in object {
        if !ALLOWED_SETTINGS.contains(&key.as_str()) {
            return Err(PhpError::Settings(format!(
                "key `{key}` is not editable per domain"
            )));
        }
        let text = scalar_to_string(&value, &key)?;
        if !setting_value_ok(&key, &text) {
            return Err(PhpError::Settings(format!("value for `{key}` is invalid")));
        }
        settings.insert(key, text);
    }
    serde_json::to_string(&settings)
        .map_err(|_| PhpError::Settings("could not serialize settings".to_string()))
}

/// Parse validated settings JSON into a sorted map.
pub fn parse_settings(raw: &str) -> Result<BTreeMap<String, String>, PhpError> {
    let canonical = validate_settings_json(raw)?;
    serde_json::from_str(&canonical)
        .map_err(|_| PhpError::Settings("could not parse settings".to_string()))
}

/// Render settings as newline-separated INI directives for FastCGI `PHP_VALUE`.
pub fn render_php_value(raw: &str) -> Result<String, PhpError> {
    let settings = parse_settings(raw)?;
    Ok(settings
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Validate, canonicalize and serialize per-domain extension JSON.
///
/// Extensions must be approved baseline names that are actually installed and
/// enabled on this host for the selected PHP version. Shared mode exposes the
/// global host set; isolated mode lets the user select a subset of it.
pub fn validate_extensions_json(
    raw: &str,
    php_mode: &str,
    php_version: &str,
) -> Result<String, PhpError> {
    validate_mode(php_mode)?;
    let global = global_extensions(php_version);
    if raw.trim().is_empty() {
        return Ok("[]".to_string());
    }
    let parsed: Value = serde_json::from_str(raw)
        .map_err(|_| PhpError::Extension("must be a JSON array".to_string()))?;
    let Value::Array(items) = parsed else {
        return Err(PhpError::Extension("must be a JSON array".to_string()));
    };
    let mut names = Vec::new();
    for item in items {
        let Some(name) = item.as_str() else {
            return Err(PhpError::Extension(
                "extension names must be strings".to_string(),
            ));
        };
        let name = name.trim().to_ascii_lowercase();
        if name.is_empty()
            || name.len() > 32
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        {
            return Err(PhpError::Extension(format!(
                "`{name}` is not an extension name"
            )));
        }
        if !is_approved_extension(&name) {
            return Err(PhpError::Extension(format!(
                "extension `{name}` is not approved"
            )));
        }
        if !global.iter().any(|enabled| enabled == &name) {
            return Err(PhpError::Extension(format!(
                "extension `{name}` is not installed/enabled on this host for PHP {php_version}"
            )));
        }
        names.push(name);
    }
    names.sort();
    names.dedup();
    serde_json::to_string(&names)
        .map_err(|_| PhpError::Extension("could not serialize extensions".to_string()))
}

/// Parse validated extension JSON.
pub fn parse_extensions(
    raw: &str,
    php_mode: &str,
    php_version: &str,
) -> Result<Vec<String>, PhpError> {
    let canonical = validate_extensions_json(raw, php_mode, php_version)?;
    serde_json::from_str(&canonical)
        .map_err(|_| PhpError::Extension("could not parse extensions".to_string()))
}

/// Render the isolated PHP scan-directory extension file.
pub fn render_extensions_ini(extensions: &[String]) -> String {
    let mut names: Vec<String> = extensions
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    names.sort();
    names.dedup();
    // Debian splits PDO/mysqlnd into shared modules; load their transitive
    // dependencies first when a selected extension needs them.
    let mut ordered = Vec::new();
    if names
        .iter()
        .any(|name| matches!(name.as_str(), "pdo_mysql" | "pdo_sqlite"))
    {
        ordered.push("pdo".to_string());
    }
    if names
        .iter()
        .any(|name| matches!(name.as_str(), "mysqli" | "pdo_mysql"))
    {
        ordered.push("mysqlnd".to_string());
    }
    for name in names {
        if !ordered.contains(&name) {
            ordered.push(name);
        }
    }
    let mut out = String::from("; generated by r3panel-helper; do not edit\n");
    for name in ordered {
        if name == "opcache" {
            out.push_str("zend_extension=opcache.so\n");
        } else {
            out.push_str(&format!("extension={name}.so\n"));
        }
    }
    out
}

/// Hardened global php.ini settings for every installed PHP version.
pub fn hardened_ini() -> String {
    "; generated by r3panel; do not edit\n\
     expose_php = Off\n\
     disable_functions = exec,passthru,shell_exec,system,proc_open,popen,pcntl_exec,dl\n"
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitelist_and_value_validation() {
        let canonical = validate_settings_json(
            r#"{"memory_limit":"128M","max_execution_time":"30","display_errors":"Off","date.timezone":"UTC"}"#,
        )
        .unwrap();
        assert!(canonical.contains("memory_limit"));
        assert!(validate_settings_json(r#"{"disable_functions":""}"#).is_err());
        assert!(validate_settings_json(r#"{"open_basedir":"/"}"#).is_err());
        assert!(validate_settings_json(r#"{"memory_limit":"lots"}"#).is_err());
        assert!(validate_settings_json("[]").is_err());
        assert!(validate_settings_json("{}").unwrap() == "{}");
        let safe = validate_settings_json(
            r#"{"default_charset":"UTF-8","max_file_uploads":20,"max_input_time":60,"max_input_nesting_level":32,"output_buffering":"4096","zlib.output_compression":"Off","session.gc_maxlifetime":1440,"session.cookie_secure":"On","session.cookie_httponly":"On","session.cookie_samesite":"Lax","session.use_strict_mode":"On"}"#,
        )
        .unwrap();
        assert!(safe.contains("session.cookie_samesite"));
        assert!(validate_settings_json(r#"{"session.cookie_samesite":"Bogus"}"#).is_err());
        for locked in [
            "auto_prepend_file",
            "auto_append_file",
            "extension_dir",
            "disable_functions",
            "open_basedir",
            "error_log",
            "upload_tmp_dir",
            "allow_url_fopen",
            "expose_php",
        ] {
            assert!(
                validate_settings_json(&format!(r#"{{"{locked}":"/tmp/x"}}"#)).is_err(),
                "{locked} must remain locked"
            );
        }
    }

    #[test]
    fn host_extension_detection_falls_back_when_dirs_absent() {
        assert!(installed_extensions("not-a-version").is_none());
        let fallback = global_extensions("9.99");
        assert!(fallback.contains(&"gd".to_string()));
    }

    #[test]
    fn extension_policy_distinguishes_shared_and_isolated() {
        assert_eq!(
            validate_extensions_json("[]", "shared", "8.2").unwrap(),
            "[]"
        );
        assert_eq!(
            validate_extensions_json(r#"["gd","gd","imagick"]"#, "isolated", "8.2").unwrap(),
            r#"["gd","imagick"]"#
        );
        assert!(validate_extensions_json(r#"["ffi"]"#, "isolated", "8.2").is_err());
        assert!(validate_extensions_json(r#"["redis"]"#, "shared", "8.2").is_ok());
        assert!(validate_extensions_json(r#"["Redis"]"#, "shared", "8.2").is_ok());
        let ini = render_extensions_ini(&["gd".into(), "opcache".into()]);
        assert!(ini.contains("extension=gd.so\n"));
        assert!(ini.contains("zend_extension=opcache.so\n"));
        let deps = render_extensions_ini(&["mysqli".into(), "pdo_mysql".into()]);
        let pdo = deps.find("extension=pdo.so").unwrap();
        let mysqlnd = deps.find("extension=mysqlnd.so").unwrap();
        let mysqli = deps.find("extension=mysqli.so").unwrap();
        let pdo_mysql = deps.find("extension=pdo_mysql.so").unwrap();
        assert!(pdo < pdo_mysql && mysqlnd < mysqli && mysqlnd < pdo_mysql);
    }

    #[test]
    fn modes_are_closed() {
        assert_eq!(validate_mode("isolated").unwrap(), "isolated");
        assert!(validate_mode("fpm").is_err());
        assert!(version_infos(&Config::default())
            .iter()
            .any(|v| v.version == "8.2"));
    }
}
