//! Local update CLI: queue helper-backed latest-version checks and signed
//! update jobs, inspect status and record worker progress/results.

use std::error::Error;
use std::path::Path;

use r3panel::{config, control, present, store, system};

use super::{json_flag, now, print_json};

const USAGE: &str = "usage: update <version> [--json] | update status [--json] | \\
update check [--json] | update info [--json] | \\
update record <job-id> <completed|failed> [--stage STAGE] [--backup-dir DIR] [--error TEXT] [--json] | \\
update progress <job-id> <stage> [--percent N] [--message TEXT] [--json]";

fn required<'a>(args: &'a [String], index: usize, what: &str) -> Result<&'a str, Box<dyn Error>> {
    args.get(index)
        .map(String::as_str)
        .ok_or_else(|| format!("{what} is required").into())
}

pub fn run(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help" | "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    // Progress updates run while the updater holds the state database; avoid
    // running a migration from beneath the worker's backup/preflight sequence.
    if args[0] == "progress" {
        return progress(&mut store, args);
    }
    store.migrate()?;
    match args[0].as_str() {
        "status" => status(&store, args),
        "check" => check(&config, &mut store, args),
        "info" => info(&store, args),
        "record" => record(&config, &mut store, args),
        _ => request(&config, &mut store, args),
    }
}

fn request(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let mut target = None;
    for argument in args {
        match argument.as_str() {
            "--json" => {}
            other if other.starts_with('-') => {
                return Err(format!("unknown option `{other}`; {USAGE}").into());
            }
            other => {
                if target.is_some() {
                    return Err(format!("unexpected argument `{other}`; {USAGE}").into());
                }
                target = Some(other.to_string());
            }
        }
    }
    let target = target.ok_or_else(|| format!("update needs a version; {USAGE}"))?;
    let job = control::request_update(store, config, &target, None, now()?)?;
    if json_flag(args) {
        print_json(present::update_job(&job));
    } else {
        println!(
            "update job {} queued version={} status={}",
            job.id, job.target_version, job.status
        );
    }
    Ok(())
}

fn status(store: &store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    for argument in args.iter().skip(1) {
        if argument != "--json" {
            return Err(format!("unexpected argument `{argument}`; {USAGE}").into());
        }
    }
    let job = store
        .latest_update_job()?
        .ok_or("no update jobs have been requested")?;
    if json_flag(args) {
        print_json(present::update_job(&job));
    } else {
        println!(
            "update job {} version={} status={} percent={}% stage={} backup={} error={}",
            job.id,
            job.target_version,
            job.status,
            job.percent,
            job.stage,
            if job.backup_dir.is_empty() {
                "-"
            } else {
                &job.backup_dir
            },
            if job.error.is_empty() {
                "-"
            } else {
                &job.error
            }
        );
    }
    Ok(())
}

fn check(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    for argument in args.iter().skip(1) {
        if argument != "--json" {
            return Err(format!("unexpected argument `{argument}`; {USAGE}").into());
        }
    }
    let check = control::request_update_check(store, config, None, now()?)?;
    if json_flag(args) {
        print_json(present::update_check(&check));
    } else {
        let latest = if check.latest_version.is_empty() {
            "-"
        } else {
            check.latest_version.as_str()
        };
        println!(
            "update check queued status={} latest={}",
            check.status, latest
        );
    }
    Ok(())
}

fn info(store: &store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    for argument in args.iter().skip(1) {
        if argument != "--json" {
            return Err(format!("unexpected argument `{argument}`; {USAGE}").into());
        }
    }
    let status = system::update_status(store)?;
    if json_flag(args) {
        print_json(present::update_status(&status));
    } else {
        println!("current        {}", status.current_version);
        println!(
            "latest         {}",
            status.latest_version().unwrap_or("unknown")
        );
        println!(
            "check          status={} checked_at={} error={}",
            status.check.status,
            status
                .check
                .checked_at
                .map(|value| value.to_string())
                .unwrap_or_else(|| "-".to_string()),
            if status.check.error.is_empty() {
                "-"
            } else {
                status.check.error.as_str()
            }
        );
        match &status.latest_job {
            Some(job) => println!(
                "update job     id={} target={} status={} percent={}% stage={} backup={} error={}",
                job.id,
                job.target_version,
                job.status,
                job.percent,
                job.stage,
                if job.backup_dir.is_empty() {
                    "-"
                } else {
                    job.backup_dir.as_str()
                },
                if job.error.is_empty() {
                    "-"
                } else {
                    job.error.as_str()
                }
            ),
            None => println!("update job     none"),
        }
        if !status.latest_logs.is_empty() {
            println!("logs:");
            for log in &status.latest_logs {
                println!("  {} [{}] {}", log.ts, log.stage, log.message);
            }
        }
    }
    Ok(())
}

fn progress(store: &mut store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let id: i64 = args
        .get(1)
        .ok_or_else(|| format!("update progress needs a job id; {USAGE}"))?
        .parse()
        .map_err(|_| "update job id must be a positive number")?;
    let stage = required(args, 2, "update stage")?;
    let mut percent = None;
    let mut message = None;
    let mut json = false;
    let mut index = 3;
    while index < args.len() {
        match args[index].as_str() {
            "--percent" => {
                let value = required(args, index + 1, "--percent value")?
                    .parse::<u8>()
                    .ok()
                    .filter(|value| *value <= 100)
                    .ok_or("--percent must be between 0 and 100")?;
                percent = Some(value);
                index += 2;
            }
            "--message" => {
                message = Some(required(args, index + 1, "--message value")?.to_string());
                index += 2;
            }
            "--json" => {
                json = true;
                index += 1;
            }
            other => return Err(format!("unexpected argument `{other}`; {USAGE}").into()),
        }
    }
    let job = control::set_update_job_progress(
        store,
        id,
        stage,
        percent,
        message.as_deref(),
        now()?,
    )?;
    if json {
        print_json(present::update_job(&job));
    } else {
        println!(
            "update job {} version={} status={} percent={}% stage={}",
            job.id, job.target_version, job.status, job.percent, job.stage
        );
    }
    Ok(())
}

fn record(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let id: i64 = args
        .get(1)
        .ok_or_else(|| format!("update record needs a job id; {USAGE}"))?
        .parse()
        .map_err(|_| "update job id must be a positive number")?;
    let status = args
        .get(2)
        .ok_or_else(|| format!("update record needs a status; {USAGE}"))?
        .clone();
    let mut stage = String::new();
    let mut backup_dir = String::new();
    let mut error = String::new();
    let mut index = 3;
    while index < args.len() {
        match args[index].as_str() {
            "--stage" => {
                stage = required(args, index + 1, "--stage value")?.to_string();
                index += 2;
            }
            "--backup-dir" => {
                backup_dir = required(args, index + 1, "--backup-dir value")?.to_string();
                index += 2;
            }
            "--error" => {
                error = required(args, index + 1, "--error value")?.to_string();
                index += 2;
            }
            "--json" => index += 1,
            other => return Err(format!("unknown option `{other}`; {USAGE}").into()),
        }
    }
    let job = control::record_update_result(
        store,
        config,
        id,
        &status,
        &stage,
        &backup_dir,
        &error,
        now()?,
    )?;
    if json_flag(args) {
        print_json(present::update_job(&job));
    } else {
        println!(
            "update job {} version={} status={} percent={}% stage={}",
            job.id, job.target_version, job.status, job.percent, job.stage
        );
    }
    Ok(())
}
