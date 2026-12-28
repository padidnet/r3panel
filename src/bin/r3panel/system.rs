//! Read-only system and statistics commands.

use std::error::Error;
use std::path::Path;

use r3panel::{config, present, store, system};
use serde_json::json;

use super::{json_flag, now, print_json};

const USAGE: &str =
    "usage: status [--json] | audit [limit] [--json] | metrics [--json] | jobs [--json]";

pub fn run(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    let json = json_flag(args);
    let filtered: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|arg| *arg != "--json")
        .collect();
    match filtered.first().copied() {
        Some("status") => {
            if filtered.len() > 1 {
                return Err(USAGE.into());
            }
            let status = system::status(&store, &config)?;
            if json {
                print_json(present::status(&status));
            } else {
                println!(
                    "version        {} (schema {})",
                    status.version, status.schema_version
                );
                println!("state_dir      {}", status.state_dir);
                println!("user_root      {}", status.user_root);
                println!("run_dir        {}", status.run_dir);
                println!(
                    "users          total={} running={} stopped={} suspended={} error={} disabled={} root={}",
                    status.users_total,
                    status.users_running,
                    status.users_stopped,
                    status.users_suspended,
                    status.users_error,
                    status.users_disabled,
                    status.users_root
                );
                println!("packages       {}", status.packages);
                println!(
                    "domains        total={} verified={} pending={} failing={}",
                    status.domains_total,
                    status.domains_verified,
                    status.domains_pending,
                    status.domains_failing
                );
                println!(
                    "databases      active={} deleting={} backups={}",
                    status.databases_active, status.databases_deleting, status.database_backups
                );
                println!("ssh_keys       {}", status.ssh_keys);
                println!("cron_jobs      {}", status.cron_jobs);
                println!(
                    "queue          pending={} ids={:?}",
                    status.queue_pending.len(),
                    status.queue_pending
                );
                println!("rename_jobs    active={}", status.active_rename_jobs);
                println!(
                    "secrets_key    {}",
                    if status.secrets_key_ready {
                        "ready"
                    } else {
                        "missing"
                    }
                );
            }
            Ok(())
        }
        Some("audit") => {
            if filtered.len() > 2 {
                return Err(USAGE.into());
            }
            let limit = match filtered.get(1) {
                None => 100,
                Some(value) => value
                    .parse::<u32>()
                    .ok()
                    .filter(|value| (1..=1000).contains(value))
                    .ok_or("audit limit must be between 1 and 1000")?,
            };
            let entries = system::audit(&store, limit)?;
            if json {
                print_json(json!(entries
                    .iter()
                    .map(present::audit_entry)
                    .collect::<Vec<_>>()));
            } else {
                for entry in entries {
                    println!(
                        "{} {} actor={} target={} {} {}",
                        entry.ts,
                        entry.id,
                        entry
                            .user_id
                            .map(|id| id.to_string())
                            .unwrap_or_else(|| "-".into()),
                        entry
                            .target_user_id
                            .map(|id| id.to_string())
                            .unwrap_or_else(|| "-".into()),
                        entry.action,
                        entry.detail
                    );
                }
            }
            Ok(())
        }
        Some("metrics") => {
            if filtered.len() > 1 {
                return Err(USAGE.into());
            }
            let at = now()?;
            let snapshot = system::throttle_snapshot(&store, at)?;
            let operational = system::operational_metrics(&store, &config, at)?;
            if json {
                print_json(present::metrics(
                    &snapshot,
                    &operational,
                    &r3panel::metrics::ApiMetrics::default(),
                ));
            } else {
                print!(
                    "{}",
                    system::render_prometheus(
                        &snapshot,
                        &operational,
                        &r3panel::metrics::ApiMetrics::default()
                    )
                );
            }
            Ok(())
        }
        Some("jobs") => {
            if filtered.len() > 1 {
                return Err(USAGE.into());
            }
            let jobs = system::jobs(&store, &config)?;
            if json {
                print_json(present::jobs(&jobs));
            } else {
                println!(
                    "queue pending={} ids={:?}",
                    jobs.queue_pending.len(),
                    jobs.queue_pending
                );
                for job in jobs.active_rename_jobs {
                    println!(
                        "rename job {} user={} {} -> {} status={} stage={}",
                        job.id,
                        job.user_id,
                        job.old_username,
                        job.new_username,
                        job.status,
                        job.stage
                    );
                }
            }
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}
