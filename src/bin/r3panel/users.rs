//! Panel user administration.
//!
//! Passwords are read from stdin, never argv: they must not appear in `ps` or
//! shell history. The first root user is the bootstrap step for the API.

use std::error::Error;
use std::io;
use std::path::Path;

use r3panel::{auth, config, present, store, tenants};
use serde_json::json;

const USAGE: &str = "usage: user add <username> [--role root|user] | \
user password <username> | user list | user disable <username> | \
user enable <username> | user grant <username> <id> | user revoke <username> <id>";

pub fn run(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    match args.first().map(String::as_str) {
        Some("add") => add(&mut store, args),
        Some("password") => password(&mut store, args),
        Some("list") => list(&store, args),
        Some("disable") => disabled(&mut store, args, true),
        Some("enable") => disabled(&mut store, args, false),
        Some("grant") => assignment(&mut store, args, true),
        Some("revoke") => assignment(&mut store, args, false),
        _ => Err(USAGE.into()),
    }
}

fn add(store: &mut store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let username = auth::validate_username(required(args, 1, "username")?)?;
    let mut role = "user".to_string();
    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--role" => {
                role = required(args, index + 1, "--role value")?.to_string();
                index += 2;
            }
            "--json" => index += 1,
            other => return Err(format!("unknown option `{other}`").into()),
        }
    }
    auth::validate_role(&role)?;
    let password = read_password()?;
    let hash = auth::hash_password(&password)?;
    let user = store.create_user(&username, &hash, &role, super::now()?)?;
    output(
        args,
        present::user(&user),
        &format!("user {} role={}", user.username, user.role),
    )
}

fn password(store: &mut store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let username = auth::validate_username(required(args, 1, "username")?)?;
    let password = read_password()?;
    let hash = auth::hash_password(&password)?;
    store.set_password(&username, &hash)?;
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
        println!("{:>6} {:<16} {:<6} status", "id", "username", "role");
        for user in users {
            println!(
                "{:>6} {:<16} {:<6} {}",
                user.id,
                user.username,
                user.role,
                if user.disabled { "disabled" } else { "enabled" }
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

fn assignment(
    store: &mut store::Store,
    args: &[String],
    grant: bool,
) -> Result<(), Box<dyn Error>> {
    let username = auth::validate_username(required(args, 1, "username")?)?;
    let id: i64 = required(args, 2, "tenant id")?.parse()?;
    tenants::validate_id(id)?;
    if grant {
        store.grant_tenant(&username, id)?;
    } else {
        store.revoke_tenant(&username, id)?;
    }
    output(
        args,
        json!({ "username": username, "tenant_id": id, "granted": grant }),
        &format!("user {username} tenant {id} granted={grant}"),
    )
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
