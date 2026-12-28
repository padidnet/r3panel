//! Per-user notification inbox commands.

use std::error::Error;
use std::path::Path;

use r3panel::{config, control, present, store};
use serde_json::json;

const USAGE: &str = "\
usage: notification list <username|id> [--json] |
       notification read <username|id> [<id> | --all] [--json]";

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
        "read" => read(&mut store, args),
        _ => Err(USAGE.into()),
    }
}

fn list(store: &store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let user = args
        .get(1)
        .ok_or("notification list needs a username or id")?;
    for argument in args.iter().skip(2) {
        if argument != "--json" {
            return Err(format!(
                "unexpected argument `{argument}`; usage: notification list <username|id> [--json]"
            )
            .into());
        }
    }
    let id = super::resolve_user(store, user)?;
    let items = control::list_notifications(store, id)?;
    if super::json_flag(args) {
        super::print_json(json!(items
            .iter()
            .map(present::notification)
            .collect::<Vec<_>>()));
    } else {
        for item in &items {
            println!(
                "{} [{}] {} read={} {}",
                item.id,
                item.severity,
                item.category,
                item.read_at.is_some(),
                item.message
            );
        }
    }
    Ok(())
}

fn read(store: &mut store::Store, args: &[String]) -> Result<(), Box<dyn Error>> {
    let user = args
        .get(1)
        .ok_or("notification read needs a username or id")?;
    let id = super::resolve_user(store, user)?;
    let mut notification_id = None;
    let mut all = false;
    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--json" => index += 1,
            "--all" if !all && notification_id.is_none() => {
                all = true;
                index += 1;
            }
            value if !value.starts_with("--") && notification_id.is_none() && !all => {
                notification_id = Some(
                    value
                        .parse::<i64>()
                        .ok()
                        .filter(|value| *value > 0)
                        .ok_or("notification id must be a positive integer")?,
                );
                index += 1;
            }
            other => {
                return Err(format!(
                    "unexpected argument `{other}`; usage: notification read <username|id> [<id> | --all] [--json]"
                )
                .into())
            }
        }
    }
    if notification_id.is_none() && !all {
        return Err("notification read requires an id or --all".into());
    }
    let updated =
        control::mark_notifications_read(store, id, notification_id, all, None, super::now()?)?;
    if super::json_flag(args) {
        super::print_json(json!({ "updated": updated }));
    } else {
        println!("notifications updated={updated}");
    }
    Ok(())
}
