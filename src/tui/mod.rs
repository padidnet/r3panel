//! Interactive terminal UI over the shared in-process service layer.
//!
//! The TUI never invokes the CLI or HTTP API. It reads through `store` and
//! `system`, mutates through `control`, and keeps rendering/state transitions
//! in separate pure modules for `TestBackend` tests.

pub mod actions;
pub mod apply;
pub mod model;
pub mod ui;

use std::error::Error;
use std::io::{self, stdout, IsTerminal};
use std::path::Path;

use crossterm::cursor;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::{config, store};

use self::apply::apply_effect;
use self::model::{apply_key, load, Key, TuiState};

/// Enter the terminal UI and block until the operator quits.
pub fn run(config_path: &Path) -> Result<(), Box<dyn Error>> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err("tui requires an interactive terminal".into());
    }
    let config = config::Config::load(config_path)?;
    let database = config.state_dir.join("state.db");
    if !database.is_file() {
        return Err(format!("database {} missing (run init)", database.display()).into());
    }
    let mut store = store::Store::open(&database)?;
    store.migrate()?;
    let data = load(&store, &config)?;
    let mut state = TuiState::new(data);
    install_panic_hook();
    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(stdout());
    let mut terminal = Terminal::new(backend)?;
    terminal.hide_cursor()?;
    terminal.clear()?;
    event_loop(&mut terminal, &mut store, &config, &mut state)
}

type PanelTerminal = Terminal<CrosstermBackend<io::Stdout>>;

fn event_loop(
    terminal: &mut PanelTerminal,
    store: &mut store::Store,
    config: &config::Config,
    state: &mut TuiState,
) -> Result<(), Box<dyn Error>> {
    while !state.should_quit {
        terminal.draw(|frame| ui::render(frame, state))?;
        let Event::Key(key) = event::read()? else {
            continue;
        };
        let Some(key) = map_key(key) else {
            continue;
        };
        if let Some(effect) = apply_key(state, key) {
            apply_effect(store, config, state, effect);
        }
    }
    Ok(())
}

fn map_key(event: KeyEvent) -> Option<Key> {
    if event.kind != KeyEventKind::Press {
        return None;
    }
    match event.code {
        KeyCode::Up => Some(Key::Up),
        KeyCode::Down => Some(Key::Down),
        KeyCode::Left => Some(Key::Left),
        KeyCode::Right => Some(Key::Right),
        KeyCode::Tab => Some(Key::Tab),
        KeyCode::BackTab => Some(Key::BackTab),
        KeyCode::Enter => Some(Key::Enter),
        KeyCode::Esc => Some(Key::Esc),
        KeyCode::Backspace => Some(Key::Backspace),
        KeyCode::Home => Some(Key::Home),
        KeyCode::End => Some(Key::End),
        KeyCode::Char('c') if event.modifiers.contains(KeyModifiers::CONTROL) => Some(Key::CtrlC),
        KeyCode::Char(character) => Some(Key::Char(character)),
        _ => None,
    }
}

fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(stdout(), LeaveAlternateScreen, cursor::Show);
        previous(info);
    }));
}

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        if let Err(error) = execute!(stdout(), EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(error);
        }
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(stdout(), LeaveAlternateScreen, cursor::Show);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packages::PackageFields;
    use crate::tui::model::Effect;
    use std::fs;

    fn fixture(name: &str) -> (std::path::PathBuf, config::Config, store::Store) {
        let root = std::env::temp_dir().join(format!("r3panel-tui-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("state")).unwrap();
        fs::create_dir_all(root.join("homes")).unwrap();
        fs::create_dir_all(root.join("run")).unwrap();
        let path = root.join("r3panel.conf");
        fs::write(
            &path,
            format!(
                "state_dir = {}\nuser_root = {}\nrun_dir = {}\nnginx_map = {}\nquota_backend = none\n",
                root.join("state").display(),
                root.join("homes").display(),
                root.join("run").display(),
                root.join("map").display()
            ),
        )
        .unwrap();
        let config = config::Config::load(&path).unwrap();
        let mut store = store::Store::open(&config.state_dir.join("state.db")).unwrap();
        store.migrate().unwrap();
        (root, config, store)
    }

    #[test]
    fn load_and_effects_use_shared_service_layer() {
        let (root, config, mut store) = fixture("effects");
        let package = store
            .add_package(
                &PackageFields {
                    name: "starter".to_string(),
                    quota_mb: 512,
                    quota_inodes: 0,
                    bandwidth_mb: 0,
                    cpu_quota_percent: 0,
                    memory_limit_mb: 0,
                    io_weight: 0,
                    max_processes: 0,
                    bandwidth_rate_kbps: 0,
                    max_domains: 1,
                    max_databases: 1,
                    max_ssh_keys: 1,
                    max_cron_jobs: 1,
                    sftp_enabled: true,
                    webdav_enabled: true,
                    ssh_shell_enabled: false,
                    php_enabled: true,
                    php_mode: "shared".to_string(),
                    max_apps: 0,
                    cron_enabled: true,
                    default_php: "8.2".to_string(),
                },
                1,
            )
            .unwrap();
        let hash = crate::auth::hash_password("correct horse battery").unwrap();
        let user = store
            .add_user(
                &store::NewUser {
                    username: "alice".to_string(),
                    display_name: String::new(),
                    email: String::new(),
                    role: "user".to_string(),
                    php: "8.2".to_string(),
                    quota_mb: 0,
                },
                &hash,
                2,
                30_000,
                &config.user_root,
            )
            .unwrap();
        let data = load(&store, &config).unwrap();
        assert_eq!(data.users.len(), 1);
        assert_eq!(data.status.packages, 1);
        assert_eq!(data.status.queue_pending, Vec::<i64>::new());
        let mut state = TuiState::new(data);

        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::SetUserPackage {
                user_id: user.id,
                username: "alice".to_string(),
                package_id: Some(package.id),
                package_label: "starter".to_string(),
            },
        );
        assert!(state.message.as_ref().is_some_and(|m| !m.error));
        assert_eq!(state.data.users[0].package_id, Some(package.id));
        assert_eq!(state.data.users[0].quota_mb, 512);
        assert!(state.data.status.queue_pending.contains(&user.id));

        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::StartUser {
                id: user.id,
                username: "alice".to_string(),
            },
        );
        assert!(state.message.as_ref().is_some_and(|m| !m.error));
        assert_eq!(state.data.users[0].state, "starting");

        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::StopUser {
                id: user.id,
                username: "alice".to_string(),
            },
        );
        assert!(state.message.as_ref().is_some_and(|m| !m.error));
        assert_eq!(state.data.users[0].state, "stopping");

        apply_effect(&mut store, &config, &mut state, Effect::Refresh);
        assert_eq!(
            state.message.as_ref().map(|m| m.text.as_str()),
            Some("refreshed")
        );
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::SetAuditLimit { limit: 5 },
        );
        assert_eq!(state.audit_limit, 5);
        assert_eq!(
            state.message.as_ref().map(|m| m.text.as_str()),
            Some("audit limit set to 5")
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    #[allow(clippy::cognitive_complexity)]
    fn apply_effect_executes_mutation_families() {
        let (root, config, mut store) = fixture("all-actions");
        let data = load(&store, &config).unwrap();
        let mut state = TuiState::new(data);

        let fields = crate::packages::PackageFields {
            name: "starter".to_string(),
            quota_mb: 1024,
            quota_inodes: 0,
            bandwidth_mb: 0,
            cpu_quota_percent: 0,
            memory_limit_mb: 0,
            io_weight: 0,
            max_processes: 0,
            bandwidth_rate_kbps: 0,
            max_domains: 5,
            max_databases: 5,
            max_ssh_keys: 5,
            max_cron_jobs: 5,
            sftp_enabled: true,
            webdav_enabled: true,
            ssh_shell_enabled: false,
            php_enabled: true,
            php_mode: "shared".to_string(),
            max_apps: 0,
            cron_enabled: true,
            default_php: "8.2".to_string(),
        };
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::AddPackage { fields },
        );
        assert!(state.message.as_ref().is_some_and(|message| !message.error));
        assert_eq!(state.data.packages.len(), 1);
        let package_id = state.data.packages[0].id;

        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::AddUser {
                username: "carol".to_string(),
                display_name: String::new(),
                email: String::new(),
                password: "correct horse battery".to_string(),
                allow_weak_password: false,
                role: "user".to_string(),
                php: None,
                quota_mb: None,
                quota_inodes: None,
                bandwidth_mb: None,
                max_domains: None,
                max_databases: None,
                max_ssh_keys: None,
                max_cron_jobs: None,
                package_id: Some(package_id),
            },
        );
        assert!(
            state.message.as_ref().is_some_and(|message| !message.error),
            "{:?}",
            state.message
        );
        let user_id = state.data.users[0].id;
        let username = state.data.users[0].username.clone();

        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::SetDisplayName {
                user_id,
                username: username.clone(),
                display_name: "Carol".to_string(),
            },
        );
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::SetEmail {
                user_id,
                username: username.clone(),
                email: "carol@example.com".to_string(),
            },
        );
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::SetUserPassword {
                user_id,
                username: username.clone(),
                password: "carol new correct horse battery".to_string(),
            },
        );
        assert!(state.message.as_ref().is_some_and(|message| !message.error));
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::SetUserDisabled {
                user_id,
                username: username.clone(),
                disabled: true,
            },
        );
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::SetUserRole {
                user_id,
                username: username.clone(),
                role: "user".to_string(),
            },
        );
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::SetUserOverrides {
                user_id,
                username: username.clone(),
                patch: crate::control::OverridePatch {
                    quota_mb: Some(Some(2048)),
                    ..crate::control::OverridePatch::default()
                },
                clear_all: false,
            },
        );
        assert_eq!(state.data.users[0].quota_mb, 2048);

        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::AddDomain {
                user_id,
                username: username.clone(),
                host: "shop.example.com".to_string(),
                options: crate::control::DomainOptions {
                    web_path: Some("sites/shop".to_string()),
                    php: Some("8.2".to_string()),
                    ..crate::control::DomainOptions::default()
                },
            },
        );
        assert!(
            state.message.as_ref().is_some_and(|message| !message.error),
            "{:?}",
            state.message
        );
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::UpdateDomain {
                user_id,
                username: username.clone(),
                host: "shop.example.com".to_string(),
                options: crate::control::DomainOptions {
                    web_path: Some("public_html".to_string()),
                    ..crate::control::DomainOptions::default()
                },
            },
        );
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::VerifyDomain {
                user_id,
                username: username.clone(),
                host: "shop.example.com".to_string(),
            },
        );
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::RemoveDomain {
                user_id,
                username: username.clone(),
                host: "shop.example.com".to_string(),
            },
        );
        assert_eq!(state.data.domains.len(), 0);

        let public_key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMQGMOBDD8CX7sPw+jpllYLxVjEUUYDt6JElenNBXORX laptop".to_string();
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::AddKey {
                user_id,
                username: username.clone(),
                name: "laptop".to_string(),
                public_key,
            },
        );
        assert!(
            state.message.as_ref().is_some_and(|message| !message.error),
            "{:?}",
            state.message
        );
        let key_id = state.data.keys[0].key.id;
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::RemoveKey {
                user_id,
                username: username.clone(),
                key_id,
                name: "laptop".to_string(),
            },
        );

        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::AddDatabase {
                user_id,
                username: username.clone(),
                name: "appdb".to_string(),
                password_user: false,
            },
        );
        assert!(
            state.message.as_ref().is_some_and(|message| !message.error),
            "{:?}",
            state.message
        );
        let database_id = state.data.databases[0].database.id;
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::SetDatabasePassword {
                user_id,
                username: username.clone(),
                database_id,
                name: "carol_appdb".to_string(),
                enabled: true,
            },
        );
        assert!(state.message.as_ref().is_some_and(|message| !message.error));
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::RotateDatabasePassword {
                user_id,
                username: username.clone(),
                database_id,
                name: "carol_appdb".to_string(),
            },
        );
        assert!(state.message.as_ref().is_some_and(|message| !message.error));
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::RevealDatabasePassword {
                user_id,
                username: username.clone(),
                database_id,
                name: "carol_appdb".to_string(),
            },
        );
        assert!(state.message.as_ref().is_some_and(|message| !message.error));
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::AddBackup {
                user_id,
                username: username.clone(),
                database_id,
                label: "nightly".to_string(),
                size_bytes: 10,
                checksum_sha256: None,
                status: None,
            },
        );
        assert_eq!(state.data.backups.len(), 1);
        let backup_id = state.data.backups[0].backup.id;
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::RemoveBackup {
                user_id,
                username: username.clone(),
                database_id,
                database_name: "carol_appdb".to_string(),
                backup_id,
            },
        );
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::RemoveDatabase {
                user_id,
                username: username.clone(),
                database_id,
                name: "carol_appdb".to_string(),
            },
        );

        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::AddCronJob {
                user_id,
                username: username.clone(),
                schedule: "*/5 * * * *".to_string(),
                command: "echo hi".to_string(),
                enabled: true,
                timeout_seconds: None,
                memory_mb: None,
            },
        );
        assert!(
            state.message.as_ref().is_some_and(|message| !message.error),
            "{:?}",
            state.message
        );
        let job_id = state.data.cron[0].job.id;
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::UpdateCronJob {
                user_id,
                username: username.clone(),
                job_id,
                schedule: None,
                command: None,
                enabled: Some(false),
                timeout_seconds: Some(60),
                memory_mb: Some(128),
            },
        );
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::RemoveCronJob {
                user_id,
                username: username.clone(),
                job_id,
            },
        );
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::SetUserPackage {
                user_id,
                username: username.clone(),
                package_id: None,
                package_label: "none".to_string(),
            },
        );
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::UpdatePackage {
                id: package_id,
                name: "starter".to_string(),
                fields: crate::packages::PackageFields {
                    name: "starter".to_string(),
                    quota_mb: 2048,
                    quota_inodes: 0,
                    bandwidth_mb: 0,
                    cpu_quota_percent: 0,
                    memory_limit_mb: 0,
                    io_weight: 0,
                    max_processes: 0,
                    bandwidth_rate_kbps: 0,
                    max_domains: 5,
                    max_databases: 5,
                    max_ssh_keys: 5,
                    max_cron_jobs: 5,
                    sftp_enabled: true,
                    webdav_enabled: true,
                    ssh_shell_enabled: false,
                    php_enabled: true,
                    php_mode: "shared".to_string(),
                    max_apps: 0,
                    cron_enabled: true,
                    default_php: "8.2".to_string(),
                },
            },
        );
        assert!(state.message.as_ref().is_some_and(|message| !message.error));
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::RemovePackage {
                id: package_id,
                name: "starter".to_string(),
            },
        );
        assert!(state.message.as_ref().is_some_and(|message| !message.error));
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::DeleteUser {
                id: user_id,
                username,
            },
        );
        assert!(state.message.as_ref().is_some_and(|message| !message.error));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn apply_effect_requests_rename_for_stopped_user() {
        let (root, config, mut store) = fixture("rename-action");
        let hash = crate::auth::hash_password("correct horse battery").unwrap();
        let user = store
            .add_user(
                &store::NewUser {
                    username: "alice".to_string(),
                    display_name: String::new(),
                    email: String::new(),
                    role: "user".to_string(),
                    php: "8.2".to_string(),
                    quota_mb: 0,
                },
                &hash,
                1,
                30_000,
                &config.user_root,
            )
            .unwrap();
        store
            .set_state(user.id, crate::hosting::State::Stopped, 2)
            .unwrap();
        let data = load(&store, &config).unwrap();
        let mut state = TuiState::new(data);
        apply_effect(
            &mut store,
            &config,
            &mut state,
            Effect::RenameUser {
                user_id: user.id,
                username: "alice".to_string(),
                new_username: "alice2".to_string(),
            },
        );
        assert!(
            state.message.as_ref().is_some_and(|message| !message.error),
            "{:?}",
            state.message
        );
        assert_eq!(state.data.jobs.active_rename_jobs.len(), 1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn map_key_ignores_releases_and_maps_navigation() {
        let press = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE);
        assert_eq!(map_key(press), Some(Key::Char('j')));
        let release =
            KeyEvent::new_with_kind(KeyCode::Down, KeyModifiers::NONE, KeyEventKind::Release);
        assert_eq!(map_key(release), None);
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(map_key(ctrl_c), Some(Key::CtrlC));
    }
}
