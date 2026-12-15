//! Hosting user administration.
//!
//! Passwords are read from stdin, never argv: they must not appear in `ps` or
//! shell history. The first root user is the bootstrap step for the API.

use std::error::Error;
use std::io;
use std::path::Path;

use r3panel::{auth, config, control, hosting, present, store};
use serde_json::json;

const USAGE: &str = "usage: user add <username> [--role root|user] [--php V] [--quota-mb N] | \
user password <username> | user list | user disable <username> | user enable <username> | \
user start <id> | user stop <id> | user delete <id> --yes | user rename <id> <new-username> --confirm | user rename-status <id> | user display-name <username> <display>";

pub fn run(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    match args.first().map(String::as_str) {
        Some("add") => add(&config, &mut store, args),
        Some("password") => password(&config, &mut store, args),
        Some("list") => list(&store, args),
        Some("disable") => disabled(&mut store, args, true),
        Some("enable") => disabled(&mut store, args, false),
        Some("start") => transition(&config, &mut store, args, control::UserAction::Start),
        Some("stop") => transition(&config, &mut store, args, control::UserAction::Stop),
        Some("delete") => {
            if !args.iter().any(|arg| arg == "--yes") {
                return Err("user delete requires --yes".into());
            }
            transition(&config, &mut store, args, control::UserAction::Delete)
        }
        Some("rename") => rename(&config, &mut store, args),
        Some("rename-status") => rename_status(&store, args),
        Some("display-name") => display_name(&mut store, args),
        _ => Err(USAGE.into()),
    }
}

fn add(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let username = auth::validate_username(required(args, 1, "username")?)?;
    let mut role = "user".to_string();
    let mut php = config
        .php_versions
        .first()
        .cloned()
        .ok_or("no PHP versions are configured")?;
    let mut quota_mb = 0u64;
    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--role" => {
                role = required(args, index + 1, "--role value")?.to_string();
                index += 2;
            }
            "--php" => {
                php = required(args, index + 1, "--php value")?.to_string();
                index += 2;
            }
            "--quota-mb" => {
                quota_mb = required(args, index + 1, "--quota-mb value")?.parse()?;
                index += 2;
            }
            "--json" => index += 1,
            other => return Err(format!("unknown option `{other}`").into()),
        }
    }
    auth::validate_role(&role)?;
    hosting::validate_php(&php)?;
    let password = read_password()?;
    let hash = auth::hash_password(&password)?;
    let user = control::create_user(
        store,
        config,
        &store::NewUser {
            username,
            display_name: String::new(),
            role,
            php,
            quota_mb,
        },
        &hash,
        &password,
        None,
        super::now()?,
    )?;
    output(
        args,
        present::user(&user),
        &format!(
            "user {} id={} role={} state={} root={}",
            user.username, user.id, user.role, user.state, user.root
        ),
    )
}

fn password(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    let username = auth::validate_username(required(args, 1, "username")?)?;
    let user = store
        .user_by_login(&username)?
        .ok_or_else(|| format!("user {username} does not exist"))?;
    let password = read_password()?;
    control::set_user_password(store, config, user.id, &password, super::now()?)?;
    output(
        args,
        json!({ "username": username, "updated": true }),
        &format!("password updated for {username}"),
    )
}

fn list(store: &store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let users = store.users()?;
    if super::json_flag(args) {
        super::print_json(json!(users.iter().map(present::user).collect::<Vec<_>>()));
    } else {
        println!(
            "{:>6} {:<16} {:<6} {:<9} quota",
            "id", "username", "role", "state"
        );
        for user in users {
            println!(
                "{:>6} {:<16} {:<6} {:<9} {} MiB",
                user.id, user.username, user.role, user.state, user.quota_mb
            );
        }
    }
    Ok(())
}

fn disabled(
    store: &mut store::Store,
    args: &[String],
    disabled: bool,
) -> Result<(), Box<dyn Error>> {
    let username = auth::validate_username(required(args, 1, "username")?)?;
    store.set_disabled(&username, disabled)?;
    output(
        args,
        json!({ "username": username, "disabled": disabled }),
        &format!("user {username} disabled={disabled}"),
    )
}

fn transition(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
    action: control::UserAction,
) -> Result<(), Box<dyn Error>> {
    let id = parse_id(args.get(1).ok_or("user action needs an id")?)?;
    let user = control::user_action(store, config, id, action, None, super::now()?)?;
    if super::json_flag(args) {
        super::print_json(json!({ "id": user.id, "state": user.state }));
    } else {
        println!("user {} state={}", user.id, user.state);
    }
    Ok(())
}

fn rename(
    config: &config::Config,
    store: &mut store::Store,
    args: &[String],
) -> Result<(), Box<dyn Error>> {
    if !args.iter().any(|arg| arg == "--confirm") {
        return Err("user rename requires --confirm".into());
    }
    let id = parse_id(args.get(1).ok_or("user rename needs an id")?)?;
    let new_username = required(args, 2, "new username")?;
    let job = control::request_rename(store, config, id, new_username, None, super::now()?)?;
    if super::json_flag(args) {
        super::print_json(present::rename_job(&job));
    } else {
        println!(
            "rename job {} user={} {} -> {} status={}",
            job.id, job.user_id, job.old_username, job.new_username, job.status
        );
    }
    Ok(())
}

fn rename_status(store: &store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let id = parse_id(args.get(1).ok_or("user rename-status needs an id")?)?;
    let job = store
        .latest_rename_job(id)?
        .ok_or_else(|| format!("user {id} has no rename job"))?;
    if super::json_flag(args) {
        super::print_json(present::rename_job(&job));
    } else {
        println!(
            "rename job {} user={} {} -> {} status={} stage={} error={}",
            job.id,
            job.user_id,
            job.old_username,
            job.new_username,
            job.status,
            job.stage,
            job.error
        );
    }
    Ok(())
}

fn display_name(store: &mut store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let username = auth::validate_username(required(args, 1, "username")?)?;
    let display_name = required(args, 2, "display name")?;
    let user = control::update_display_name(store, &username, display_name, None, super::now()?)?;
    if super::json_flag(args) {
        super::print_json(present::user(&user));
    } else {
        println!("user {} display_name={}", user.username, user.display_name);
    }
    Ok(())
}

fn parse_id(value: &str) -> Result<i64, Box<dyn Error>> {
    let id: i64 = value.parse().map_err(|_| "user id must be a number")?;
    hosting::validate_id(id)?;
    Ok(id)
}

fn required<'a>(args: &'a [String], index: usize, name: &str) -> Result<&'a str, Box<dyn Error>> {
    args.get(index)
        .map(String::as_str)
        .ok_or_else(|| format!("{name} is required").into())
}

fn read_password() -> Result<String, Box<dyn Error>> {
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    auth::validate_password(&line)?;
    Ok(line)
}

fn output(
    args: &[String],
    json_value: serde_json::Value,
    human: &str,
) -> Result<(), Box<dyn Error>> {
    if super::json_flag(args) {
        super::print_json(json_value);
    } else {
        println!("{human}");
    }
    Ok(())
}
