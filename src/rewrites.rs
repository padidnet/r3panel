//! Safe managed `.htaccess` rewrite subset.
//!
//! nginx does not execute Apache `.htaccess` files. The root helper reads a
//! bounded `.htaccess` from each verified domain's web root and derives only a
//! small set of data values (front-controller script, custom 404 document,
//! forced HTTPS redirect). Unsupported directives are ignored and reported;
//! nothing from `.htaccess` is ever copied into nginx configuration as raw
//! directives.

use std::collections::BTreeSet;

/// Maximum `.htaccess` size read by the helper.
pub const MAX_HTACCESS_BYTES: usize = 65_536;
/// Maximum number of warnings retained.
pub const MAX_WARNINGS: usize = 32;

/// Parsed safe rewrite policy for one domain.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RewritePolicy {
    /// Root-relative PHP front controller path, for example `/index.php`.
    pub front_controller: Option<String>,
    /// Root-relative custom 404 document path, for example `/404.html`.
    pub error_document_404: Option<String>,
    /// Whether an HTTPS redirect rule was found.
    pub force_https: bool,
    /// Unsupported directives/rules (bounded, names only).
    pub warnings: Vec<String>,
}

fn safe_relative_path(value: &str, require_php: bool) -> Option<String> {
    let trimmed = value.trim().trim_matches(|ch| ch == '"' || ch == '\'');
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed.contains('\\') {
        return None;
    }
    let relative = trimmed.trim_start_matches('/');
    if relative.is_empty() || relative.starts_with('/') {
        return None;
    }
    for component in relative.split('/') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || !component
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        {
            return None;
        }
    }
    if require_php && !relative.ends_with(".php") {
        return None;
    }
    Some(format!("/{relative}"))
}

fn safe_base_path(value: &str) -> Option<String> {
    let trimmed = value.trim().trim_matches(|ch| ch == '"' || ch == '\'');
    if trimmed == "/" {
        return Some(String::new());
    }
    let path = safe_relative_path(trimmed, false)?;
    Some(path.trim_end_matches('/').to_string())
}

fn warning(policy: &mut RewritePolicy, message: String) {
    if policy.warnings.len() < MAX_WARNINGS && !policy.warnings.iter().any(|item| item == &message)
    {
        policy.warnings.push(message);
    }
}

fn broad_pattern(pattern: &str) -> bool {
    let pattern = pattern.trim_matches('"');
    matches!(
        pattern,
        "^" | "^.*" | "^.*$" | "^(.*)$" | "^(.+)$" | "^(.*)" | "^(.+)"
    ) || (pattern.starts_with('^') && pattern.contains(".*") && pattern.ends_with('$'))
}

/// Parse a bounded `.htaccess` text into the supported safe policy subset.
#[allow(clippy::cognitive_complexity)]
pub fn parse(input: &str) -> RewritePolicy {
    let mut policy = RewritePolicy::default();
    if input.len() > MAX_HTACCESS_BYTES {
        warning(
            &mut policy,
            "file is larger than 65536 bytes; ignored".to_string(),
        );
        return policy;
    }
    let mut engine_on = false;
    let mut base = String::new();
    let mut conditions: Vec<String> = Vec::new();
    let mut condition_bad = false;
    for raw in input.lines().take(2048) {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let directive = line.split_whitespace().next().unwrap_or("");
        match directive.to_ascii_lowercase().as_str() {
            "rewriteengine" => {
                let value = line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                match value.as_str() {
                    "on" => engine_on = true,
                    "off" => {
                        engine_on = false;
                        policy.front_controller = None;
                        policy.force_https = false;
                    }
                    _ => warning(&mut policy, "unsupported RewriteEngine value".to_string()),
                }
                conditions.clear();
                condition_bad = false;
            }
            "rewritebase" => {
                let value = line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .trim_matches(|ch| ch == '"' || ch == '\'');
                if let Some(path) = safe_base_path(value) {
                    base = path;
                } else {
                    warning(&mut policy, "unsupported RewriteBase value".to_string());
                }
            }
            "rewritecond" => {
                if conditions.len() >= 16 {
                    condition_bad = true;
                    conditions.clear();
                    continue;
                }
                let rest = line[directive.len()..].trim();
                let lower = rest.to_ascii_lowercase();
                let normalized = lower.split_whitespace().collect::<Vec<_>>().join(" ");
                let supported = normalized == "%{request_filename} !-f"
                    || normalized == "%{request_filename} !-d"
                    || normalized == "%{request_filename} -f"
                    || normalized == "%{request_filename} -d"
                    || normalized == "%{https} off"
                    || normalized == "%{https} !on"
                    || normalized == "%{https} !=on";
                if supported {
                    conditions.push(normalized);
                } else {
                    condition_bad = true;
                }
            }
            "rewriterule" => {
                let rest = line[directive.len()..].trim();
                let mut parts = rest.split_whitespace();
                let pattern = parts.next().unwrap_or("");
                let target = parts.next().unwrap_or("");
                let flags = parts.next().unwrap_or("");
                let bad_conditions = condition_bad;
                conditions.clear();
                condition_bad = false;
                if !engine_on {
                    warning(
                        &mut policy,
                        "RewriteRule ignored while RewriteEngine is off".to_string(),
                    );
                    continue;
                }
                if bad_conditions {
                    warning(
                        &mut policy,
                        "RewriteRule with unsupported RewriteCond ignored".to_string(),
                    );
                    continue;
                }
                let flags = flags
                    .trim()
                    .strip_prefix('[')
                    .and_then(|value| value.strip_suffix(']'))
                    .unwrap_or("");
                let mut unsupported_flag = false;
                let mut https_condition = false;
                for condition in &conditions {
                    if condition.starts_with("%{https}") {
                        https_condition = true;
                    }
                }
                for flag in flags.split(',').filter(|flag| !flag.trim().is_empty()) {
                    let key = flag
                        .trim()
                        .split('=')
                        .next()
                        .unwrap_or("")
                        .to_ascii_uppercase();
                    match key.as_str() {
                        "L" | "LAST" | "QSA" | "QSAPPEND" | "NC" | "NOCASE" | "END" | "R"
                        | "REDIRECT" => {}
                        "E" | "ENV" | "CO" | "COOKIE" | "P" | "PROXY" | "N" | "NEXT" | "C"
                        | "CHAIN" | "F" | "FORBIDDEN" | "G" | "GONE" | "H" | "HANDLER" | "S"
                        | "SKIP" | "T" | "TYPE" => unsupported_flag = true,
                        _ => {}
                    }
                }
                if unsupported_flag {
                    warning(
                        &mut policy,
                        "RewriteRule with unsupported flags ignored".to_string(),
                    );
                    continue;
                }
                let target_trimmed = target.trim_matches(|ch| ch == '"' || ch == '\'');
                if target_trimmed.starts_with("https://") {
                    if https_condition && !target_trimmed.contains('?') {
                        policy.force_https = true;
                    } else {
                        warning(
                            &mut policy,
                            "unsupported HTTPS RewriteRule ignored".to_string(),
                        );
                    }
                    continue;
                }
                if !broad_pattern(pattern) {
                    warning(
                        &mut policy,
                        "only catch-all RewriteRule patterns are supported".to_string(),
                    );
                    continue;
                }
                let path_part = target_trimmed.split('?').next().unwrap_or("");
                if path_part.contains("://") || path_part.contains('%') {
                    warning(
                        &mut policy,
                        "RewriteRule with variable/external target ignored".to_string(),
                    );
                    continue;
                }
                let with_base = if path_part.starts_with('/') {
                    path_part.to_string()
                } else if base.is_empty() {
                    format!("/{path_part}")
                } else {
                    format!("{}/{}", base, path_part)
                };
                if let Some(front) = safe_relative_path(&with_base, true) {
                    policy.front_controller = Some(front);
                } else {
                    warning(
                        &mut policy,
                        "unsupported RewriteRule target ignored".to_string(),
                    );
                }
            }
            "options" => {
                let values: Vec<&str> = line.split_whitespace().skip(1).collect();
                if values.is_empty() || values.iter().any(|value| *value != "-Indexes") {
                    warning(
                        &mut policy,
                        "unsupported Options directive ignored".to_string(),
                    );
                }
            }
            "errordocument" => {
                let mut parts = line.split_whitespace().skip(1);
                let code = parts.next().unwrap_or("");
                let target = parts.next().unwrap_or("");
                let target_trimmed = target.trim_matches(|ch| ch == '"' || ch == '\'');
                if code == "404" {
                    if let Some(path) = safe_relative_path(target_trimmed, false) {
                        policy.error_document_404 = Some(path);
                    } else {
                        warning(
                            &mut policy,
                            "unsupported ErrorDocument 404 ignored".to_string(),
                        );
                    }
                } else {
                    warning(
                        &mut policy,
                        format!("unsupported ErrorDocument status {code}"),
                    );
                }
            }
            other => {
                let name: String = other
                    .chars()
                    .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '-')
                    .take(32)
                    .collect();
                if !name.is_empty() && name != "ifmodule" && name != "endif" {
                    warning(
                        &mut policy,
                        format!("unsupported directive `{name}` ignored"),
                    );
                }
            }
        }
    }
    policy.warnings.sort();
    policy.warnings.dedup();
    policy
}

/// One domain's effective safe rewrite policy for nginx map generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewriteMapRow {
    /// Canonical hostname.
    pub host: String,
    /// Root-relative front-controller PHP script.
    pub front_controller: String,
    /// Root-relative custom 404 document, empty when none.
    pub error_document_404: String,
    /// Whether HTTP requests should redirect to HTTPS.
    pub force_https: bool,
}

/// Render the helper-owned `rewrites.map` data file.
pub fn render_maps(rows: &[RewriteMapRow]) -> String {
    let mut rows = rows.to_vec();
    rows.sort_by(|left, right| left.host.cmp(&right.host));
    rows.dedup_by(|left, right| left.host == right.host);
    let mut out = String::from("# generated by r3panel-helper; do not edit\n");
    out.push_str("map $host $r3panel_front { hostnames;\n    default \"\";\n");
    for row in &rows {
        out.push_str(&format!("    {} \"{}\";\n", row.host, row.front_controller));
    }
    out.push_str("}\nmap $host $r3panel_error_404 { hostnames;\n    default \"\";\n");
    for row in &rows {
        if !row.error_document_404.is_empty() {
            out.push_str(&format!(
                "    {} \"{}\";\n",
                row.host, row.error_document_404
            ));
        }
    }
    out.push_str("}\nmap \"$scheme:$host\" $r3panel_rewrite_https {\n    default 0;\n");
    for row in &rows {
        if row.force_https {
            out.push_str(&format!("    \"http:{}\" 1;\n", row.host));
        }
    }
    out.push_str("}\n");
    out
}

/// Return true when the text contains a front-controller rule that can be
/// represented by the nginx fallback map. Used in tests/docs diagnostics.
pub fn supported_front_controllers(policy: &RewritePolicy) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Some(path) = &policy.front_controller {
        out.insert(path.clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_front_controller_and_redirect() {
        let policy = parse(
            "RewriteEngine On\nRewriteBase /\nRewriteCond %{REQUEST_FILENAME} !-f\nRewriteCond %{REQUEST_FILENAME} !-d\nRewriteRule ^(.*)$ index.php [L,QSA]\nOptions -Indexes\nErrorDocument 404 /404.html\nRewriteCond %{HTTPS} off\nRewriteRule ^(.*)$ https://%{HTTP_HOST}%{REQUEST_URI} [L,R=301]\n",
        );
        assert_eq!(policy.front_controller.as_deref(), Some("/index.php"));
        assert_eq!(policy.error_document_404.as_deref(), Some("/404.html"));
        assert!(policy.force_https);
        assert!(policy.warnings.is_empty(), "{:?}", policy.warnings);
    }

    #[test]
    fn parses_rewritebase_and_reports_unsupported() {
        let policy = parse(
            "RewriteEngine On\nRewriteBase /app\nRewriteRule ^ install.php [L]\nHeader set X-Test 1\nphp_value memory_limit 1G\nAuthType Basic\nRewriteRule ^secret$ /deny [F]\n",
        );
        assert_eq!(policy.front_controller.as_deref(), Some("/app/install.php"));
        assert!(policy.warnings.iter().any(|item| item.contains("Header")));
        assert!(policy
            .warnings
            .iter()
            .any(|item| item.contains("php_value")));
        assert!(policy.warnings.iter().any(|item| item.contains("AuthType")));
        assert!(policy.warnings.iter().any(|item| item.contains("flags")));
    }

    #[test]
    fn rejects_traversal_and_returns_defaults() {
        let policy = parse("RewriteEngine On\nRewriteRule ^(.*)$ ../../etc/passwd.php [L]\nErrorDocument 404 /../x\n");
        assert!(policy.front_controller.is_none());
        assert!(policy.error_document_404.is_none());
        assert!(!policy.warnings.is_empty());
        assert!(
            parse("RewriteEngine Off\nRewriteRule ^(.*)$ index.php [L]\n")
                .front_controller
                .is_none()
        );
    }

    #[test]
    fn renders_maps() {
        let rendered = render_maps(&[RewriteMapRow {
            host: "shop.example.com".to_string(),
            front_controller: "/install.php".to_string(),
            error_document_404: "/404.html".to_string(),
            force_https: true,
        }]);
        assert!(rendered.contains("shop.example.com \"/install.php\";"));
        assert!(rendered.contains("shop.example.com \"/404.html\";"));
        assert!(rendered.contains("\"http:shop.example.com\" 1;"));
        assert!(rendered.contains("default \"\""));
    }
}
