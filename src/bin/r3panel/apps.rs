//! Long-running app administration commands.

use std::error::Error;
use std::path::Path;

use r3panel::{config, control, present, store};

fn bool_value(flag: &str, value: &str) -> Result<bool, Box<dyn Error>> {
    match value {
        "true" | "yes" | "1" => Ok(true),
        "false" | "no" | "0" => Ok(false),
        _ => Err(format!("{flag} must be true or false").into()),
    }
}

fn bool_option(args: &[String], index: &mut usize, flag: &str) -> Result<bool, Box<dyn Error>> {
    if let Some(next) = args.get(*index + 1) {
        if matches!(next.as_str(), "true" | "false" | "yes" | "no" | "1" | "0") {
            *index += 2;
            return bool_value(flag, next);
        }
    }
    *index += 1;
    Ok(true)
}

fn resolve_user(store: &store::Store, value: &str) -> Result<i64, Box<dyn Error>> {
    if let Ok(id) = value.parse::<i64>() {
        if store.user(id)?.is_some() {
            return Ok(id);
        }
    }
    store
        .user_by_login(value)?
        .map(|user| user.id)
        .ok_or_else(|| format!("user `{value}` does not exist").into())
}

fn resolve_app(
    store: &store::Store,
    user_id: i64,
    value: &str,
) -> Result<store::App, Box<dyn Error>> {
    if let Ok(id) = value.parse::<i64>() {
        if let Some(app) = store.app_by_id(id)?.filter(|app| app.user_id == user_id) {
            return Ok(app);
        }
    }
    store
        .app_by_name(user_id, value)?
        .ok_or_else(|| format!("app `{value}` does not exist").into())
}

fn fields_from_args(
    args: &[String],
    existing: Option<&store::App>,
) -> Result<(String, store::AppFields), Box<dyn Error>> {
    let mut fields = store::AppFields {
        name: existing.map(|app| app.name.clone()).unwrap_or_default(),
        runtime: existing
            .map(|app| app.runtime.clone())
            .unwrap_or_else(|| "python".to_string()),
        working_dir: existing
            .map(|app| app.working_dir.clone())
            .unwrap_or_else(|| ".".to_string()),
        command: existing.map(|app| app.command.clone()).unwrap_or_default(),
        env_json: existing
            .map(|app| app.env_json.clone())
            .unwrap_or_else(|| "{}".to_string()),
        port: existing.and_then(|app| app.port),
        autostart: existing.is_none_or(|app| app.autostart),
        enabled: existing.is_none_or(|app| app.enabled),
    };
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--json" => {
                index += 1;
            }
            "--name" => {
                fields.name = required(args, index + 1, "--name value")?.to_string();
                index += 2;
            }
            "--runtime" => {
                fields.runtime = required(args, index + 1, "--runtime value")?.to_string();
                index += 2;
            }
            "--working-dir" => {
                fields.working_dir = required(args, index + 1, "--working-dir value")?.to_string();
                index += 2;
            }
            "--command" => {
                fields.command = required(args, index + 1, "--command value")?.to_string();
                index += 2;
            }
            "--env" | "--env-json" => {
                fields.env_json = required(args, index + 1, "--env-json value")?.to_string();
                index += 2;
            }
            "--port" => {
                let value: u16 = required(args, index + 1, "--port value")?.parse()?;
                fields.port = Some(value);
                index += 2;
            }
            "--no-port" => {
                fields.port = None;
                index += 1;
            }
            "--autostart" => {
                fields.autostart = bool_option(args, &mut index, flag)?;
            }
            "--enabled" => {
                fields.enabled = bool_option(args, &mut index, flag)?;
            }
            other => return Err(format!("unknown app option `{other}`").into()),
        }
    }
    Ok((fields.name.clone(), fields))
}

fn only_json_tail(args: &[String], used: usize, usage: &str) -> Result<(), Box<dyn Error>> {
    for argument in args.iter().skip(used) {
        if argument != "--json" {
            return Err(format!("unexpected argument `{argument}`; {usage}").into());
        }
    }
    Ok(())
}

fn required<'a>(args: &'a [String], index: usize, name: &str) -> Result<&'a str, Box<dyn Error>> {
    args.get(index)
        .map(String::as_str)
        .ok_or_else(|| format!("{name} is required").into())
}

fn print_json(value: serde_json::Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string())
    );
}

pub fn run(config_path: &Path, args: &[String]) -> Result<(), Box<dyn Error>> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help" | "-h") {
        println!(
            "usage: app add|update|delete|list|start|stop|restart|deploy|logs|diagnostics <username> ... [--json]"
        );
        return Ok(());
    }
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    let json = args.iter().any(|arg| arg == "--json");
    match args[0].as_str() {
        "list" => {
            let user_id = resolve_user(&store, required(args, 1, "username")?)?;
            let apps = store.user_apps(user_id)?;
            if json {
                print_json(serde_json::json!(apps
                    .iter()
                    .map(present::app)
                    .collect::<Vec<_>>()));
            } else {
                for app in apps {
                    println!(
                        "{} {} user={} runtime={} port={} enabled={} autostart={}",
                        app.id,
                        app.name,
                        app.user_id,
                        app.runtime,
                        app.port
                            .map(|p| p.to_string())
                            .unwrap_or_else(|| "-".to_string()),
                        app.enabled,
                        app.autostart
                    );
                }
            }
            Ok(())
        }
        "add" => {
            let user_id = resolve_user(&store, required(args, 1, "username")?)?;
            let name = required(args, 2, "app name")?;
            let (_, mut fields) = fields_from_args(&args[3..], None)?;
            if fields.name.is_empty() {
                fields.name = name.to_string();
            }
            let app = control::add_app(
                &mut store,
                &config,
                user_id,
                &fields,
                None,
                r3panel::system::now(),
            )?;
            if json {
                print_json(present::app(&app));
            } else {
                println!(
                    "app {} {} runtime={} port={}",
                    app.id,
                    app.name,
                    app.runtime,
                    app.port
                        .map(|p| p.to_string())
                        .unwrap_or_else(|| "-".to_string())
                );
            }
            Ok(())
        }
        "update" => {
            let user_id = resolve_user(&store, required(args, 1, "username")?)?;
            let existing = resolve_app(&store, user_id, required(args, 2, "app name")?)?;
            let (_, fields) = fields_from_args(&args[3..], Some(&existing))?;
            let app = control::update_app(
                &mut store,
                &config,
                user_id,
                existing.id,
                &fields,
                None,
                r3panel::system::now(),
            )?;
            if json {
                print_json(present::app(&app));
            } else {
                println!("app {} {} updated", app.id, app.name);
            }
            Ok(())
        }
        "delete" => {
            let user_id = resolve_user(&store, required(args, 1, "username")?)?;
            let app = resolve_app(&store, user_id, required(args, 2, "app name")?)?;
            control::delete_app(
                &mut store,
                &config,
                user_id,
                app.id,
                None,
                r3panel::system::now(),
            )?;
            if json {
                print_json(serde_json::json!({"id": app.id, "removed": true}));
            } else {
                println!("app {} removed", app.name);
            }
            Ok(())
        }
        "start" | "stop" | "restart" | "deploy" => {
            let user_id = resolve_user(&store, required(args, 1, "username")?)?;
            let app = resolve_app(&store, user_id, required(args, 2, "app name")?)?;
            only_json_tail(
                args,
                3,
                "usage: app <start|stop|restart|deploy> <username> <app> [--json]",
            )?;
            let updated = control::app_action(
                &mut store,
                &config,
                user_id,
                app.id,
                args[0].as_str(),
                None,
                r3panel::system::now(),
            )?;
            if json {
                print_json(present::app(&updated));
            } else if args[0] == "deploy" {
                println!("app {} {} deploy queued", updated.id, updated.name);
            } else {
                println!(
                    "app {} {} enabled={}",
                    updated.id, updated.name, updated.enabled
                );
            }
            Ok(())
        }
        "logs" => {
            let user_id = resolve_user(&store, required(args, 1, "username")?)?;
            let app = resolve_app(&store, user_id, required(args, 2, "app name")?)?;
            let mut limit = 200u32;
            let mut index = 3;
            while index < args.len() {
                match args[index].as_str() {
                    "--json" => index += 1,
                    "--lines" => {
                        limit = required(args, index + 1, "--lines value")?.parse()?;
                        index += 2;
                    }
                    other => return Err(format!("unknown app logs option `{other}`").into()),
                }
            }
            let user = store
                .user(user_id)?
                .ok_or_else(|| format!("user {user_id} does not exist"))?;
            let (path, lines) = control::app_log_lines(&store, &config, &user, &app, limit)?;
            if json {
                print_json(present::app_logs(&path, &lines));
            } else {
                println!("{path}");
                for line in lines {
                    println!("{line}");
                }
            }
            Ok(())
        }
        "diagnostics" => {
            let user_id = resolve_user(&store, required(args, 1, "username")?)?;
            let app = resolve_app(&store, user_id, required(args, 2, "app name")?)?;
            only_json_tail(args, 3, "usage: app diagnostics <username> <app> [--json]")?;
            let user = store
                .user(user_id)?
                .ok_or_else(|| format!("user {user_id} does not exist"))?;
            let view = control::app_diagnostics(&store, &config, &user, &app)?;
            if json {
                print_json(present::app_diagnostics(&view));
            } else {
                println!(
                    "app {} {} healthy={} state={} sub_state={} pid={} restarts={} result={} exit_code={} memory_bytes={} tasks={} restart_policy={} restart_sec={} updated_at={}",
                    view.app.id,
                    view.app.name,
                    view.healthy,
                    view.status.state,
                    view.status.sub_state,
                    view.status.pid,
                    view.status.restarts,
                    view.status.result,
                    view.status.exit_code,
                    view.status.memory_bytes,
                    view.status.tasks,
                    view.restart_policy,
                    view.restart_sec,
                    view.status.updated_at
                );
                if !view.status.last_error.is_empty() {
                    println!("last_error: {}", view.status.last_error);
                }
                if let Some(job) = &view.latest_deployment {
                    println!(
                        "latest_deployment id={} status={} stage={} error={}",
                        job.id, job.status, job.stage, job.error
                    );
                    if !job.output.is_empty() {
                        println!("{}", job.output);
                    }
                }
                println!("{}", view.log_path);
                for line in &view.log_lines {
                    println!("{line}");
                }
            }
            Ok(())
        }
        _ => Err("usage: app add|update|delete|list|start|stop|restart|logs <username> ...".into()),
    }
}
