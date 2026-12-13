//! r3panel-helper: privileged, one-shot system convergence.
//!
//! Installed in `libexec`, root-owned, never setuid, started only by systemd.
//! It has no network listener and no free-form command interface: the queue
//! names tenant ids, and the desired state is read from the panel database.

#![forbid(unsafe_code)]

use std::fs;
use std::process::ExitCode;

const USAGE: &str = "\
r3panel-helper <command>

Commands:
  reconcile   converge tenants named in /run/r3panel/queue
  purge       remove tenants whose retention expired
";

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("--help" | "-h" | "help") => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some("reconcile" | "purge") => {
            if !effective_uid_is_root() {
                eprintln!("r3panel-helper: must be started by systemd as root");
                return ExitCode::from(77);
            }
            eprintln!("r3panel-helper: not implemented yet");
            ExitCode::from(78)
        }
        _ => {
            eprint!("{USAGE}");
            ExitCode::from(64)
        }
    }
}

/// Effective uid, read from `/proc/self/status` to avoid `unsafe` libc calls.
fn effective_uid_is_root() -> bool {
    let status = match fs::read_to_string("/proc/self/status") {
        Ok(status) => status,
        Err(_) => return false,
    };
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            let mut fields = rest.split_whitespace();
            let _real = fields.next();
            return fields.next() == Some("0");
        }
    }
    false
}
