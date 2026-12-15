//! Hosting user administration.
//!
//! Hosting-user administration, modeled on Linux account tools.
//!
//! Passwords are never accepted in argv. On a terminal `user add`/`user
//! password` prompt twice with echo disabled like `adduser`/`passwd`; when
//! stdin is not a terminal (scripts), one password line is read from stdin.

use std::error::Error;
use std::io::{self, IsTerminal, Write};
use std::path::Path;

use r3panel::{auth, config, control, hosting, present, store};
use rustix::termios::{tcgetattr, tcsetattr, LocalModes, OptionalActions};
use serde_json::json;

const USAGE: &str = "usage: user add <username> [--role root|user] [--php V] [--quota-mb N] [--display-name LABEL] | \
user password <username> | user list | user disable <username> | user enable <username> | \
user start <username|id> | user stop <username|id> | user delete <username|id> --yes | \
user rename <username|id> <new-username> --confirm | user rename-status <username|id> | \
user display-name <username> <label>";

pub fn run(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help" | "-h") {
        println!("{USAGE}");
        return Ok(());
    }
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
    let mut display_name = String::new();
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
            "--display-name" | "--comment" => {
                display_name = required(args, index + 1, "--display-name value")?.to_string();
                index += 2;
            }
            "--json" => index += 1,
            other => return Err(format!("unknown option `{other}`").into()),
        }
    }
    auth::validate_role(&role)?;
    hosting::validate_php(&php)?;
    hosting::validate_display_name(&display_name)?;
    let password = read_password()?;
    let hash = auth::hash_password(&password)?;
    let user = control::create_user(
        store,
        config,
        &store::NewUser {
            username,
            display_name,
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
    let id = super::resolve_user(
        store,
        args.get(1).ok_or("user action needs a username or id")?,
    )?;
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
    let id = super::resolve_user(
        store,
        args.get(1).ok_or("user rename needs a username or id")?,
    )?;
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
    let id = super::resolve_user(
        store,
        args.get(1)
            .ok_or("user rename-status needs a username or id")?,
    )?;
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

fn required<'a>(args: &'a [String], index: usize, name: &str) -> Result<&'a str, Box<dyn Error>> {
    args.get(index)
        .map(String::as_str)
        .ok_or_else(|| format!("{name} is required").into())
}

fn read_password() -> Result<String, Box<dyn Error>> {
    if io::stdin().is_terminal() {
        read_password_interactive()
    } else {
        let password = read_password_line()?;
        auth::validate_password(&password)?;
        Ok(password)
    }
}

fn read_password_line() -> Result<String, Box<dyn Error>> {
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    Ok(line)
}

fn read_hidden(prompt: &str) -> Result<String, Box<dyn Error>> {
    let fd = rustix::stdio::stdin();
    let original = tcgetattr(fd)?;
    let mut hidden = original.clone();
    hidden.local_modes.remove(LocalModes::ECHO);
    write!(io::stderr(), "{prompt}")?;
    io::stderr().flush()?;
    tcsetattr(fd, OptionalActions::Now, &hidden)?;
    let password = read_password_line();
    let restore = tcsetattr(fd, OptionalActions::Now, &original);
    let _ = writeln!(io::stderr());
    restore?;
    password
}

fn read_password_interactive() -> Result<String, Box<dyn Error>> {
    const ATTEMPTS: usize = 3;
    for attempt in 1..=ATTEMPTS {
        let first = read_hidden("New password: ")?;
        if let Err(error) = auth::validate_password(&first) {
            eprintln!("r3panel: {error}");
            if attempt == ATTEMPTS {
                return Err(error.into());
            }
            continue;
        }
        let second = read_hidden("Retype new password: ")?;
        if first != second {
            eprintln!("Sorry, passwords do not match.");
            if attempt == ATTEMPTS {
                return Err("passwords do not match".into());
            }
            continue;
        }
        return Ok(first);
    }
    Err("password setup cancelled".into())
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
