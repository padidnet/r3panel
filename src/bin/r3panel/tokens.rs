//! Scoped API token management CLI (break-glass/local operator access).

use std::error::Error;
use std::path::Path;

use r3panel::{config, control, present, store};
use serde_json::json;

const USAGE: &str = "\
usage: token list <username|id> [--json] |
       token add <username|id> --name NAME --scope SCOPE [--scope SCOPE ...] [--expires-at EPOCH] [--json] |
       token revoke <username|id> <token-id> [--json]";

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
        "list" => list(&store, args),
        "add" => add(&mut store, args),
        "revoke" => revoke(&mut store, args),
        _ => Err(USAGE.into()),
    }
}

fn only_json_tail(args: &[String], used: usize, usage: &str) -> Result<(), Box<dyn Error>> {
    for argument in args.iter().skip(used) {
        if argument != "--json" {
            return Err(format!("unexpected argument `{argument}`; {usage}").into());
        }
    }
    Ok(())
}

fn list(store: &store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let user = required(args, 1, "user")?;
    only_json_tail(args, 2, "usage: token list <username|id> [--json]")?;
    let user_id = super::resolve_user(store, user)?;
    let tokens = control::list_api_tokens(store, user_id)?;
    if super::json_flag(args) {
        super::print_json(json!(tokens
            .iter()
            .map(present::api_token)
            .collect::<Vec<_>>()));
    } else {
        for token in &tokens {
            println!(
                "{} name={} scopes={} created_at={} expires_at={} last_used_at={}",
                token.id,
                token.name,
                token.scopes.join(","),
                token.created_at,
                token
                    .expires_at
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "never".to_string()),
                token
                    .last_used_at
                    .map(|value| value.to_string())
                    .unwrap_or_else(|| "never".to_string())
            );
        }
    }
    Ok(())
}

fn add(store: &mut store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let user = required(args, 1, "user")?;
    let user_id = super::resolve_user(store, user)?;
    let mut name: Option<String> = None;
    let mut scopes: Vec<String> = Vec::new();
    let mut expires_at: Option<i64> = None;
    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--name" => {
                name = Some(required(args, index + 1, "--name value")?.to_string());
                index += 2;
            }
            "--scope" => {
                let value = required(args, index + 1, "--scope value")?;
                for scope in value.split(',') {
                    scopes.push(scope.trim().to_string());
                }
                index += 2;
            }
            "--expires-at" => {
                expires_at = Some(
                    required(args, index + 1, "--expires-at epoch")?
                        .parse::<i64>()
                        .map_err(|_| "--expires-at must be a Unix timestamp")?,
                );
                index += 2;
            }
            "--json" => index += 1,
            other => {
                return Err(format!(
                    "unexpected argument `{other}`; usage: token add <username|id> --name NAME --scope SCOPE [--scope SCOPE ...] [--expires-at EPOCH] [--json]"
                )
                .into())
            }
        }
    }
    let name = name.ok_or("token add requires --name NAME")?;
    if scopes.is_empty() {
        return Err("token add requires at least one --scope SCOPE".into());
    }
    let created = control::create_api_token(
        store,
        user_id,
        &name,
        &scopes,
        expires_at,
        None,
        super::now()?,
    )?;
    if super::json_flag(args) {
        super::print_json(present::api_token_created(&created));
    } else {
        println!(
            "token {} name={} scopes={} expires_at={}",
            created.record.id,
            created.record.name,
            created.record.scopes.join(","),
            created
                .record
                .expires_at
                .map(|value| value.to_string())
                .unwrap_or_else(|| "never".to_string())
        );
        println!("secret {}", created.token);
    }
    Ok(())
}

fn revoke(store: &mut store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let user = required(args, 1, "user")?;
    let token_id = required(args, 2, "token-id")?
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or("token-id must be a positive integer")?;
    only_json_tail(
        args,
        3,
        "usage: token revoke <username|id> <token-id> [--json]",
    )?;
    let user_id = super::resolve_user(store, user)?;
    control::revoke_api_token(store, user_id, token_id, None, super::now()?)?;
    if super::json_flag(args) {
        super::print_json(json!({ "id": token_id, "removed": true }));
    } else {
        println!("token {token_id} revoked for user {user}");
    }
    Ok(())
}

fn required<'a>(args: &'a [String], index: usize, what: &str) -> Result<&'a str, Box<dyn Error>> {
    args.get(index)
        .map(String::as_str)
        .ok_or_else(|| format!("missing {what}").into())
}
