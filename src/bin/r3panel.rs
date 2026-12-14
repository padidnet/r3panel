//! r3panel: a minimal, auditable shared hosting panel.
//!
//! The binary has no network listener. It is a control plane: it owns panel
//! state, provisions tenants, and generates configuration for nginx, php-fpm
//! and systemd. Public traffic never enters this process.

#![forbid(unsafe_code)]

use r3panel::{config, domains, names, queue, quota, store, tenants, token};
use serde_json::{json, Value};

use std::env;
use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "\
r3panel <command>

Commands:
  init                            create directories and the panel database
  doctor                          check configuration, state and paths
  version                         print the version
  tenant list                     list tenants
  tenant add <username> [--php V] [--quota-mb N]
                                  create a tenant and allocate its id
  tenant start <id>               provision or restart a tenant
  tenant stop <id>                stop requests and cron
  tenant delete <id> --yes        soft-delete; purged after the retention period
  tenant rename <id> <username>   change the display label
  domain add <id> <host>          bind a hostname to a tenant
  domain verify <host>            queue a DNS verification attempt
  domain remove <host>            unbind a hostname
  domain list                     list bindings and status

Options:
  --config PATH                   configuration file (default /etc/r3panel/r3panel.conf)
  --json                          machine-readable output (tenant and domain commands)
";

fn main() -> ExitCode {
    let json_mode = env::args().any(|argument| argument == "--json");
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if json_mode {
                eprintln!("{}", json!({ "error": error.to_string() }));
            } else {
                eprintln!("r3panel: {error}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), Box<dyn Error>> {
    let (config_path, rest) = split_config(args)?;
    if rest.is_empty() {
        print!("{USAGE}");
        return Ok(());
    }
    match rest[0].as_str() {
        "help" | "--help" | "-h" => {
            print!("{USAGE}");
            Ok(())
        }
        "version" | "--version" | "-V" => {
            println!("r3panel {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "init" => init(&config_path),
        "doctor" => doctor(&config_path),
        "tenant" => tenant(&config_path, &rest[1..]),
        "domain" => domain(&config_path, &rest[1..]),
        other => Err(format!("unknown command `{other}` (try `r3panel help`)").into()),
    }
}

fn split_config(args: Vec<String>) -> Result<(PathBuf, Vec<String>), Box<dyn Error>> {
    let mut config = env::var_os("R3PANEL_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(config::DEFAULT_PATH));
    let mut rest = Vec::new();
    let mut iter = args.into_iter();
    while let Some(argument) = iter.next() {
        if argument == "--config" {
            config = PathBuf::from(iter.next().ok_or("--config needs a path")?);
        } else if let Some(value) = argument.strip_prefix("--config=") {
            config = PathBuf::from(value);
        } else {
            rest.push(argument);
        }
    }
    Ok((config, rest))
}

fn init(config_path: &Path) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    for directory in [&config.state_dir, &config.run_dir] {
        fs::create_dir_all(directory)?;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o750))?;
    }
    if !config.tenant_root.is_dir() {
        return Err(format!(
            "tenant root {} must exist (see deploy/README.md)",
            config.tenant_root.display()
        )
        .into());
    }
    let queue_dir = config.queue_dir();
    fs::create_dir_all(&queue_dir)?;
    fs::set_permissions(&queue_dir, fs::Permissions::from_mode(0o700))?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    let version = store.migrate()?;
    println!("initialised {}", config.state_dir.display());
    println!("database    {} (schema {version})", database.display());
    println!("tenants     {}", config.tenant_root.display());
    Ok(())
}

fn doctor(config_path: &Path) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    println!("config        {}", config_path.display());
    for (label, directory) in [
        ("state_dir", &config.state_dir),
        ("run_dir", &config.run_dir),
        ("tenant_root", &config.tenant_root),
    ] {
        match fs::metadata(directory) {
            Ok(meta) if meta.is_dir() => println!("{label:<13} {} ok", directory.display()),
            Ok(_) => {
                return Err(format!("{label} {} is not a directory", directory.display()).into())
            }
            Err(_) => println!("{label:<13} {} missing", directory.display()),
        }
    }
    let database = config.state_dir.join("state.db");
    if database.exists() {
        let mut store = store::Store::open(&database)?;
        println!(
            "database      {} schema {}",
            database.display(),
            store.migrate()?
        );
    } else {
        println!("database      {} missing (run init)", database.display());
    }
    if config.queue_dir().is_dir() {
        println!("queue         {} ok", config.queue_dir().display());
    } else {
        println!(
            "queue         {} missing (run init)",
            config.queue_dir().display()
        );
    }
    if config.nginx_map.exists() {
        println!("nginx map     {} ok", config.nginx_map.display());
    } else {
        println!(
            "nginx map     {} missing (warning)",
            config.nginx_map.display()
        );
    }
    Ok(())
}

fn tenant(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    match args.first().map(String::as_str) {
        Some("list") => {
            let tenants = store.tenants()?;
            if json_flag(args) {
                print_json(json!(tenants.iter().map(tenant_json).collect::<Vec<_>>()));
            } else {
                println!(
                    "{:>6} {:<16} {:<6} {:<9} quota",
                    "id", "username", "php", "state"
                );
                for tenant in tenants {
                    println!(
                        "{:>6} {:<16} {:<6} {:<9} {} MiB",
                        tenant.id, tenant.username, tenant.php, tenant.state, tenant.quota_mb
                    );
                }
            }
            Ok(())
        }
        Some("add") => add_tenant(&config, &mut store, args),
        Some("start") => transition(&config, &mut store, args, tenants::State::Starting),
        Some("stop") => transition(&config, &mut store, args, tenants::State::Stopping),
        Some("delete") => {
            if !args.iter().any(|arg| arg == "--yes") {
                return Err("tenant delete requires --yes".into());
            }
            let id = parse_id(args.get(1).ok_or("tenant delete needs an id")?)?;
            store.remove_domains_for(id)?;
            transition(&config, &mut store, args, tenants::State::Deleting)
        }
        Some("rename") => {
            let id = parse_id(args.get(1).ok_or("tenant rename needs an id")?)?;
            let username = args.get(2).ok_or("tenant rename needs a username")?;
            tenants::validate_username(username)?;
            store.rename(id, username, now()?)?;
            if json_flag(args) {
                print_json(json!({ "id": id, "username": username }));
            } else {
                println!("tenant {id} username={username}");
            }
            Ok(())
        }
        _ => Err(
            "usage: tenant list | tenant add <username> | tenant start <id> | \
                  tenant stop <id> | tenant delete <id> --yes | tenant rename <id> <username>"
                .into(),
        ),
    }
}

fn add_tenant(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let username = args.get(1).ok_or("tenant add needs a username")?.clone();
    tenants::validate_username(&username)?;

    let mut php = "8.2".to_string();
    let mut quota_mb = 0u64;
    let mut json = false;
    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => {
                json = true;
                index += 1;
            }
            "--php" => {
                php = args.get(index + 1).ok_or("--php needs a value")?.clone();
                index += 2;
            }
            "--quota-mb" => {
                quota_mb = args
                    .get(index + 1)
                    .ok_or("--quota-mb needs a value")?
                    .parse()?;
                index += 2;
            }
            other => return Err(format!("unknown option `{other}`").into()),
        }
    }
    tenants::validate_php(&php)?;
    quota::validate(quota_mb)?;

    let tenant = store.add_tenant(
        &store::NewTenant {
            username,
            php,
            quota_mb,
        },
        now()?,
        config.id_base,
        &config.tenant_root,
    )?;
    store.set_state(tenant.id, tenants::State::Starting, now()?)?;
    queue::enqueue(&config.run_dir, tenant.id)?;
    let tenant = store
        .tenant(tenant.id)?
        .ok_or("tenant vanished after insert")?;

    if json {
        print_json(tenant_json(&tenant));
    } else {
        println!(
            "tenant {} username={} state={}",
            tenant.id, tenant.username, tenant.state
        );
        println!("  tree   {}", tenant.root);
        println!("  user   {}", names::unix_user(tenant.id));
        println!("  db     {}", names::database(tenant.id));
        println!("  timer  {}", names::cron_timer(tenant.id));
    }
    Ok(())
}

fn domain(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    match args.first().map(String::as_str) {
        Some("add") => {
            let id = parse_id(args.get(1).ok_or("domain add needs a tenant id")?)?;
            let host = domains::normalize(args.get(2).ok_or("domain add needs a host")?)?;
            if store.tenant(id)?.is_none() {
                return Err(format!("tenant {id} does not exist").into());
            }
            let new_token = token::random_hex(32)?;
            match store.add_domain(&host, id, &new_token) {
                Ok(()) => {}
                Err(store::StoreError::DuplicateDomain(_))
                    if store.domain_owner(&host)? == Some(id) => {}
                Err(error) => return Err(error.into()),
            }
            queue::enqueue(&config.run_dir, id)?;
            let domain = store.domain(&host)?.ok_or("domain vanished after insert")?;
            if json_flag(args) {
                print_json(domain_json(&domain));
            } else {
                println!("domain {} -> tenant {} ({})", domain.host, id, domain.status);
                if domain.status != "verified" {
                    println!(
                        "  add DNS TXT: {} = r3panel-verify={}",
                        domains::verification_name(&domain.host),
                        domain.token
                    );
                    println!("  then: r3panel domain verify {}", domain.host);
                }
            }
            Ok(())
        }
        Some("verify") => {
            let host = domains::normalize(args.get(1).ok_or("domain verify needs a host")?)?;
            let Some(id) = store.domain_owner(&host)? else {
                return Err(format!("domain {host} does not exist").into());
            };
            queue::enqueue(&config.run_dir, id)?;
            if json_flag(args) {
                print_json(json!({ "host": host, "tenant_id": id, "queued": true }));
            } else {
                println!("verification queued for {host}");
            }
            Ok(())
        }
        Some("remove") => {
            let host = domains::normalize(args.get(1).ok_or("domain remove needs a host")?)?;
            let Some(id) = store.remove_domain(&host)? else {
                return Err(format!("domain {host} does not exist").into());
            };
            queue::enqueue(&config.run_dir, id)?;
            if json_flag(args) {
                print_json(json!({ "host": host, "removed": true }));
            } else {
                println!("domain {host} removed");
            }
            Ok(())
        }
        Some("list") => {
            let domains = store.domains()?;
            if json_flag(args) {
                print_json(json!(domains.iter().map(domain_json).collect::<Vec<_>>()));
            } else {
                for domain in domains {
                    match domain.status.as_str() {
                        "verified" => {
                            println!("{} tenant={} verified", domain.host, domain.tenant_id);
                        }
                        "failing" => {
                            println!(
                                "{} tenant={} failing (routing continues during grace)",
                                domain.host, domain.tenant_id
                            );
                        }
                        _ => {
                            println!(
                                "{} tenant={} pending token={}",
                                domain.host, domain.tenant_id, domain.token
                            );
                        }
                    }
                }
            }
            Ok(())
        }
        _ => Err(
            "usage: domain add <id> <host> | domain verify <host> | domain remove <host> | domain list"
                .into(),
        ),
    }
}

fn transition(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
    state: tenants::State,
) -> Result<(), Box<dyn Error>> {
    let id = parse_id(args.get(1).ok_or("this command needs a tenant id")?)?;
    store.set_state(id, state, now()?)?;
    queue::enqueue(&config.run_dir, id)?;
    if json_flag(args) {
        print_json(json!({ "id": id, "state": state.as_str() }));
    } else {
        println!("tenant {id} state={}", state.as_str());
    }
    Ok(())
}

fn json_flag(args: &[String]) -> bool {
    args.iter().any(|argument| argument == "--json")
}

fn print_json(value: Value) {
    println!("{value}");
}

fn tenant_json(tenant: &store::Tenant) -> Value {
    json!({
        "id": tenant.id,
        "username": tenant.username,
        "php": tenant.php,
        "state": tenant.state,
        "root": tenant.root,
        "quota_mb": tenant.quota_mb,
        "quota_inodes": tenant.quota_inodes,
        "unix_user": names::unix_user(tenant.id),
        "database": names::database(tenant.id),
        "cron_timer": names::cron_timer(tenant.id),
    })
}

fn domain_json(domain: &store::Domain) -> Value {
    json!({
        "host": domain.host,
        "tenant_id": domain.tenant_id,
        "status": domain.status,
        "verify_token": domain.token,
        "txt_name": domains::verification_name(&domain.host),
        "txt_value": format!("r3panel-verify={}", domain.token),
        "verified_at": domain.verified_at,
        "checked_at": domain.checked_at,
        "failed_at": domain.failed_at,
    })
}

fn parse_id(value: &str) -> Result<i64, Box<dyn Error>> {
    let id: i64 = value.parse().map_err(|_| "tenant id must be a number")?;
    tenants::validate_id(id)?;
    Ok(id)
}

fn now() -> Result<i64, Box<dyn Error>> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tenant() -> store::Tenant {
        store::Tenant {
            id: 30_000,
            username: "shop".to_string(),
            root: "/srv/r3panel/30000".to_string(),
            php: "8.2".to_string(),
            state: "running".to_string(),
            quota_mb: 2048,
            quota_inodes: 0,
            deleted_at: None,
        }
    }

    fn domain() -> store::Domain {
        store::Domain {
            host: "shop.example.com".to_string(),
            tenant_id: 30_000,
            token: "a".repeat(64),
            status: "failing".to_string(),
            verified_at: Some(10),
            checked_at: Some(20),
            failed_at: Some(20),
        }
    }

    #[test]
    fn tenant_json_has_identity_and_paths() {
        let value = tenant_json(&tenant());
        assert_eq!(value["id"], json!(30_000));
        assert_eq!(value["username"], json!("shop"));
        assert_eq!(value["database"], json!("r3panel_30000"));
        assert_eq!(value["unix_user"], json!("r3panel_30000"));
        assert_eq!(value["cron_timer"], json!("r3panel-cron@30000.timer"));
    }

    #[test]
    fn domain_json_has_verification_fields() {
        let value = domain_json(&domain());
        assert_eq!(value["host"], json!("shop.example.com"));
        assert_eq!(value["status"], json!("failing"));
        assert_eq!(value["txt_name"], json!("_r3panel.shop.example.com"));
        assert_eq!(
            value["txt_value"],
            json!(format!("r3panel-verify={}", "a".repeat(64)))
        );
        assert_eq!(value["failed_at"], json!(20));
    }

    #[test]
    fn json_flag_is_detected() {
        assert!(json_flag(&["list".to_string(), "--json".to_string()]));
        assert!(!json_flag(&["list".to_string()]));
    }
}
