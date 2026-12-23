//! Local update job CLI: queue an unprivileged job for the root helper and
//! inspect/record job state.

use std::error::Error;
use std::path::Path;

use r3panel::{config, control, present, store};

use super::{json_flag, now, print_json};

const USAGE: &str = "usage: update <version> [--json] | update status [--json] | \\
update record <job-id> <completed|failed> [--stage STAGE] [--backup-dir DIR] [--error TEXT] [--json]";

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
    store.migrate()?;
    match args[0].as_str() {
        "status" => status(&store, args),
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
    let job = control::request_update(store, config, &target, now()?)?;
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
            "update job {} version={} status={} stage={} backup={} error={}",
            job.id,
            job.target_version,
            job.status,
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
            "update job {} version={} status={} stage={}",
            job.id, job.target_version, job.status, job.stage
        );
    }
    Ok(())
}
