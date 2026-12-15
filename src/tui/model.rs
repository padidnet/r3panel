//! Pure TUI state and key transitions.
//!
//! The reducer never touches the terminal or SQLite: it maps a key to a state
//! change and, for mutations, an [`Effect`] the runtime executes through the
//! shared service layer. This keeps navigation and action confirmation
//! deterministic and unit-testable.

use crate::{config, packages, store, system};

/// Screens in tab order.
pub const SCREENS: [Screen; 9] = [
    Screen::Dashboard,
    Screen::Users,
    Screen::Packages,
    Screen::Domains,
    Screen::Databases,
    Screen::Keys,
    Screen::Cron,
    Screen::Audit,
    Screen::Jobs,
];

/// Top-level TUI screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Panel overview and counts.
    Dashboard,
    /// Hosting users.
    Users,
    /// Hosting packages.
    Packages,
    /// Domain bindings.
    Domains,
    /// Databases across users.
    Databases,
    /// SSH keys across users.
    Keys,
    /// Cron jobs across users.
    Cron,
    /// Recent audit records.
    Audit,
    /// Queue and rename maintenance jobs.
    Jobs,
}

impl Screen {
    /// Zero-based screen index.
    pub fn index(self) -> usize {
        SCREENS
            .iter()
            .position(|screen| *screen == self)
            .unwrap_or(0)
    }

    /// Short display title.
    pub fn title(self) -> &'static str {
        match self {
            Self::Dashboard => "Dashboard",
            Self::Users => "Users",
            Self::Packages => "Packages",
            Self::Domains => "Domains",
            Self::Databases => "Databases",
            Self::Keys => "Keys",
            Self::Cron => "Cron",
            Self::Audit => "Audit",
            Self::Jobs => "Jobs",
        }
    }
}

/// A database row joined with its owning username.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseRow {
    /// Owning username.
    pub username: String,
    /// Database record.
    pub database: store::UserDatabase,
}

/// An SSH key row joined with its owning username.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRow {
    /// Owning username.
    pub username: String,
    /// Key record.
    pub key: store::UserKey,
}

/// Current-month bandwidth row for one user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BandwidthRow {
    /// User id.
    pub user_id: i64,
    /// Usage and effective limit.
    pub view: system::UserBandwidthView,
}

/// A cron job row joined with its owning username.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronRow {
    /// Owning username.
    pub username: String,
    /// Cron job record.
    pub job: store::CronJob,
}

/// Data loaded for display on every screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Data {
    /// Aggregate panel status.
    pub status: system::Status,
    /// Hosting users, ordered by username.
    pub users: Vec<store::User>,
    /// Package definitions, ordered by name.
    pub packages: Vec<packages::Package>,
    /// Domain bindings, ordered by host.
    pub domains: Vec<store::Domain>,
    /// Databases across all users.
    pub databases: Vec<DatabaseRow>,
    /// SSH keys across all users.
    pub keys: Vec<KeyRow>,
    /// Cron jobs across all users.
    pub cron: Vec<CronRow>,
    /// Latest audit records, newest first.
    pub audit: Vec<store::AuditEntry>,
    /// Queue and active rename jobs.
    pub jobs: system::Jobs,
    /// Current-month bandwidth usage per user.
    pub bandwidth: Vec<BandwidthRow>,
}

impl Data {
    /// Resolve a package id to its display name.
    pub fn package_name(&self, id: Option<i64>) -> String {
        id.and_then(|id| {
            self.packages
                .iter()
                .find(|package| package.id == id)
                .map(|package| package.name.clone())
        })
        .unwrap_or_else(|| "none".to_string())
    }

    /// Current-month bandwidth row for one user.
    pub fn bandwidth_for(&self, user_id: i64) -> Option<&system::UserBandwidthView> {
        self.bandwidth
            .iter()
            .find(|row| row.user_id == user_id)
            .map(|row| &row.view)
    }

    /// Resolve a user id to its username.
    pub fn username(&self, id: i64) -> String {
        self.users
            .iter()
            .find(|user| user.id == id)
            .map(|user| user.username.clone())
            .unwrap_or_else(|| format!("#{id}"))
    }
}

/// Load all TUI data through shared store/system operations.
pub fn load(store: &store::Store, config: &config::Config) -> Result<Data, system::SystemError> {
    let status = system::status(store, config)?;
    let users = store.users()?;
    let packages = store.packages()?;
    let domains = store.domains()?;
    let audit = system::audit(store, 200)?;
    let jobs = system::jobs(store, config)?;
    let mut databases = Vec::new();
    let mut keys = Vec::new();
    let mut cron = Vec::new();
    let mut bandwidth = Vec::new();
    let now = system::now();
    for user in &users {
        bandwidth.push(BandwidthRow {
            user_id: user.id,
            view: system::user_bandwidth(store, user.id, now)?,
        });
        for database in store.user_databases(user.id)? {
            databases.push(DatabaseRow {
                username: user.username.clone(),
                database,
            });
        }
        for key in store.user_keys(user.id)? {
            keys.push(KeyRow {
                username: user.username.clone(),
                key,
            });
        }
        for job in store.cron_jobs(user.id)? {
            cron.push(CronRow {
                username: user.username.clone(),
                job,
            });
        }
    }
    Ok(Data {
        status,
        users,
        packages,
        domains,
        databases,
        keys,
        cron,
        audit,
        jobs,
        bandwidth,
    })
}

/// Pure key abstraction mapped from terminal events by the runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Tab.
    Tab,
    /// Shift-Tab.
    BackTab,
    /// Enter.
    Enter,
    /// Escape.
    Esc,
    /// Home.
    Home,
    /// End.
    End,
    /// Printable character.
    Char(char),
    /// Control-C.
    CtrlC,
}

/// Confirmation-gated mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmAction {
    /// Start a user.
    StartUser {
        /// User id.
        id: i64,
        /// Display name in prompts.
        username: String,
    },
    /// Stop a user.
    StopUser {
        /// User id.
        id: i64,
        /// Display name in prompts.
        username: String,
    },
}

/// Open modal overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Modal {
    /// Keyboard help.
    Help,
    /// Yes/no confirmation for an action.
    Confirm {
        /// Action awaiting confirmation.
        action: ConfirmAction,
    },
    /// Package picker for one user.
    PackagePicker {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Index 0 is `none`, then package rows.
        selected: usize,
    },
}

/// Effect requested by the pure reducer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Reload all data from the shared layer.
    Refresh,
    /// Start one user.
    StartUser {
        /// User id.
        id: i64,
        /// Display name for the status message.
        username: String,
    },
    /// Stop one user.
    StopUser {
        /// User id.
        id: i64,
        /// Display name for the status message.
        username: String,
    },
    /// Assign or clear a user's package.
    SetUserPackage {
        /// Target user id.
        user_id: i64,
        /// Target username.
        username: String,
        /// Package id, or `None` to clear.
        package_id: Option<i64>,
        /// Package name for the status message.
        package_label: String,
    },
}

/// Status line message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Text to display.
    pub text: String,
    /// Whether the message reports a failure.
    pub error: bool,
}

impl Message {
    /// Informational message.
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: false,
        }
    }

    /// Error message.
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: true,
        }
    }
}

/// Complete pure UI state.
#[derive(Debug, Clone)]
pub struct TuiState {
    /// Active screen.
    pub screen: Screen,
    /// Loaded data.
    pub data: Data,
    /// Selection index per screen.
    pub selection: [usize; 9],
    /// Open modal, if any.
    pub modal: Option<Modal>,
    /// Latest action status message.
    pub message: Option<Message>,
    /// Set when the event loop should exit.
    pub should_quit: bool,
}

impl TuiState {
    /// Create state for the first render.
    pub fn new(data: Data) -> Self {
        Self {
            screen: Screen::Dashboard,
            data,
            selection: [0; 9],
            modal: None,
            message: None,
            should_quit: false,
        }
    }

    /// Selected row on the active screen.
    pub fn selected(&self) -> usize {
        self.selection[self.screen.index()]
    }

    /// Number of selectable rows on the active screen.
    pub fn row_count(&self) -> usize {
        match self.screen {
            Screen::Dashboard => 0,
            Screen::Users => self.data.users.len(),
            Screen::Packages => self.data.packages.len(),
            Screen::Domains => self.data.domains.len(),
            Screen::Databases => self.data.databases.len(),
            Screen::Keys => self.data.keys.len(),
            Screen::Cron => self.data.cron.len(),
            Screen::Audit => self.data.audit.len(),
            Screen::Jobs => self.data.jobs.active_rename_jobs.len(),
        }
    }

    /// Replace loaded data and clamp every screen selection.
    pub fn set_data(&mut self, data: Data) {
        self.data = data;
        let counts = [
            0,
            self.data.users.len(),
            self.data.packages.len(),
            self.data.domains.len(),
            self.data.databases.len(),
            self.data.keys.len(),
            self.data.cron.len(),
            self.data.audit.len(),
            self.data.jobs.active_rename_jobs.len(),
        ];
        for (index, count) in counts.into_iter().enumerate() {
            self.selection[index] = clamp_selection(self.selection[index], count);
        }
    }

    /// Set a status line message.
    pub fn set_message(&mut self, message: Message) {
        self.message = Some(message);
    }
}

fn clamp_selection(selection: usize, len: usize) -> usize {
    if len == 0 {
        0
    } else {
        selection.min(len - 1)
    }
}

/// Apply one key to the state, returning an effect to execute if needed.
pub fn apply_key(state: &mut TuiState, key: Key) -> Option<Effect> {
    if key == Key::CtrlC {
        state.should_quit = true;
        return None;
    }
    if let Some(modal) = state.modal.clone() {
        return apply_modal(state, modal, key);
    }
    match key {
        Key::Char('q') | Key::Esc => {
            state.should_quit = true;
            None
        }
        Key::Char('?') => {
            state.modal = Some(Modal::Help);
            None
        }
        Key::Char('r') => Some(Effect::Refresh),
        Key::Tab | Key::Right => {
            switch_screen(state, (state.screen.index() + 1) % SCREENS.len());
            None
        }
        Key::BackTab | Key::Left => {
            let current = state.screen.index();
            let next = if current == 0 {
                SCREENS.len() - 1
            } else {
                current - 1
            };
            switch_screen(state, next);
            None
        }
        Key::Char(character @ '1'..='9') => {
            let index = (character as u8 - b'1') as usize;
            switch_screen(state, index);
            None
        }
        Key::Up | Key::Char('k') => {
            move_selection(state, -1);
            None
        }
        Key::Down | Key::Char('j') => {
            move_selection(state, 1);
            None
        }
        Key::Home | Key::Char('g') => {
            state.selection[state.screen.index()] = 0;
            None
        }
        Key::End | Key::Char('G') => {
            let count = state.row_count();
            state.selection[state.screen.index()] = count.saturating_sub(1);
            None
        }
        Key::Char('s') if state.screen == Screen::Users => {
            let user = state.data.users.get(state.selected())?;
            state.modal = Some(Modal::Confirm {
                action: ConfirmAction::StartUser {
                    id: user.id,
                    username: user.username.clone(),
                },
            });
            None
        }
        Key::Char('x') if state.screen == Screen::Users => {
            let user = state.data.users.get(state.selected())?;
            state.modal = Some(Modal::Confirm {
                action: ConfirmAction::StopUser {
                    id: user.id,
                    username: user.username.clone(),
                },
            });
            None
        }
        Key::Char('p') if state.screen == Screen::Users => {
            let user = state.data.users.get(state.selected())?;
            let selected = user
                .package_id
                .and_then(|id| {
                    state
                        .data
                        .packages
                        .iter()
                        .position(|package| package.id == id)
                })
                .map_or(0, |index| index + 1);
            state.modal = Some(Modal::PackagePicker {
                user_id: user.id,
                username: user.username.clone(),
                selected,
            });
            None
        }
        _ => None,
    }
}

fn switch_screen(state: &mut TuiState, index: usize) {
    let index = index.min(SCREENS.len() - 1);
    state.screen = SCREENS[index];
    state.message = None;
}

fn move_selection(state: &mut TuiState, delta: i32) {
    let count = state.row_count();
    if count == 0 {
        state.selection[state.screen.index()] = 0;
        return;
    }
    let current = clamp_selection(state.selection[state.screen.index()], count);
    let next = if delta < 0 {
        current.saturating_sub(delta.unsigned_abs() as usize)
    } else {
        current.saturating_add(delta as usize).min(count - 1)
    };
    state.selection[state.screen.index()] = next;
}

fn apply_modal(state: &mut TuiState, modal: Modal, key: Key) -> Option<Effect> {
    match modal {
        Modal::Help => {
            if matches!(key, Key::Esc | Key::Enter | Key::Char('?') | Key::Char('q')) {
                state.modal = None;
            }
            None
        }
        Modal::Confirm { action } => match key {
            Key::Char('y') | Key::Char('Y') => {
                state.modal = None;
                match action {
                    ConfirmAction::StartUser { id, username } => {
                        Some(Effect::StartUser { id, username })
                    }
                    ConfirmAction::StopUser { id, username } => {
                        Some(Effect::StopUser { id, username })
                    }
                }
            }
            Key::Char('n') | Key::Char('N') | Key::Esc => {
                state.modal = None;
                state.set_message(Message::info("cancelled"));
                None
            }
            _ => None,
        },
        Modal::PackagePicker {
            user_id,
            username,
            selected,
        } => {
            let count = state.data.packages.len() + 1;
            match key {
                Key::Up | Key::Char('k') => {
                    update_picker(state, user_id, username, selected.saturating_sub(1));
                    None
                }
                Key::Down | Key::Char('j') => {
                    update_picker(state, user_id, username, (selected + 1).min(count - 1));
                    None
                }
                Key::Enter => {
                    state.modal = None;
                    if selected == 0 {
                        Some(Effect::SetUserPackage {
                            user_id,
                            username,
                            package_id: None,
                            package_label: "none".to_string(),
                        })
                    } else {
                        let package = state.data.packages.get(selected - 1)?;
                        Some(Effect::SetUserPackage {
                            user_id,
                            username,
                            package_id: Some(package.id),
                            package_label: package.name.clone(),
                        })
                    }
                }
                Key::Esc | Key::Char('q') => {
                    state.modal = None;
                    state.set_message(Message::info("cancelled"));
                    None
                }
                _ => None,
            }
        }
    }
}

fn update_picker(state: &mut TuiState, user_id: i64, username: String, selected: usize) {
    state.modal = Some(Modal::PackagePicker {
        user_id,
        username,
        selected,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Data {
        let package = packages::Package {
            id: 7,
            name: "starter".to_string(),
            quota_mb: 1024,
            quota_inodes: 0,
            bandwidth_mb: 0,
            max_domains: 5,
            max_databases: 5,
            max_ssh_keys: 5,
            max_cron_jobs: 5,
            default_php: "8.2".to_string(),
            created_at: 1,
            updated_at: 1,
        };
        Data {
            users: vec![
                store::User {
                    id: 30_000,
                    username: "alice".to_string(),
                    display_name: String::new(),
                    role: "user".to_string(),
                    disabled: false,
                    root: "/home/alice".to_string(),
                    php: "8.2".to_string(),
                    state: "stopped".to_string(),
                    quota_mb: 1024,
                    quota_inodes: 0,
                    deleted_at: None,
                    created_at: 1,
                    package_id: Some(7),
                },
                store::User {
                    id: 30_001,
                    username: "bob".to_string(),
                    display_name: String::new(),
                    role: "user".to_string(),
                    disabled: false,
                    root: "/home/bob".to_string(),
                    php: "8.2".to_string(),
                    state: "running".to_string(),
                    quota_mb: 0,
                    quota_inodes: 0,
                    deleted_at: None,
                    created_at: 1,
                    package_id: None,
                },
            ],
            packages: vec![package],
            ..Data::default()
        }
    }

    #[test]
    fn screens_navigate_and_selection_clamps() {
        let mut state = TuiState::new(data());
        apply_key(&mut state, Key::Tab);
        assert_eq!(state.screen, Screen::Users);
        apply_key(&mut state, Key::Down);
        assert_eq!(state.selected(), 1);
        apply_key(&mut state, Key::Down);
        assert_eq!(state.selected(), 1);
        apply_key(&mut state, Key::Up);
        assert_eq!(state.selected(), 0);
        apply_key(&mut state, Key::BackTab);
        assert_eq!(state.screen, Screen::Dashboard);
        apply_key(&mut state, Key::Left);
        assert_eq!(state.screen, Screen::Jobs);
        apply_key(&mut state, Key::Char('3'));
        assert_eq!(state.screen, Screen::Packages);
        apply_key(&mut state, Key::End);
        assert_eq!(state.selected(), 0);
        let mut smaller = data();
        smaller.users.pop();
        state.set_data(smaller);
        assert_eq!(state.selection[Screen::Users.index()], 0);
    }

    #[test]
    fn help_modal_opens_and_closes() {
        let mut state = TuiState::new(data());
        apply_key(&mut state, Key::Char('?'));
        assert_eq!(state.modal, Some(Modal::Help));
        apply_key(&mut state, Key::Down);
        assert_eq!(state.modal, Some(Modal::Help));
        apply_key(&mut state, Key::Esc);
        assert_eq!(state.modal, None);
        assert!(!state.should_quit);
        apply_key(&mut state, Key::Char('q'));
        assert!(state.should_quit);
    }

    #[test]
    fn refresh_and_ctrl_c_effects() {
        let mut state = TuiState::new(data());
        assert_eq!(apply_key(&mut state, Key::Char('r')), Some(Effect::Refresh));
        apply_key(&mut state, Key::CtrlC);
        assert!(state.should_quit);
    }

    #[test]
    fn user_actions_require_confirmation() {
        let mut state = TuiState::new(data());
        apply_key(&mut state, Key::Char('2'));
        apply_key(&mut state, Key::Char('s'));
        assert_eq!(
            state.modal,
            Some(Modal::Confirm {
                action: ConfirmAction::StartUser {
                    id: 30_000,
                    username: "alice".to_string(),
                },
            })
        );
        apply_key(&mut state, Key::Char('n'));
        assert_eq!(state.modal, None);
        assert_eq!(state.message, Some(Message::info("cancelled")));

        apply_key(&mut state, Key::Char('x'));
        let effect = apply_key(&mut state, Key::Char('y'));
        assert_eq!(
            effect,
            Some(Effect::StopUser {
                id: 30_000,
                username: "alice".to_string(),
            })
        );
        assert_eq!(state.modal, None);
    }

    #[test]
    fn package_picker_clears_or_assigns() {
        let mut state = TuiState::new(data());
        apply_key(&mut state, Key::Char('2'));
        apply_key(&mut state, Key::Char('p'));
        assert_eq!(
            state.modal,
            Some(Modal::PackagePicker {
                user_id: 30_000,
                username: "alice".to_string(),
                selected: 1,
            })
        );
        apply_key(&mut state, Key::Up);
        let clear = apply_key(&mut state, Key::Enter);
        assert_eq!(
            clear,
            Some(Effect::SetUserPackage {
                user_id: 30_000,
                username: "alice".to_string(),
                package_id: None,
                package_label: "none".to_string(),
            })
        );

        apply_key(&mut state, Key::Char('p'));
        apply_key(&mut state, Key::Down);
        let assign = apply_key(&mut state, Key::Enter);
        assert_eq!(
            assign,
            Some(Effect::SetUserPackage {
                user_id: 30_000,
                username: "alice".to_string(),
                package_id: Some(7),
                package_label: "starter".to_string(),
            })
        );
    }
}
