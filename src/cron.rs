//! Cron schedule and command validation for root-dispatched user jobs.
//!
//! The panel and the root helper both validate every row before it becomes a
//! root cron include entry. Commands are intentionally arbitrary shell commands
//! run as the owning user through a fixed systemd transient unit inside the
//! user's standard slice; newlines and control characters are rejected so a
//! command cannot inject extra cron entries or environment assignments.

use std::fmt;

/// Maximum cron command length, in bytes.
pub const MAX_COMMAND: usize = 1024;
/// Maximum schedule length, in bytes.
pub const MAX_SCHEDULE: usize = 128;
/// Default per-job wall-clock timeout in seconds.
pub const DEFAULT_TIMEOUT_SECONDS: u32 = 3600;
/// Maximum per-job wall-clock timeout in seconds (7 days).
pub const MAX_TIMEOUT_SECONDS: u32 = 604_800;
/// Default per-job virtual-memory limit in MiB.
pub const DEFAULT_MEMORY_MB: u32 = 512;
/// Maximum per-job virtual-memory limit in MiB.
pub const MAX_MEMORY_MB: u32 = 1_048_576;

/// Cron validation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CronError {
    /// Schedule or command is empty.
    Empty,
    /// Input is too long.
    TooLong,
    /// Input contains a newline or control character.
    Control,
    /// Schedule must have exactly five fields.
    FieldCount,
    /// A field has invalid syntax or an out-of-range value.
    Schedule,
    /// Timeout or memory limit is outside its accepted range.
    Limit,
}

impl fmt::Display for CronError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "value must not be empty"),
            Self::TooLong => write!(f, "value is too long"),
            Self::Control => write!(f, "value contains a control character"),
            Self::FieldCount => write!(f, "schedule must have exactly five fields"),
            Self::Schedule => write!(f, "invalid cron schedule"),
            Self::Limit => write!(f, "invalid cron resource limit"),
        }
    }
}

impl std::error::Error for CronError {}

/// Validate a five-field cron schedule and return its canonical single-spaced form.
pub fn validate_schedule(input: &str) -> Result<String, CronError> {
    if input.is_empty() {
        return Err(CronError::Empty);
    }
    if input.len() > MAX_SCHEDULE {
        return Err(CronError::TooLong);
    }
    if input.bytes().any(|byte| byte < 0x20 || byte == 0x7f) {
        return Err(CronError::Control);
    }
    let fields: Vec<&str> = input.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(CronError::FieldCount);
    }
    validate_field(fields[0], 0, 59, false, false)?;
    validate_field(fields[1], 0, 23, false, false)?;
    validate_field(fields[2], 1, 31, false, false)?;
    validate_field(fields[3], 1, 12, true, false)?;
    validate_field(fields[4], 0, 7, true, true)?;
    Ok(fields.join(" "))
}

/// Validate an arbitrary command for a crontab line.
pub fn validate_command(input: &str) -> Result<String, CronError> {
    let command = input.trim();
    if command.is_empty() {
        return Err(CronError::Empty);
    }
    if command.len() > MAX_COMMAND {
        return Err(CronError::TooLong);
    }
    if command
        .bytes()
        .any(|byte| (byte < 0x20 && byte != b'\t') || byte == 0x7f)
    {
        return Err(CronError::Control);
    }
    Ok(command.to_string())
}

/// Validate a cron job timeout in seconds (zero disables the timeout).
pub fn validate_timeout(seconds: u32) -> Result<u32, CronError> {
    if seconds <= MAX_TIMEOUT_SECONDS {
        Ok(seconds)
    } else {
        Err(CronError::Limit)
    }
}

/// Validate a cron job memory limit in MiB (zero disables the limit).
pub fn validate_memory(mb: u32) -> Result<u32, CronError> {
    if mb <= MAX_MEMORY_MB {
        Ok(mb)
    } else {
        Err(CronError::Limit)
    }
}

/// Shell-quote one argument for a POSIX shell.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Render a root-owned per-job runner script with limits and output logging.
pub fn render_job_script(
    job_id: i64,
    command: &str,
    log_path: &str,
    timeout_bin: &str,
    timeout_seconds: u32,
    memory_mb: u32,
) -> String {
    let run = if timeout_seconds == 0 {
        format!("/bin/sh -c {}", shell_quote(command))
    } else {
        format!(
            "{} -k 10 {} /bin/sh -c {}",
            shell_quote(timeout_bin),
            timeout_seconds,
            shell_quote(command)
        )
    };
    let limit = if memory_mb == 0 {
        String::new()
    } else {
        format!(
            "ulimit -v {} 2>/dev/null || true\n",
            u64::from(memory_mb) * 1024
        )
    };
    format!(
        "#!/bin/sh\nset -u\numask 022\nlog={log}\n{{\n  printf '[%s] start job {job_id}\\n' \"$(date -u '+%Y-%m-%dT%H:%M:%SZ')\"\n{limit}  {run}\n  rc=$?\n  printf '[%s] exit %s job {job_id}\\n' \"$(date -u '+%Y-%m-%dT%H:%M:%SZ')\" \"$rc\"\n  exit \"$rc\"\n}} >>\"$log\" 2>&1\n",
        log = shell_quote(log_path),
    )
}

/// Escape a command for a cron file (`%` starts stdin in cron syntax).
fn cron_command(command: &str) -> String {
    command.replace('%', "\\%")
}

/// One enabled job dispatched through a transient systemd unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledJob {
    /// Validated five-field cron schedule.
    pub schedule: String,
    /// Tenant numeric uid (also the slice key).
    pub uid: u32,
    /// Stored job id.
    pub job_id: i64,
    /// Validated Unix username.
    pub username: String,
    /// Tenant home directory used as the job working directory.
    pub home: String,
    /// Root-owned job wrapper path under `/run`.
    pub wrapper: String,
}

/// Render the root-owned `/etc/cron.d` include for every enabled job.
///
/// Each line invokes `systemd-run` with a fixed argv to start a transient
/// `r3panel-cron-<uid>-<job>.service` inside `user-<uid>.slice` as the tenant.
/// The transient unit name prevents overlapping runs: a second start while the
/// unit is active fails and is discarded. Output still goes to the root-owned
/// wrapper's per-job log.
pub fn render_schedule_file(jobs: &[ScheduledJob], systemd_run_bin: &str) -> String {
    let mut out = String::from("# generated by r3panel-helper; do not edit\n");
    for job in jobs {
        let command = format!(
            "{} --quiet --collect --unit=r3panel-cron-{uid}-{job_id} --slice=user-{uid}.slice --uid={username} --gid={username} --property={working} --setenv={home_env} --setenv={user_env} --setenv={logname_env} /bin/sh {wrapper} >/dev/null 2>&1 || true",
            shell_quote(systemd_run_bin),
            uid = job.uid,
            job_id = job.job_id,
            username = job.username,
            working = shell_quote(&format!("WorkingDirectory={}", job.home)),
            home_env = shell_quote(&format!("HOME={}", job.home)),
            user_env = shell_quote(&format!("USER={}", job.username)),
            logname_env = shell_quote(&format!("LOGNAME={}", job.username)),
            wrapper = shell_quote(&job.wrapper),
        );
        out.push_str(&job.schedule);
        out.push_str(" root ");
        out.push_str(&cron_command(&command));
        out.push('\n');
    }
    out
}

fn validate_field(
    field: &str,
    min: u32,
    max: u32,
    names: bool,
    dow: bool,
) -> Result<(), CronError> {
    if field.is_empty() {
        return Err(CronError::Schedule);
    }
    for part in field.split(',') {
        if part.is_empty() {
            return Err(CronError::Schedule);
        }
        let (base, step) = match part.split_once('/') {
            Some((base, step)) => {
                if step.is_empty() || step.contains('/') {
                    return Err(CronError::Schedule);
                }
                let step: u32 = step.parse().map_err(|_| CronError::Schedule)?;
                if step == 0 {
                    return Err(CronError::Schedule);
                }
                (base, Some(step))
            }
            None => (part, None),
        };
        let (start, end) = if base == "*" {
            (min, max)
        } else if let Some((left, right)) = base.split_once('-') {
            if right.contains('-') {
                return Err(CronError::Schedule);
            }
            (
                parse_value(left, min, max, names, dow)?,
                parse_value(right, min, max, names, dow)?,
            )
        } else {
            let value = parse_value(base, min, max, names, dow)?;
            if step.is_some() && value < max {
                (value, max)
            } else {
                (value, value)
            }
        };
        if start > end {
            return Err(CronError::Schedule);
        }
    }
    Ok(())
}

fn parse_value(value: &str, min: u32, max: u32, names: bool, dow: bool) -> Result<u32, CronError> {
    if value.is_empty() {
        return Err(CronError::Schedule);
    }
    let parsed = if value.bytes().all(|byte| byte.is_ascii_digit()) {
        value.parse::<u32>().map_err(|_| CronError::Schedule)?
    } else if names {
        let lower = value.to_ascii_lowercase();
        if dow {
            match lower.as_str() {
                "sun" => 0,
                "mon" => 1,
                "tue" => 2,
                "wed" => 3,
                "thu" => 4,
                "fri" => 5,
                "sat" => 6,
                _ => return Err(CronError::Schedule),
            }
        } else {
            match lower.as_str() {
                "jan" => 1,
                "feb" => 2,
                "mar" => 3,
                "apr" => 4,
                "may" => 5,
                "jun" => 6,
                "jul" => 7,
                "aug" => 8,
                "sep" => 9,
                "oct" => 10,
                "nov" => 11,
                "dec" => 12,
                _ => return Err(CronError::Schedule),
            }
        }
    } else {
        return Err(CronError::Schedule);
    };
    if parsed < min || parsed > max {
        return Err(CronError::Schedule);
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_common_and_ranged_schedules() {
        assert_eq!(
            validate_schedule("  */5   0-6 1,15  jan-mar mon-fri ").unwrap(),
            "*/5 0-6 1,15 jan-mar mon-fri"
        );
        assert_eq!(validate_schedule("* * * * *").unwrap(), "* * * * *");
        assert_eq!(validate_schedule("0 3 * * 0").unwrap(), "0 3 * * 0");
        assert_eq!(validate_schedule("5/15 * * * *").unwrap(), "5/15 * * * *");
    }

    #[test]
    fn rejects_bad_schedules() {
        for bad in [
            "",
            "* * * *",
            "* * * * * *",
            "60 * * * *",
            "*/0 * * * *",
            "5-1 * * * *",
            "a * * * *",
            "0 0 0 * *",
            "0 0 * 13 *",
            "0 0 * * 8",
            "0 0 * * *\n1 1 1 1 1",
        ] {
            assert!(validate_schedule(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn validates_and_renders_commands() {
        assert_eq!(
            validate_command("  php cron.php  ").unwrap(),
            "php cron.php"
        );
        assert!(validate_command("echo a\necho b").is_err());
        assert!(validate_command("echo \0").is_err());
        assert!(validate_command(&"x".repeat(MAX_COMMAND + 1)).is_err());
        let rendered = render_schedule_file(
            &[ScheduledJob {
                schedule: "*/5 * * * *".to_string(),
                uid: 30_000,
                job_id: 7,
                username: "shop".to_string(),
                home: "/home/shop".to_string(),
                wrapper: "/run/r3panel/shop/cron/7".to_string(),
            }],
            "/usr/bin/systemd-run",
        );
        assert!(rendered.starts_with("# generated by r3panel-helper"));
        assert!(rendered.contains("*/5 * * * * root '/usr/bin/systemd-run'"));
        assert!(rendered.contains("--unit=r3panel-cron-30000-7"));
        assert!(rendered.contains("--slice=user-30000.slice"));
        assert!(rendered.contains("--uid=shop --gid=shop"));
        assert!(rendered.contains("--property='WorkingDirectory=/home/shop'"));
        assert!(rendered.contains("--setenv='HOME=/home/shop'"));
        assert!(rendered.contains("--setenv='USER=shop'"));
        assert!(rendered.contains("--setenv='LOGNAME=shop'"));
        assert!(rendered.contains("'/run/r3panel/shop/cron/7'"));
        // `%` in configured paths must be escaped for cron file syntax.
        let escaped = render_schedule_file(
            &[ScheduledJob {
                schedule: "0 0 * * *".to_string(),
                uid: 30_000,
                job_id: 8,
                username: "shop".to_string(),
                home: "/home/100%".to_string(),
                wrapper: "/run/r3panel/shop/cron/8".to_string(),
            }],
            "/usr/bin/systemd-run",
        );
        assert!(escaped.contains("100\\%"));
        let script = render_job_script(
            7,
            "echo 100% ok",
            "/srv/r3panel/30000/logs/cron/7.log",
            "/usr/bin/timeout",
            60,
            128,
        );
        assert!(script.contains("ulimit -v 131072"));
        assert!(script.contains("/usr/bin/timeout"));
        assert!(script.contains("echo 100% ok"));
        assert!(script.contains("/srv/r3panel/30000/logs/cron/7.log"));
        assert!(validate_timeout(MAX_TIMEOUT_SECONDS + 1).is_err());
        assert!(validate_memory(MAX_MEMORY_MB + 1).is_err());
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    }
}
