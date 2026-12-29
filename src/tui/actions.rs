//! TUI action catalog, form construction and form-to-effect parsing.
//!
//! Every action records the local API operation and parameter names it covers
//! so the parity test can measure CLI/TUI coverage against `r3panel`'s local
//! OpenAPI document. Form keys intentionally match API JSON parameter names.

use std::collections::BTreeMap;

use crate::control::OverridePatch;
use crate::{auth, databases, packages, store};

use super::model::{Data, Effect};

/// A TUI mutation action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    /// Create a hosting user.
    AddUser,
    /// Set a user's panel/OS password.
    SetUserPassword,
    /// Enable or disable a user.
    SetUserDisabled,
    /// Change a user's role.
    SetUserRole,
    /// Start a user.
    StartUser,
    /// Stop a user.
    StopUser,
    /// Suspend or resume a user.
    SuspendUser,
    /// Soft-delete a user.
    DeleteUser,
    /// Request an admin rename maintenance job.
    RenameUser,
    /// Update a user's display name.
    SetDisplayName,
    /// Update a user's optional email address.
    SetEmail,
    /// Assign or clear a user's package.
    SetUserPackage,
    /// Edit per-user package overrides.
    SetUserOverrides,
    /// Create a hosting package.
    AddPackage,
    /// Update a hosting package.
    UpdatePackage,
    /// Remove an unused hosting package.
    RemovePackage,
    /// Create a domain binding.
    AddDomain,
    /// Update a domain binding.
    UpdateDomain,
    /// Queue DNS verification for a domain.
    VerifyDomain,
    /// Import or clear a custom certificate/key pair for a domain.
    SetCustomTls,
    /// Remove a domain binding.
    RemoveDomain,
    /// Add an SSH public key.
    AddKey,
    /// Remove an SSH public key.
    RemoveKey,
    /// Create a database.
    AddDatabase,
    /// Delete a database.
    RemoveDatabase,
    /// Enable or disable a database password user.
    SetDatabasePasswordUser,
    /// Rotate a database password user.
    RotateDatabasePassword,
    /// Reveal a database password user's credentials.
    RevealDatabasePassword,
    /// Record backup metadata.
    AddBackup,
    /// Remove backup metadata.
    RemoveBackup,
    /// Queue a full-account backup archive.
    CreateAccountBackup,
    /// Queue a full-account restore/import.
    RestoreAccountBackup,
    /// Add a cron job.
    AddCronJob,
    /// Update a cron job.
    UpdateCronJob,
    /// Enable or disable a cron job.
    SetCronEnabled,
    /// Remove a cron job.
    RemoveCronJob,
    /// Create a long-running app.
    AddApp,
    /// Update a long-running app.
    UpdateApp,
    /// Delete a long-running app.
    DeleteApp,
    /// Queue a chmod, compress or extract operation for a user's files.
    FileOperation,
    /// Test and reload active PHP-FPM services via the helper.
    PhpReload,
    /// Start, stop or restart an app.
    AppAction,
    /// Add a sub-path route to a domain.
    AddDomainRoute,
    /// Delete a sub-path route from a domain.
    DeleteDomainRoute,
    /// Set the Audit screen record limit.
    SetAuditLimit,
    /// Queue a helper-backed latest-version check.
    CheckUpdate,
    /// Queue a signed control-plane update job.
    RequestUpdate,
}

/// Target row/context supplied by the screen selection or by form fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActionContext {
    /// Target user id.
    pub user_id: Option<i64>,
    /// Target username.
    pub username: Option<String>,
    /// Target domain host.
    pub host: Option<String>,
    /// Target package id.
    pub package_id: Option<i64>,
    /// Target package name.
    pub package_name: Option<String>,
    /// Target database id.
    pub database_id: Option<i64>,
    /// Target database name.
    pub database_name: Option<String>,
    /// Target key id.
    pub key_id: Option<i64>,
    /// Target key name.
    pub key_name: Option<String>,
    /// Target cron job id.
    pub cron_job_id: Option<i64>,
    /// Target backup id.
    pub backup_id: Option<i64>,
    /// Target app id.
    pub app_id: Option<i64>,
    /// Target app name.
    pub app_name: Option<String>,
    /// Target domain route id.
    pub route_id: Option<i64>,
}

/// Form field input style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// Normal text.
    Text,
    /// Boolean (`true`/`false`, toggled with space).
    Bool,
    /// Secret text (rendered masked).
    Secret,
}

/// One editable form field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormField {
    /// API parameter key.
    pub key: &'static str,
    /// Human label.
    pub label: String,
    /// Current text value.
    pub value: String,
    /// Input style.
    pub kind: FieldKind,
    /// Short help text.
    pub hint: String,
}

/// Modal form state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormState {
    /// Action kind.
    pub kind: ActionKind,
    /// Target context.
    pub context: ActionContext,
    /// Editable fields in display order.
    pub fields: Vec<FormField>,
    /// Selected field index.
    pub selected: usize,
    /// Last validation error.
    pub error: Option<String>,
}

impl FormState {
    /// Raw value for a field key, or `""` when absent.
    pub fn value(&self, key: &str) -> &str {
        self.fields
            .iter()
            .find(|field| field.key == key)
            .map(|field| field.value.as_str())
            .unwrap_or("")
    }

    /// Selected field, if any.
    pub fn selected_field(&self) -> Option<&FormField> {
        self.fields.get(self.selected)
    }

    /// Selected field mutably, if any.
    pub fn selected_field_mut(&mut self) -> Option<&mut FormField> {
        self.fields.get_mut(self.selected)
    }
}

/// One action palette entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionChoice {
    /// Action kind.
    pub kind: ActionKind,
    /// Menu label.
    pub label: String,
    /// Context resolved from the selected row.
    pub context: ActionContext,
}

/// Static parity metadata for one TUI action.
#[derive(Debug, Clone, Copy)]
pub struct ActionSpec {
    /// Local API operationId.
    pub operation_id: &'static str,
    /// API path parameter names covered by the selected row/context.
    pub path_params: &'static [&'static str],
    /// API body fields covered by this action (including implicit values).
    pub body_params: &'static [&'static str],
    /// Form fields actually built for this action.
    pub form_fields: &'static [&'static str],
}

const P_USER: &[&str] = &["user_id"];
const P_USER_HOST: &[&str] = &["user_id", "host"];
const P_USER_KEY: &[&str] = &["user_id", "key_id"];
const P_USER_DB: &[&str] = &["user_id", "database_id"];
const P_USER_DB_BACKUP: &[&str] = &["user_id", "database_id", "backup_id"];
const P_USER_JOB: &[&str] = &["user_id", "job_id"];
const P_PACKAGE: &[&str] = &["package_id"];
const P_NONE: &[&str] = &[];

const P_USER_APP: &[&str] = &["user_id", "app_id"];
const P_USER_ROUTE: &[&str] = &["user_id", "host", "route_id"];

const B_APP: &[&str] = &[
    "name",
    "runtime",
    "working_dir",
    "command",
    "env_json",
    "port",
    "autostart",
    "enabled",
];
const F_APP_ADD: &[&str] = &[
    "user_id",
    "name",
    "runtime",
    "working_dir",
    "command",
    "env_json",
    "port",
    "autostart",
    "enabled",
];
const F_APP: &[&str] = &[
    "user_id",
    "app_id",
    "name",
    "runtime",
    "working_dir",
    "command",
    "env_json",
    "port",
    "autostart",
    "enabled",
];
const F_APP_ACTION: &[&str] = &["user_id", "app_id", "action"];
const B_DOMAIN_CREATE: &[&str] = &[
    "host",
    "target_kind",
    "web_path",
    "php",
    "php_settings_json",
    "php_extensions_json",
    "spa_fallback",
    "app_id",
    "target_port",
    "tls_mode",
];
const F_DOMAIN_CREATE: &[&str] = &[
    "user_id",
    "host",
    "target_kind",
    "web_path",
    "php",
    "php_settings_json",
    "php_extensions_json",
    "spa_fallback",
    "app_id",
    "target_port",
    "tls_mode",
];
const B_DOMAIN_UPDATE: &[&str] = &[
    "target_kind",
    "web_path",
    "php",
    "php_settings_json",
    "php_extensions_json",
    "spa_fallback",
    "app_id",
    "target_port",
    "tls_mode",
];
const F_DOMAIN_UPDATE: &[&str] = &[
    "target_kind",
    "web_path",
    "php",
    "php_settings_json",
    "php_extensions_json",
    "spa_fallback",
    "app_id",
    "target_port",
    "tls_mode",
];
const B_ROUTE: &[&str] = &[
    "path_prefix",
    "target_kind",
    "app_id",
    "target_port",
    "web_path",
];

const B_CREATE_USER: &[&str] = &[
    "username",
    "display_name",
    "email",
    "password",
    "role",
    "php",
    "quota_mb",
    "quota_inodes",
    "bandwidth_mb",
    "max_domains",
    "max_databases",
    "max_ssh_keys",
    "max_cron_jobs",
    "package_id",
    "allow_weak_password",
];
const F_CREATE_USER: &[&str] = B_CREATE_USER;

const B_PACKAGE: &[&str] = &[
    "name",
    "quota_mb",
    "quota_inodes",
    "bandwidth_mb",
    "cpu_quota_percent",
    "memory_limit_mb",
    "io_weight",
    "max_processes",
    "bandwidth_rate_kbps",
    "max_domains",
    "max_databases",
    "max_ssh_keys",
    "max_cron_jobs",
    "sftp_enabled",
    "webdav_enabled",
    "ssh_shell_enabled",
    "php_enabled",
    "php_mode",
    "max_apps",
    "cron_enabled",
    "default_php",
];
const F_PACKAGE: &[&str] = B_PACKAGE;

const B_OVERRIDES: &[&str] = &[
    "quota_mb",
    "quota_inodes",
    "bandwidth_mb",
    "cpu_quota_percent",
    "memory_limit_mb",
    "io_weight",
    "max_processes",
    "bandwidth_rate_kbps",
    "max_domains",
    "max_databases",
    "max_ssh_keys",
    "max_cron_jobs",
    "php",
    "sftp_enabled",
    "webdav_enabled",
    "ssh_shell_enabled",
    "php_enabled",
    "php_mode",
    "max_apps",
    "cron_enabled",
    "clear",
];
const F_OVERRIDES: &[&str] = B_OVERRIDES;

const B_CRON: &[&str] = &[
    "schedule",
    "command",
    "enabled",
    "timeout_seconds",
    "memory_mb",
];
const F_CRON: &[&str] = B_CRON;

/// Static parity specification for an action kind.
pub fn spec(kind: ActionKind) -> ActionSpec {
    use ActionKind::*;
    match kind {
        AddUser => ActionSpec {
            operation_id: "createUser",
            path_params: P_NONE,
            body_params: B_CREATE_USER,
            form_fields: F_CREATE_USER,
        },
        SetUserPassword => ActionSpec {
            operation_id: "updateUser",
            path_params: P_USER,
            body_params: &["password"],
            form_fields: &["password"],
        },
        SetUserDisabled => ActionSpec {
            operation_id: "updateUser",
            path_params: P_USER,
            body_params: &["disabled"],
            form_fields: &["disabled"],
        },
        SetUserRole => ActionSpec {
            operation_id: "updateUser",
            path_params: P_USER,
            body_params: &["role"],
            form_fields: &["role"],
        },
        StartUser | StopUser | DeleteUser => ActionSpec {
            operation_id: "userAction",
            path_params: P_USER,
            body_params: &["action", "confirm"],
            form_fields: P_NONE,
        },
        SuspendUser => ActionSpec {
            operation_id: "userAction",
            path_params: P_USER,
            body_params: &["action", "reason"],
            form_fields: &["user_id", "action", "reason"],
        },
        RenameUser => ActionSpec {
            operation_id: "requestUserRename",
            path_params: P_USER,
            body_params: &["new_username", "confirm"],
            form_fields: &["new_username"],
        },
        SetDisplayName => ActionSpec {
            operation_id: "updateUser",
            path_params: P_USER,
            body_params: &["display_name"],
            form_fields: &["display_name"],
        },
        SetEmail => ActionSpec {
            operation_id: "updateUser",
            path_params: P_USER,
            body_params: &["email"],
            form_fields: &["email"],
        },
        SetUserPackage => ActionSpec {
            operation_id: "setUserPackage",
            path_params: P_USER,
            body_params: &["package_id"],
            form_fields: &["package_id"],
        },
        SetUserOverrides => ActionSpec {
            operation_id: "updateUserLimits",
            path_params: P_USER,
            body_params: B_OVERRIDES,
            form_fields: F_OVERRIDES,
        },
        AddPackage => ActionSpec {
            operation_id: "addPackage",
            path_params: P_NONE,
            body_params: B_PACKAGE,
            form_fields: F_PACKAGE,
        },
        UpdatePackage => ActionSpec {
            operation_id: "updatePackage",
            path_params: P_PACKAGE,
            body_params: B_PACKAGE,
            form_fields: F_PACKAGE,
        },
        RemovePackage => ActionSpec {
            operation_id: "removePackage",
            path_params: P_PACKAGE,
            body_params: P_NONE,
            form_fields: P_NONE,
        },
        AddDomain => ActionSpec {
            operation_id: "createUserDomain",
            path_params: P_USER,
            body_params: B_DOMAIN_CREATE,
            form_fields: F_DOMAIN_CREATE,
        },
        UpdateDomain => ActionSpec {
            operation_id: "updateUserDomain",
            path_params: P_USER_HOST,
            body_params: B_DOMAIN_UPDATE,
            form_fields: F_DOMAIN_UPDATE,
        },
        VerifyDomain => ActionSpec {
            operation_id: "verifyUserDomain",
            path_params: P_USER_HOST,
            body_params: P_NONE,
            form_fields: P_NONE,
        },
        SetCustomTls => ActionSpec {
            operation_id: "setUserDomainCustomTls",
            path_params: P_USER_HOST,
            body_params: &["cert_pem", "key_pem"],
            form_fields: &["cert_pem", "key_pem"],
        },
        RemoveDomain => ActionSpec {
            operation_id: "deleteUserDomain",
            path_params: P_USER_HOST,
            body_params: P_NONE,
            form_fields: P_NONE,
        },
        AddKey => ActionSpec {
            operation_id: "addUserKey",
            path_params: P_USER,
            body_params: &["name", "public_key"],
            form_fields: &["user_id", "name", "public_key"],
        },
        RemoveKey => ActionSpec {
            operation_id: "removeUserKey",
            path_params: P_USER_KEY,
            body_params: P_NONE,
            form_fields: P_NONE,
        },
        AddDatabase => ActionSpec {
            operation_id: "addUserDatabase",
            path_params: P_USER,
            body_params: &["name", "password_user"],
            form_fields: &["user_id", "name", "password_user"],
        },
        RemoveDatabase => ActionSpec {
            operation_id: "removeUserDatabase",
            path_params: P_USER_DB,
            body_params: P_NONE,
            form_fields: P_NONE,
        },
        SetDatabasePasswordUser => ActionSpec {
            operation_id: "updateUserDatabase",
            path_params: P_USER_DB,
            body_params: &["password_user"],
            form_fields: &["password_user"],
        },
        RotateDatabasePassword => ActionSpec {
            operation_id: "rotateUserDatabasePassword",
            path_params: P_USER_DB,
            body_params: P_NONE,
            form_fields: P_NONE,
        },
        RevealDatabasePassword => ActionSpec {
            operation_id: "getUserDatabasePassword",
            path_params: P_USER_DB,
            body_params: P_NONE,
            form_fields: P_NONE,
        },
        AddBackup => ActionSpec {
            operation_id: "addDatabaseBackup",
            path_params: P_USER_DB,
            body_params: &["label", "size_bytes", "checksum_sha256", "status"],
            form_fields: &["label", "size_bytes", "checksum_sha256", "status"],
        },
        RemoveBackup => ActionSpec {
            operation_id: "removeDatabaseBackup",
            path_params: P_USER_DB_BACKUP,
            body_params: P_NONE,
            form_fields: &["backup_id"],
        },
        CreateAccountBackup => ActionSpec {
            operation_id: "createUserBackup",
            path_params: P_USER,
            body_params: P_NONE,
            form_fields: P_NONE,
        },
        RestoreAccountBackup => ActionSpec {
            operation_id: "restoreUserBackup",
            path_params: P_USER,
            body_params: &["backup_id", "archive_path", "confirm"],
            form_fields: &["backup_id", "archive_path"],
        },
        AddCronJob => ActionSpec {
            operation_id: "addCronJob",
            path_params: P_USER,
            body_params: B_CRON,
            form_fields: &[
                "user_id",
                "schedule",
                "command",
                "enabled",
                "timeout_seconds",
                "memory_mb",
            ],
        },
        UpdateCronJob => ActionSpec {
            operation_id: "updateCronJob",
            path_params: P_USER_JOB,
            body_params: B_CRON,
            form_fields: F_CRON,
        },
        SetCronEnabled => ActionSpec {
            operation_id: "updateCronJob",
            path_params: P_USER_JOB,
            body_params: &["enabled"],
            form_fields: &["enabled"],
        },
        RemoveCronJob => ActionSpec {
            operation_id: "removeCronJob",
            path_params: P_USER_JOB,
            body_params: P_NONE,
            form_fields: P_NONE,
        },
        AddApp => ActionSpec {
            operation_id: "createApp",
            path_params: P_USER,
            body_params: B_APP,
            form_fields: F_APP_ADD,
        },
        UpdateApp => ActionSpec {
            operation_id: "updateApp",
            path_params: P_USER_APP,
            body_params: B_APP,
            form_fields: F_APP,
        },
        DeleteApp => ActionSpec {
            operation_id: "deleteApp",
            path_params: P_USER_APP,
            body_params: P_NONE,
            form_fields: P_USER_APP,
        },
        AppAction => ActionSpec {
            operation_id: "appAction",
            path_params: P_USER_APP,
            body_params: &["action"],
            form_fields: F_APP_ACTION,
        },
        FileOperation => ActionSpec {
            operation_id: "requestFileOperation",
            path_params: P_USER,
            body_params: &["kind", "path", "mode"],
            form_fields: &["kind", "path", "mode"],
        },
        PhpReload => ActionSpec {
            operation_id: "phpReload",
            path_params: P_NONE,
            body_params: P_NONE,
            form_fields: P_NONE,
        },
        AddDomainRoute => ActionSpec {
            operation_id: "addDomainRoute",
            path_params: P_USER_HOST,
            body_params: B_ROUTE,
            form_fields: &[
                "user_id",
                "host",
                "path_prefix",
                "target_kind",
                "app_id",
                "target_port",
                "web_path",
            ],
        },
        DeleteDomainRoute => ActionSpec {
            operation_id: "deleteDomainRoute",
            path_params: P_USER_ROUTE,
            body_params: P_NONE,
            form_fields: &["user_id", "host", "route_id"],
        },
        SetAuditLimit => ActionSpec {
            operation_id: "auditLimit",
            path_params: &["limit"],
            body_params: P_NONE,
            form_fields: &["limit"],
        },
        CheckUpdate => ActionSpec {
            operation_id: "checkUpdate",
            path_params: P_NONE,
            body_params: P_NONE,
            form_fields: P_NONE,
        },
        RequestUpdate => ActionSpec {
            operation_id: "requestUpdate",
            path_params: P_NONE,
            body_params: &["target_version", "confirm"],
            form_fields: &["target_version"],
        },
    }
}

/// All action kinds in stable catalog order.
pub const ALL_ACTION_KINDS: [ActionKind; 47] = [
    ActionKind::AddUser,
    ActionKind::SetUserPassword,
    ActionKind::SetUserDisabled,
    ActionKind::SetUserRole,
    ActionKind::StartUser,
    ActionKind::StopUser,
    ActionKind::SuspendUser,
    ActionKind::DeleteUser,
    ActionKind::RenameUser,
    ActionKind::SetDisplayName,
    ActionKind::SetEmail,
    ActionKind::SetUserPackage,
    ActionKind::SetUserOverrides,
    ActionKind::AddPackage,
    ActionKind::UpdatePackage,
    ActionKind::RemovePackage,
    ActionKind::AddDomain,
    ActionKind::UpdateDomain,
    ActionKind::VerifyDomain,
    ActionKind::SetCustomTls,
    ActionKind::RemoveDomain,
    ActionKind::AddKey,
    ActionKind::RemoveKey,
    ActionKind::AddDatabase,
    ActionKind::RemoveDatabase,
    ActionKind::SetDatabasePasswordUser,
    ActionKind::RotateDatabasePassword,
    ActionKind::RevealDatabasePassword,
    ActionKind::AddBackup,
    ActionKind::RemoveBackup,
    ActionKind::CreateAccountBackup,
    ActionKind::RestoreAccountBackup,
    ActionKind::AddCronJob,
    ActionKind::UpdateCronJob,
    ActionKind::SetCronEnabled,
    ActionKind::RemoveCronJob,
    ActionKind::AddApp,
    ActionKind::UpdateApp,
    ActionKind::DeleteApp,
    ActionKind::AppAction,
    ActionKind::AddDomainRoute,
    ActionKind::DeleteDomainRoute,
    ActionKind::SetAuditLimit,
    ActionKind::CheckUpdate,
    ActionKind::RequestUpdate,
    ActionKind::FileOperation,
    ActionKind::PhpReload,
];

impl ActionKind {
    /// Human title used by menus and prompts.
    pub fn title(self) -> &'static str {
        use ActionKind::*;
        match self {
            AddUser => "Add user",
            SetUserPassword => "Set user password",
            SetUserDisabled => "Set user disabled",
            SetUserRole => "Set user role",
            StartUser => "Start user",
            StopUser => "Stop user",
            SuspendUser => "Suspend / resume user",
            DeleteUser => "Delete user",
            RenameUser => "Rename user",
            SetDisplayName => "Set display name",
            SetEmail => "Set email",
            SetUserPackage => "Assign package",
            SetUserOverrides => "Edit user overrides",
            AddPackage => "Add package",
            UpdatePackage => "Update package",
            RemovePackage => "Remove package",
            AddDomain => "Add domain",
            UpdateDomain => "Update domain",
            VerifyDomain => "Verify domain",
            SetCustomTls => "Import custom TLS certificate",
            RemoveDomain => "Remove domain",
            AddKey => "Add SSH key",
            RemoveKey => "Remove SSH key",
            AddDatabase => "Add database",
            RemoveDatabase => "Delete database",
            SetDatabasePasswordUser => "Set database password user",
            RotateDatabasePassword => "Rotate database password",
            RevealDatabasePassword => "Reveal database password",
            AddBackup => "Record database backup",
            RemoveBackup => "Remove backup record",
            CreateAccountBackup => "Create account backup",
            RestoreAccountBackup => "Restore account backup",
            AddCronJob => "Add cron job",
            UpdateCronJob => "Update cron job",
            SetCronEnabled => "Enable/disable cron job",
            RemoveCronJob => "Remove cron job",
            AddApp => "Add app",
            UpdateApp => "Update app",
            DeleteApp => "Delete app",
            AppAction => "Start/stop/restart/deploy app",
            AddDomainRoute => "Add domain path route",
            DeleteDomainRoute => "Delete domain path route",
            SetAuditLimit => "Set audit limit",
            CheckUpdate => "Check for latest version",
            RequestUpdate => "Queue update job",
            FileOperation => "File operation",
            PhpReload => "Test and reload PHP-FPM",
        }
    }

    /// Whether the action asks for a yes/no confirmation before executing.
    pub fn requires_confirm(self) -> bool {
        use ActionKind::*;
        matches!(
            self,
            StartUser
                | StopUser
                | SuspendUser
                | DeleteUser
                | RenameUser
                | RemovePackage
                | RemoveDomain
                | RemoveKey
                | RemoveDatabase
                | RotateDatabasePassword
                | RemoveBackup
                | RemoveCronJob
                | DeleteApp
                | AppAction
                | DeleteDomainRoute
                | RequestUpdate
                | PhpReload
        )
    }
}

/// Build the action palette for the current screen and selection cross-checked
/// against the local API parameter names encoded in [`spec`].
#[allow(clippy::too_many_lines)]
pub fn palette_for(
    screen: super::model::Screen,
    data: &Data,
    selected: usize,
) -> Vec<ActionChoice> {
    use super::model::Screen;
    use ActionKind::*;
    let mut choices = Vec::new();
    let mut add = |kind: ActionKind, label: &str, context: ActionContext| {
        choices.push(ActionChoice {
            kind,
            label: label.to_string(),
            context,
        });
    };
    match screen {
        Screen::Users => {
            add(AddUser, "Add user", ActionContext::default());
            add(AddApp, "Add app", ActionContext::default());
            if let Some(user) = data.users.get(selected) {
                let ctx = ActionContext {
                    user_id: Some(user.id),
                    username: Some(user.username.clone()),
                    ..ActionContext::default()
                };
                for (kind, label) in [
                    (SetUserPassword, "Set password"),
                    (SetUserDisabled, "Enable / disable"),
                    (SetUserRole, "Set role"),
                    (StartUser, "Start"),
                    (StopUser, "Stop"),
                    (SuspendUser, "Suspend / resume"),
                    (DeleteUser, "Delete (soft)"),
                    (RenameUser, "Rename (admin)"),
                    (SetDisplayName, "Set display name"),
                    (SetEmail, "Set email"),
                    (SetUserPackage, "Assign package"),
                    (SetUserOverrides, "Edit overrides"),
                    (UpdateApp, "Edit app"),
                    (DeleteApp, "Delete app"),
                    (AppAction, "Start/stop/restart/deploy app"),
                    (CreateAccountBackup, "Create account backup"),
                    (RestoreAccountBackup, "Restore account backup"),
                    (FileOperation, "File operation (chmod/compress/extract)"),
                ] {
                    add(kind, label, ctx.clone());
                }
            }
        }
        Screen::Packages => {
            add(AddPackage, "Add package", ActionContext::default());
            if let Some(package) = data.packages.get(selected) {
                let ctx = ActionContext {
                    package_id: Some(package.id),
                    package_name: Some(package.name.clone()),
                    ..ActionContext::default()
                };
                add(UpdatePackage, "Update package", ctx.clone());
                add(RemovePackage, "Remove package", ctx);
            }
        }
        Screen::Domains => {
            let base = data.domains.get(selected).map(|domain| ActionContext {
                user_id: Some(domain.user_id),
                username: Some(data.username(domain.user_id)),
                host: Some(domain.host.clone()),
                ..ActionContext::default()
            });
            add(AddDomain, "Add domain", base.clone().unwrap_or_default());
            add(
                AddDomainRoute,
                "Add domain path route",
                base.clone().unwrap_or_default(),
            );
            if let Some(ctx) = base {
                add(UpdateDomain, "Update domain", ctx.clone());
                add(DeleteDomainRoute, "Delete domain path route", ctx.clone());
                add(VerifyDomain, "Verify domain", ctx.clone());
                add(SetCustomTls, "Import custom TLS", ctx.clone());
                add(RemoveDomain, "Remove domain", ctx);
            }
        }
        Screen::Databases => {
            let base = data.databases.get(selected).map(|row| ActionContext {
                user_id: Some(row.database.user_id),
                username: Some(row.username.clone()),
                database_id: Some(row.database.id),
                database_name: Some(row.database.name.clone()),
                ..ActionContext::default()
            });
            add(
                AddDatabase,
                "Add database",
                base.clone().unwrap_or_default(),
            );
            if let Some(ctx) = base {
                add(RemoveDatabase, "Delete database", ctx.clone());
                add(
                    SetDatabasePasswordUser,
                    "Enable / disable password user",
                    ctx.clone(),
                );
                add(RotateDatabasePassword, "Rotate password", ctx.clone());
                add(RevealDatabasePassword, "Reveal password", ctx.clone());
                add(AddBackup, "Record backup", ctx.clone());
                add(RemoveBackup, "Remove backup", ctx);
            }
        }
        Screen::Keys => {
            let base = data.keys.get(selected).map(|row| ActionContext {
                user_id: Some(row.key.user_id),
                username: Some(row.username.clone()),
                key_id: Some(row.key.id),
                key_name: Some(row.key.name.clone()),
                ..ActionContext::default()
            });
            add(AddKey, "Add SSH key", base.clone().unwrap_or_default());
            if let Some(ctx) = base {
                add(RemoveKey, "Remove SSH key", ctx);
            }
        }
        Screen::Cron => {
            let base = data.cron.get(selected).map(|row| ActionContext {
                user_id: Some(row.job.user_id),
                username: Some(row.username.clone()),
                cron_job_id: Some(row.job.id),
                ..ActionContext::default()
            });
            add(AddCronJob, "Add cron job", base.clone().unwrap_or_default());
            if let Some(ctx) = base {
                add(UpdateCronJob, "Update cron job", ctx.clone());
                add(SetCronEnabled, "Enable / disable cron job", ctx.clone());
                add(RemoveCronJob, "Remove cron job", ctx);
            }
        }
        Screen::Audit => {
            add(SetAuditLimit, "Set audit limit", ActionContext::default());
        }
        Screen::Dashboard => {
            add(
                CheckUpdate,
                "Check for latest version",
                ActionContext::default(),
            );
            add(RequestUpdate, "Queue update job", ActionContext::default());
            add(
                PhpReload,
                "Test and reload PHP-FPM",
                ActionContext::default(),
            );
        }
        Screen::Jobs => {}
    }
    choices
}

/// Build the form for an action kind using selected context and current data.
#[allow(clippy::too_many_lines)]
pub fn build_form(kind: ActionKind, context: ActionContext, data: &Data) -> FormState {
    let keys = spec(kind).form_fields;
    let selected_user = context
        .user_id
        .and_then(|id| data.users.iter().find(|user| user.id == id));
    let selected_package = context
        .package_id
        .and_then(|id| data.packages.iter().find(|package| package.id == id));
    let selected_domain = context
        .host
        .as_deref()
        .and_then(|host| data.domains.iter().find(|domain| domain.host == host));
    let selected_database = context
        .database_id
        .and_then(|id| data.databases.iter().find(|row| row.database.id == id));
    let selected_job = context
        .cron_job_id
        .and_then(|id| data.cron.iter().find(|row| row.job.id == id));
    let selected_backup = context.backup_id.or_else(|| {
        context.database_id.and_then(|database_id| {
            data.backups
                .iter()
                .find(|row| row.database_id == database_id)
                .map(|row| row.backup.id)
        })
    });
    let fields = keys
        .iter()
        .map(|key| {
            let (label, value, field_kind, hint) = field_default(
                kind,
                key,
                data,
                &context,
                selected_user,
                selected_package,
                selected_domain,
                selected_database,
                selected_job,
                selected_backup,
            );
            FormField {
                key,
                label: label.to_string(),
                value,
                kind: field_kind,
                hint: hint.to_string(),
            }
        })
        .collect();
    FormState {
        kind,
        context,
        fields,
        selected: 0,
        error: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn field_default(
    kind: ActionKind,
    key: &'static str,
    data: &Data,
    context: &ActionContext,
    user: Option<&store::User>,
    package: Option<&packages::Package>,
    domain: Option<&store::Domain>,
    database: Option<&super::model::DatabaseRow>,
    job: Option<&super::model::CronRow>,
    backup_id: Option<i64>,
) -> (&'static str, String, FieldKind, &'static str) {
    use ActionKind::*;
    let text = |label, value: String, hint| (label, value, FieldKind::Text, hint);
    let bool_field = |label, value: bool, hint| (label, value.to_string(), FieldKind::Bool, hint);
    let user_default = context
        .username
        .clone()
        .or_else(|| context.user_id.map(|id| id.to_string()))
        .unwrap_or_default();
    let default_php = data.php_versions.first().cloned().unwrap_or_default();
    match (kind, key) {
        (AddUser, "username") => text("Username", String::new(), "lowercase OS/panel login"),
        (AddUser, "display_name") => text("Display name", String::new(), "optional label"),
        (AddUser, "email") => text("Email", String::new(), "optional email for avatar/contact"),
        (AddUser, "password") => (
            "Password",
            String::new(),
            FieldKind::Secret,
            "at least 12 characters unless weak override is enabled",
        ),
        (AddUser, "allow_weak_password") => bool_field(
            "Allow weak password",
            false,
            "bypass the 12-character minimum (unsafe)",
        ),
        (AddUser, "role") => text("Role", "user".to_string(), "root or user"),
        (AddUser, "php") => text("PHP", String::new(), "empty = package/config default"),
        (AddUser, "quota_mb") => text("Quota MiB", String::new(), "empty = 0/unlimited"),
        (AddUser, "quota_inodes") => text("Inodes", String::new(), "empty = inherit/0"),
        (AddUser, "bandwidth_mb") => text("Bandwidth MiB", String::new(), "empty = inherit/0"),
        (AddUser, "max_domains") => text("Max domains", String::new(), "empty = inherit/0"),
        (AddUser, "max_databases") => text("Max databases", String::new(), "empty = inherit/0"),
        (AddUser, "max_ssh_keys") => text("Max SSH keys", String::new(), "empty = inherit/0"),
        (AddUser, "max_cron_jobs") => text("Max cron jobs", String::new(), "empty = inherit/0"),
        (AddUser, "package_id") => text("Package", String::new(), "package id/name or empty"),
        (SetUserPassword, "password") => (
            "New password",
            String::new(),
            FieldKind::Secret,
            "at least 12 characters",
        ),
        (SetUserDisabled, "disabled") => bool_field(
            "Disabled",
            user.is_some_and(|u| u.disabled),
            "space toggles true/false",
        ),
        (SuspendUser, "user_id") => text("User", user_default, "username or numeric id"),
        (SuspendUser, "action") => text("Action", "suspend".to_string(), "suspend or resume"),
        (SuspendUser, "reason") => {
            text("Reason", String::new(), "optional reason shown to the user")
        }
        (SetUserRole, "role") => text(
            "Role",
            user.map(|u| u.role.clone()).unwrap_or_default(),
            "root or user",
        ),
        (RenameUser, "new_username") => text("New username", String::new(), "must differ"),
        (SetDisplayName, "display_name") => text(
            "Display name",
            user.map(|u| u.display_name.clone()).unwrap_or_default(),
            "empty clears label",
        ),
        (SetEmail, "email") => text(
            "Email",
            user.map(|u| u.email.clone()).unwrap_or_default(),
            "empty clears email",
        ),
        (
            SetUserOverrides,
            "quota_mb"
            | "quota_inodes"
            | "bandwidth_mb"
            | "cpu_quota_percent"
            | "memory_limit_mb"
            | "io_weight"
            | "max_processes"
            | "bandwidth_rate_kbps"
            | "max_domains"
            | "max_databases"
            | "max_ssh_keys"
            | "max_cron_jobs",
        ) => text(key, String::new(), "empty keep, clear or -, number"),
        (SetUserOverrides, "php") => text("PHP", String::new(), "empty keep, clear or -, version"),
        (SetUserOverrides, "sftp_enabled") => (
            "SFTP enabled",
            String::new(),
            FieldKind::Bool,
            "space toggles inherit/true/false",
        ),
        (SetUserOverrides, "webdav_enabled") => (
            "WebDAV enabled",
            String::new(),
            FieldKind::Bool,
            "space toggles inherit/true/false",
        ),
        (SetUserOverrides, "ssh_shell_enabled") => (
            "SSH shell enabled",
            String::new(),
            FieldKind::Bool,
            "space toggles inherit/true/false",
        ),
        (SetUserOverrides, "php_enabled") => (
            "PHP enabled",
            String::new(),
            FieldKind::Bool,
            "space toggles inherit/true/false",
        ),
        (SetUserOverrides, "php_mode") => text(
            "PHP mode",
            String::new(),
            "empty keep, clear or -, shared/isolated",
        ),
        (SetUserOverrides, "max_apps") => {
            text("Max apps", String::new(), "empty keep, clear or -, number")
        }
        (SetUserOverrides, "cron_enabled") => (
            "Cron enabled",
            String::new(),
            FieldKind::Bool,
            "space toggles inherit/true/false",
        ),
        (SetUserOverrides, "clear") => bool_field("Clear all overrides", false, "true/false"),
        (AddPackage | UpdatePackage, "name") => text(
            "Name",
            package.map(|p| p.name.clone()).unwrap_or_default(),
            "lowercase package name",
        ),
        (AddPackage | UpdatePackage, "quota_mb") => text(
            "Quota MiB",
            package.map_or_else(|| "0".to_string(), |p| p.quota_mb.to_string()),
            "0 = unlimited",
        ),
        (AddPackage | UpdatePackage, "quota_inodes") => text(
            "Inodes",
            package.map_or_else(|| "0".to_string(), |p| p.quota_inodes.to_string()),
            "0 = unlimited",
        ),
        (AddPackage | UpdatePackage, "bandwidth_mb") => text(
            "Bandwidth MiB",
            package.map_or_else(|| "0".to_string(), |p| p.bandwidth_mb.to_string()),
            "0 = unlimited",
        ),
        (AddPackage | UpdatePackage, "cpu_quota_percent") => text(
            "CPU quota %",
            package.map_or_else(|| "0".to_string(), |p| p.cpu_quota_percent.to_string()),
            "0 = unlimited, 100 = one core",
        ),
        (AddPackage | UpdatePackage, "memory_limit_mb") => text(
            "Memory limit MiB",
            package.map_or_else(|| "0".to_string(), |p| p.memory_limit_mb.to_string()),
            "0 = unlimited",
        ),
        (AddPackage | UpdatePackage, "io_weight") => text(
            "IO weight",
            package.map_or_else(|| "0".to_string(), |p| p.io_weight.to_string()),
            "0 default or 1-10000",
        ),
        (AddPackage | UpdatePackage, "max_processes") => text(
            "Max processes",
            package.map_or_else(|| "0".to_string(), |p| p.max_processes.to_string()),
            "0 = unlimited",
        ),
        (AddPackage | UpdatePackage, "bandwidth_rate_kbps") => text(
            "Rate KiB/s",
            package.map_or_else(|| "0".to_string(), |p| p.bandwidth_rate_kbps.to_string()),
            "0 = unlimited HTTP shaping",
        ),
        (AddPackage | UpdatePackage, "max_domains") => text(
            "Max domains",
            package.map_or_else(|| "0".to_string(), |p| p.max_domains.to_string()),
            "0 = unlimited",
        ),
        (AddPackage | UpdatePackage, "max_databases") => text(
            "Max databases",
            package.map_or_else(|| "0".to_string(), |p| p.max_databases.to_string()),
            "0 = unlimited",
        ),
        (AddPackage | UpdatePackage, "max_ssh_keys") => text(
            "Max SSH keys",
            package.map_or_else(|| "0".to_string(), |p| p.max_ssh_keys.to_string()),
            "0 = unlimited",
        ),
        (AddPackage | UpdatePackage, "max_cron_jobs") => text(
            "Max cron jobs",
            package.map_or_else(|| "0".to_string(), |p| p.max_cron_jobs.to_string()),
            "0 = unlimited",
        ),
        (AddPackage | UpdatePackage, "sftp_enabled") => bool_field(
            "SFTP enabled",
            package.is_none_or(|p| p.sftp_enabled),
            "space toggles true/false",
        ),
        (AddPackage | UpdatePackage, "webdav_enabled") => bool_field(
            "WebDAV enabled",
            package.is_none_or(|p| p.webdav_enabled),
            "space toggles true/false",
        ),
        (AddPackage | UpdatePackage, "ssh_shell_enabled") => bool_field(
            "SSH shell enabled",
            package.is_some_and(|p| p.ssh_shell_enabled),
            "requires sftp_enabled",
        ),
        (AddPackage | UpdatePackage, "php_enabled") => bool_field(
            "PHP enabled",
            package.is_none_or(|p| p.php_enabled),
            "space toggles true/false",
        ),
        (AddPackage | UpdatePackage, "php_mode") => text(
            "PHP mode",
            package.map_or_else(|| "shared".to_string(), |p| p.php_mode.clone()),
            "shared or isolated",
        ),
        (AddPackage | UpdatePackage, "max_apps") => text(
            "Max apps",
            package.map_or_else(|| "0".to_string(), |p| p.max_apps.to_string()),
            "0 = disabled",
        ),
        (AddPackage | UpdatePackage, "cron_enabled") => bool_field(
            "Cron enabled",
            package.is_none_or(|p| p.cron_enabled),
            "space toggles true/false",
        ),
        (AddPackage | UpdatePackage, "default_php") => text(
            "Default PHP",
            package.map_or_else(|| default_php.clone(), |p| p.default_php.clone()),
            "configured PHP version",
        ),
        (AddDomain, "user_id") => text("User", user_default, "username or numeric id"),
        (AddDomain, "host") => text("Host", String::new(), "canonical hostname"),
        (AddDomain, "target_kind") => text("Target kind", "php".to_string(), "php, static or app"),
        (AddDomain, "web_path") => text("Web path", "public_html".to_string(), "relative to home"),
        (AddDomain, "php") => text("PHP", String::new(), "empty = user default"),
        (AddDomain, "php_settings_json") => text(
            "PHP settings JSON",
            "{}".to_string(),
            "whitelisted INI keys as JSON object",
        ),
        (AddDomain, "php_extensions_json") => text(
            "PHP extensions JSON",
            "[]".to_string(),
            "approved extension names as JSON array",
        ),
        (AddDomain, "spa_fallback") => {
            bool_field("SPA fallback", false, "static index.html fallback")
        }
        (AddDomain, "app_id") => text("App id", String::new(), "app id or empty"),
        (AddDomain, "target_port") => text("Target port", String::new(), "1024-65535 or empty"),
        (AddDomain, "tls_mode") => text("TLS mode", "off".to_string(), "off, on or redirect"),
        (UpdateDomain, "target_kind") => text(
            "Target kind",
            domain.map(|d| d.target_kind.clone()).unwrap_or_default(),
            "php, static or app",
        ),
        (UpdateDomain, "web_path") => text(
            "Web path",
            domain.map(|d| d.web_path.clone()).unwrap_or_default(),
            "relative to home",
        ),
        (UpdateDomain, "php") => text(
            "PHP",
            domain.map(|d| d.php.clone()).unwrap_or_default(),
            "configured PHP version",
        ),
        (UpdateDomain, "php_settings_json") => text(
            "PHP settings JSON",
            domain
                .map(|d| d.php_settings_json.clone())
                .unwrap_or_default(),
            "JSON object",
        ),
        (UpdateDomain, "php_extensions_json") => text(
            "PHP extensions JSON",
            domain
                .map(|d| d.php_extensions_json.clone())
                .unwrap_or_default(),
            "JSON array",
        ),
        (UpdateDomain, "spa_fallback") => bool_field(
            "SPA fallback",
            domain.is_some_and(|d| d.spa_fallback),
            "static index.html fallback",
        ),
        (UpdateDomain, "app_id") => text(
            "App id",
            domain
                .and_then(|d| d.app_id)
                .map(|id| id.to_string())
                .unwrap_or_default(),
            "empty keeps",
        ),
        (UpdateDomain, "target_port") => text(
            "Target port",
            domain
                .and_then(|d| d.target_port)
                .map(|p| p.to_string())
                .unwrap_or_default(),
            "empty keeps",
        ),
        (UpdateDomain, "tls_mode") => text(
            "TLS mode",
            domain.map(|d| d.tls_mode.clone()).unwrap_or_default(),
            "off, on or redirect",
        ),
        (SetCustomTls, "cert_pem") => text(
            "Certificate PEM",
            String::new(),
            "PEM certificate (chain allowed); empty clears custom TLS",
        ),
        (SetCustomTls, "key_pem") => (
            "Private key PEM",
            String::new(),
            FieldKind::Secret,
            "PEM private key matching the certificate",
        ),
        (AddKey, "user_id") => text("User", user_default, "username or numeric id"),
        (AddKey, "name") => text("Name", String::new(), "key label"),
        (AddKey, "public_key") => text("Public key", String::new(), "ssh-ed25519 AAAA..."),
        (AddDatabase, "user_id") => text("User", user_default, "username or numeric id"),
        (AddDatabase, "name") => text("Suffix", String::new(), "letters/digits/_"),
        (AddDatabase | SetDatabasePasswordUser, "password_user") => bool_field(
            "Password user",
            database.is_some_and(|row| row.database.password_user),
            "space toggles true/false",
        ),
        (AddBackup, "label") => text("Label", String::new(), "backup label"),
        (AddBackup, "size_bytes") => text("Size bytes", "0".to_string(), "non-negative integer"),
        (AddBackup, "checksum_sha256") => text("SHA-256", String::new(), "empty or 64 hex"),
        (AddBackup, "status") => text(
            "Status",
            String::new(),
            "empty = recorded, or verified/failed",
        ),
        (RemoveBackup, "backup_id") => text(
            "Backup id",
            backup_id.map(|id| id.to_string()).unwrap_or_default(),
            "backup row id from details",
        ),
        (RestoreAccountBackup, "backup_id") => text(
            "Backup id",
            backup_id.map(|id| id.to_string()).unwrap_or_default(),
            "completed backup job id or empty",
        ),
        (RestoreAccountBackup, "archive_path") => text(
            "Archive path",
            String::new(),
            "relative path under the user home or empty",
        ),
        (SetAuditLimit, "limit") => text("Limit", "200".to_string(), "1-1000 records"),
        (RequestUpdate, "target_version") => text(
            "Target version",
            data.update.latest_version().unwrap_or_default().to_string(),
            "X.Y.Z release version",
        ),
        (FileOperation, "kind") => text("Kind", "chmod".to_string(), "chmod, compress or extract"),
        (FileOperation, "path") => text("Path", String::new(), "relative to the account home"),
        (FileOperation, "mode") => text("Mode", "644".to_string(), "octal mode for chmod"),
        (AddCronJob, "user_id") => text("User", user_default, "username or numeric id"),
        (AddCronJob, "schedule") => text("Schedule", String::new(), "five cron fields"),
        (AddCronJob, "command") => text("Command", String::new(), "command line"),
        (AddCronJob | UpdateCronJob, "enabled") => bool_field(
            "Enabled",
            job.is_none_or(|row| row.job.enabled),
            "space toggles true/false",
        ),
        (AddCronJob, "timeout_seconds") => {
            text("Timeout seconds", String::new(), "empty = 3600, 0 disables")
        }
        (AddCronJob, "memory_mb") => text("Memory MiB", String::new(), "empty = 512, 0 disables"),
        (UpdateCronJob, "schedule") => text(
            "Schedule",
            job.map(|row| row.job.schedule.clone()).unwrap_or_default(),
            "five cron fields",
        ),
        (UpdateCronJob, "command") => text(
            "Command",
            job.map(|row| row.job.command.clone()).unwrap_or_default(),
            "command line",
        ),
        (UpdateCronJob, "timeout_seconds") => text(
            "Timeout seconds",
            job.map_or_else(String::new, |row| row.job.timeout_seconds.to_string()),
            "0 disables",
        ),
        (UpdateCronJob, "memory_mb") => text(
            "Memory MiB",
            job.map_or_else(String::new, |row| row.job.memory_mb.to_string()),
            "0 disables",
        ),
        (SetCronEnabled, "enabled") => bool_field(
            "Enabled",
            job.is_none_or(|row| !row.job.enabled),
            "space toggles true/false",
        ),
        (AddApp | UpdateApp, "user_id") => text("User", user_default, "username or numeric id"),
        (AddApp | UpdateApp, "app_id") => text(
            "App id",
            context.app_id.map(|id| id.to_string()).unwrap_or_default(),
            "app id for update",
        ),
        (AddApp | UpdateApp, "name") => text(
            "Name",
            context.app_name.clone().unwrap_or_default(),
            "slug [a-z0-9][a-z0-9_-]*",
        ),
        (AddApp | UpdateApp, "runtime") => text(
            "Runtime",
            "python".to_string(),
            "python, node, lua, binary, custom or php",
        ),
        (AddApp | UpdateApp, "working_dir") => {
            text("Working dir", ".".to_string(), "relative to home")
        }
        (AddApp | UpdateApp, "command") => text(
            "Command",
            String::new(),
            "executable + arguments (no shell)",
        ),
        (AddApp | UpdateApp, "env_json") => {
            text("Env JSON", "{}".to_string(), "environment JSON object")
        }
        (AddApp | UpdateApp, "port") => text("Port", String::new(), "1024-65535 or empty"),
        (AddApp | UpdateApp, "autostart") => {
            bool_field("Autostart", true, "space toggles true/false")
        }
        (AddApp | UpdateApp, "enabled") => bool_field("Enabled", true, "space toggles true/false"),
        (DeleteApp, "user_id") | (AppAction, "user_id") => {
            text("User", user_default, "username or numeric id")
        }
        (DeleteApp, "app_id") | (AppAction, "app_id") => text(
            "App id",
            context.app_id.map(|id| id.to_string()).unwrap_or_default(),
            "app id",
        ),
        (AppAction, "action") => text(
            "Action",
            "restart".to_string(),
            "start, stop, restart or deploy",
        ),
        (AddDomainRoute, "user_id") | (DeleteDomainRoute, "user_id") => {
            text("User", user_default, "username or numeric id")
        }
        (AddDomainRoute, "host") | (DeleteDomainRoute, "host") => text(
            "Host",
            context.host.clone().unwrap_or_default(),
            "canonical hostname",
        ),
        (AddDomainRoute, "path_prefix") => {
            text("Path prefix", "/api/".to_string(), "starts and ends with /")
        }
        (AddDomainRoute, "target_kind") => text("Target kind", "app".to_string(), "app or static"),
        (AddDomainRoute, "app_id") => text("App id", String::new(), "app id or empty"),
        (AddDomainRoute, "target_port") => {
            text("Target port", String::new(), "1024-65535 or empty")
        }
        (AddDomainRoute, "web_path") => text(
            "Web path",
            String::new(),
            "static directory (required for static)",
        ),
        (DeleteDomainRoute, "route_id") => text(
            "Route id",
            context
                .route_id
                .map(|id| id.to_string())
                .unwrap_or_default(),
            "domain route id",
        ),
        // Any unexpected key still gets a usable text field; parity tests catch drift.
        _ => text(key, String::new(), ""),
    }
}

impl Data {
    /// First configured PHP version from the loaded config.
    pub fn default_php(&self) -> String {
        self.php_versions.first().cloned().unwrap_or_default()
    }
}

fn trim(value: &str) -> &str {
    value.trim()
}

fn required(value: &str, name: &str) -> Result<String, String> {
    let value = trim(value);
    if value.is_empty() {
        Err(format!("{name} is required"))
    } else {
        Ok(value.to_string())
    }
}

fn optional_string(value: &str) -> Option<String> {
    let value = trim(value);
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

fn optional_u64(value: &str, name: &str) -> Result<Option<u64>, String> {
    let value = trim(value);
    if value.is_empty() {
        Ok(None)
    } else {
        value
            .parse::<u64>()
            .map(Some)
            .map_err(|_| format!("`{name}` must be a non-negative integer"))
    }
}

fn default_u64(value: &str, name: &str) -> Result<u64, String> {
    optional_u64(value, name).map(Option::unwrap_or_default)
}

fn optional_u32(value: &str, name: &str) -> Result<Option<u32>, String> {
    match optional_u64(value, name)? {
        None => Ok(None),
        Some(value) => u32::try_from(value)
            .map(Some)
            .map_err(|_| format!("`{name}` is too large")),
    }
}

fn default_u32(value: &str, name: &str) -> Result<u32, String> {
    optional_u32(value, name).map(Option::unwrap_or_default)
}

fn bool_value(value: &str, name: &str) -> Result<bool, String> {
    match trim(value) {
        "true" | "yes" | "1" => Ok(true),
        "false" | "no" | "0" => Ok(false),
        "" => Err(format!("`{name}` must be true or false")),
        _ => Err(format!("`{name}` must be true or false")),
    }
}

fn optional_bool(value: &str, name: &str) -> Result<Option<bool>, String> {
    if trim(value).is_empty() {
        Ok(None)
    } else {
        bool_value(value, name).map(Some)
    }
}

fn optional_override_u64(value: &str, name: &str) -> Result<Option<Option<u64>>, String> {
    let value = trim(value);
    if value.is_empty() {
        Ok(None)
    } else if matches!(value, "clear" | "none" | "null" | "-") {
        Ok(Some(None))
    } else {
        value
            .parse::<u64>()
            .map(|value| Some(Some(value)))
            .map_err(|_| format!("`{name}` must be a number, clear or empty"))
    }
}

fn optional_override_u32(value: &str, name: &str) -> Result<Option<Option<u32>>, String> {
    let value = trim(value);
    if value.is_empty() {
        Ok(None)
    } else if matches!(value, "clear" | "none" | "null" | "-") {
        Ok(Some(None))
    } else {
        value
            .parse::<u32>()
            .map(|value| Some(Some(value)))
            .map_err(|_| format!("`{name}` must be a number, clear or empty"))
    }
}

fn optional_override_string(value: &str) -> Result<Option<Option<String>>, String> {
    let value = trim(value);
    if value.is_empty() {
        Ok(None)
    } else if matches!(value, "clear" | "none" | "null" | "-") {
        Ok(Some(None))
    } else {
        Ok(Some(Some(value.to_string())))
    }
}

fn optional_override_bool(value: &str, name: &str) -> Result<Option<Option<bool>>, String> {
    let value = trim(value);
    if value.is_empty() {
        Ok(None)
    } else if matches!(value, "clear" | "none" | "null" | "-") {
        Ok(Some(None))
    } else {
        bool_value(value, name).map(|value| Some(Some(value)))
    }
}

fn optional_i64(value: &str, name: &str) -> Result<Option<i64>, String> {
    let value = trim(value);
    if value.is_empty() || matches!(value, "none" | "null" | "-") {
        Ok(None)
    } else {
        value
            .parse::<i64>()
            .ok()
            .filter(|id| *id > 0)
            .map(Some)
            .ok_or_else(|| format!("`{name}` must be a positive integer or empty"))
    }
}

fn optional_u16(value: &str, name: &str) -> Result<Option<u16>, String> {
    let value = trim(value);
    if value.is_empty() || matches!(value, "none" | "null" | "-") {
        return Ok(None);
    }
    let port: u16 = value
        .parse()
        .map_err(|_| format!("`{name}` must be an integer or empty"))?;
    if !(1024..=65_535).contains(&port) {
        return Err(format!("`{name}` must be between 1024 and 65535"));
    }
    Ok(Some(port))
}

fn domain_options_from_form(form: &FormState) -> Result<crate::control::DomainOptions, String> {
    let v = |key| form.value(key);
    let target_kind = optional_string(v("target_kind"));
    if let Some(kind) = &target_kind {
        if !matches!(kind.as_str(), "php" | "static" | "app") {
            return Err(format!(
                "`target_kind` must be php, static or app, got `{kind}`"
            ));
        }
    }
    let spa_fallback = optional_bool(v("spa_fallback"), "spa_fallback")?;
    let tls_mode = optional_string(v("tls_mode"));
    if let Some(mode) = &tls_mode {
        if !matches!(mode.as_str(), "off" | "on" | "redirect") {
            return Err(format!(
                "`tls_mode` must be off, on or redirect, got `{mode}`"
            ));
        }
    }
    Ok(crate::control::DomainOptions {
        target_kind,
        web_path: optional_string(v("web_path")),
        php: optional_string(v("php")),
        php_settings_json: optional_string(v("php_settings_json")),
        php_extensions_json: optional_string(v("php_extensions_json")),
        spa_fallback,
        app_id: optional_i64(v("app_id"), "app_id")?,
        target_port: optional_u16(v("target_port"), "target_port")?,
        tls_mode,
    })
}

fn parse_user_id(value: &str, data: &Data) -> Result<i64, String> {
    let value = trim(value);
    if let Ok(id) = value.parse::<i64>() {
        if id > 0 {
            return Ok(id);
        }
    }
    data.users
        .iter()
        .find(|user| user.username == value)
        .map(|user| user.id)
        .ok_or_else(|| format!("user `{value}` does not exist"))
}

fn parse_package_id(value: &str, data: &Data) -> Result<Option<i64>, String> {
    let value = trim(value);
    if value.is_empty() || matches!(value, "none" | "null" | "-") {
        return Ok(None);
    }
    if let Ok(id) = value.parse::<i64>() {
        if id > 0 {
            return Ok(Some(id));
        }
    }
    data.packages
        .iter()
        .find(|package| package.name == value)
        .map(|package| Some(package.id))
        .ok_or_else(|| format!("package `{value}` does not exist"))
}

fn validated_role(role: String) -> Result<String, String> {
    auth::validate_role(&role)?;
    Ok(role)
}

fn context_user(context: &ActionContext, data: &Data) -> Result<(i64, String), String> {
    let id = context
        .user_id
        .ok_or_else(|| "select a user first".to_string())?;
    let username = context
        .username
        .clone()
        .unwrap_or_else(|| data.username(id));
    Ok((id, username))
}

fn context_database(
    context: &ActionContext,
    data: &Data,
) -> Result<(i64, String, i64, String), String> {
    let (user_id, username) = context_user(context, data)?;
    let database_id = context
        .database_id
        .ok_or_else(|| "select a database first".to_string())?;
    let database_name = context
        .database_name
        .clone()
        .unwrap_or_else(|| format!("#{database_id}"));
    Ok((user_id, username, database_id, database_name))
}

fn context_job(context: &ActionContext, data: &Data) -> Result<(i64, String, i64), String> {
    let (user_id, username) = context_user(context, data)?;
    let job_id = context
        .cron_job_id
        .ok_or_else(|| "select a cron job first".to_string())?;
    Ok((user_id, username, job_id))
}

fn context_domain(context: &ActionContext, data: &Data) -> Result<(i64, String, String), String> {
    let (user_id, username) = context_user(context, data)?;
    let host = context
        .host
        .clone()
        .ok_or_else(|| "select a domain first".to_string())?;
    Ok((user_id, username, host))
}

/// Convert a completed form into a typed effect.
#[allow(clippy::cognitive_complexity)]
pub fn parse_form(form: &FormState, data: &Data) -> Result<Effect, String> {
    use ActionKind::*;
    let v = |key| form.value(key);
    match form.kind {
        AddUser => {
            let username = crate::hosting::validate_username(&required(v("username"), "username")?)
                .map_err(|error| error.to_string())?;
            let password = v("password").to_string();
            let allow_weak_password = bool_value(v("allow_weak_password"), "allow_weak_password")?;
            auth::validate_password_with_policy(&password, allow_weak_password)?;
            let email =
                crate::hosting::validate_email(v("email")).map_err(|error| error.to_string())?;
            Ok(Effect::AddUser {
                username,
                display_name: trim(v("display_name")).to_string(),
                email,
                password,
                allow_weak_password,
                role: validated_role(if trim(v("role")).is_empty() {
                    "user".to_string()
                } else {
                    trim(v("role")).to_string()
                })?,
                php: optional_string(v("php")),
                quota_mb: optional_u64(v("quota_mb"), "quota_mb")?,
                quota_inodes: optional_u64(v("quota_inodes"), "quota_inodes")?,
                bandwidth_mb: optional_u64(v("bandwidth_mb"), "bandwidth_mb")?,
                max_domains: optional_u32(v("max_domains"), "max_domains")?,
                max_databases: optional_u32(v("max_databases"), "max_databases")?,
                max_ssh_keys: optional_u32(v("max_ssh_keys"), "max_ssh_keys")?,
                max_cron_jobs: optional_u32(v("max_cron_jobs"), "max_cron_jobs")?,
                package_id: parse_package_id(v("package_id"), data)?,
            })
        }
        SetUserPassword => {
            let (user_id, username) = context_user(&form.context, data)?;
            let password = v("password").to_string();
            auth::validate_password(&password)?;
            Ok(Effect::SetUserPassword {
                user_id,
                username,
                password,
            })
        }
        SetUserDisabled => {
            let (user_id, username) = context_user(&form.context, data)?;
            Ok(Effect::SetUserDisabled {
                user_id,
                username,
                disabled: bool_value(v("disabled"), "disabled")?,
            })
        }
        SetUserRole => {
            let (user_id, username) = context_user(&form.context, data)?;
            let role = validated_role(required(v("role"), "role")?)?;
            Ok(Effect::SetUserRole {
                user_id,
                username,
                role,
            })
        }
        SuspendUser => {
            let user_id = parse_user_id(v("user_id"), data)?;
            let username = data.username(user_id);
            let action = trim(v("action")).to_string();
            if !matches!(action.as_str(), "suspend" | "resume") {
                return Err("`action` must be suspend or resume".to_string());
            }
            Ok(Effect::SuspendUser {
                user_id,
                username,
                action,
                reason: trim(v("reason")).to_string(),
            })
        }
        StartUser | StopUser | DeleteUser => {
            let (user_id, username) = context_user(&form.context, data)?;
            Ok(match form.kind {
                StartUser => Effect::StartUser {
                    id: user_id,
                    username,
                },
                StopUser => Effect::StopUser {
                    id: user_id,
                    username,
                },
                _ => Effect::DeleteUser {
                    id: user_id,
                    username,
                },
            })
        }
        RenameUser => {
            let (user_id, username) = context_user(&form.context, data)?;
            Ok(Effect::RenameUser {
                user_id,
                username,
                new_username: required(v("new_username"), "new_username")?,
            })
        }
        SetDisplayName => {
            let (user_id, username) = context_user(&form.context, data)?;
            Ok(Effect::SetDisplayName {
                user_id,
                username,
                display_name: trim(v("display_name")).to_string(),
            })
        }
        SetEmail => {
            let (user_id, username) = context_user(&form.context, data)?;
            let email =
                crate::hosting::validate_email(v("email")).map_err(|error| error.to_string())?;
            Ok(Effect::SetEmail {
                user_id,
                username,
                email,
            })
        }
        SetUserPackage => {
            let (user_id, username) = context_user(&form.context, data)?;
            let package_id = parse_package_id(v("package_id"), data)?;
            let package_label = package_id
                .and_then(|id| data.packages.iter().find(|p| p.id == id))
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "none".to_string());
            Ok(Effect::SetUserPackage {
                user_id,
                username,
                package_id,
                package_label,
            })
        }
        SetUserOverrides => {
            let (user_id, username) = context_user(&form.context, data)?;
            let clear_all = optional_bool(v("clear"), "clear")?.unwrap_or(false);
            let patch = OverridePatch {
                quota_mb: optional_override_u64(v("quota_mb"), "quota_mb")?,
                quota_inodes: optional_override_u64(v("quota_inodes"), "quota_inodes")?,
                bandwidth_mb: optional_override_u64(v("bandwidth_mb"), "bandwidth_mb")?,
                cpu_quota_percent: optional_override_u32(
                    v("cpu_quota_percent"),
                    "cpu_quota_percent",
                )?,
                memory_limit_mb: optional_override_u64(v("memory_limit_mb"), "memory_limit_mb")?,
                io_weight: optional_override_u32(v("io_weight"), "io_weight")?,
                max_processes: optional_override_u32(v("max_processes"), "max_processes")?,
                bandwidth_rate_kbps: optional_override_u32(
                    v("bandwidth_rate_kbps"),
                    "bandwidth_rate_kbps",
                )?,
                max_domains: optional_override_u32(v("max_domains"), "max_domains")?,
                max_databases: optional_override_u32(v("max_databases"), "max_databases")?,
                max_ssh_keys: optional_override_u32(v("max_ssh_keys"), "max_ssh_keys")?,
                max_cron_jobs: optional_override_u32(v("max_cron_jobs"), "max_cron_jobs")?,
                php: optional_override_string(v("php"))?,
                sftp_enabled: optional_override_bool(v("sftp_enabled"), "sftp_enabled")?,
                webdav_enabled: optional_override_bool(v("webdav_enabled"), "webdav_enabled")?,
                ssh_shell_enabled: optional_override_bool(
                    v("ssh_shell_enabled"),
                    "ssh_shell_enabled",
                )?,
                php_enabled: optional_override_bool(v("php_enabled"), "php_enabled")?,
                php_mode: optional_override_string(v("php_mode"))?,
                max_apps: optional_override_u32(v("max_apps"), "max_apps")?,
                cron_enabled: optional_override_bool(v("cron_enabled"), "cron_enabled")?,
            };
            if let Some(Some(mode)) = &patch.php_mode {
                crate::php::validate_mode(mode).map_err(|error| error.to_string())?;
            }
            if !clear_all
                && patch.quota_mb.is_none()
                && patch.quota_inodes.is_none()
                && patch.bandwidth_mb.is_none()
                && patch.cpu_quota_percent.is_none()
                && patch.memory_limit_mb.is_none()
                && patch.io_weight.is_none()
                && patch.max_processes.is_none()
                && patch.bandwidth_rate_kbps.is_none()
                && patch.max_domains.is_none()
                && patch.max_databases.is_none()
                && patch.max_ssh_keys.is_none()
                && patch.max_cron_jobs.is_none()
                && patch.php.is_none()
                && patch.sftp_enabled.is_none()
                && patch.webdav_enabled.is_none()
                && patch.ssh_shell_enabled.is_none()
                && patch.php_enabled.is_none()
                && patch.php_mode.is_none()
                && patch.max_apps.is_none()
                && patch.cron_enabled.is_none()
            {
                return Err("provide an override value or clear=true".to_string());
            }
            Ok(Effect::SetUserOverrides {
                user_id,
                username,
                patch,
                clear_all,
            })
        }
        AddPackage | UpdatePackage => {
            let php_mode = optional_string(v("php_mode")).unwrap_or_else(|| "shared".to_string());
            crate::php::validate_mode(&php_mode).map_err(|error| error.to_string())?;
            let fields = packages::PackageFields {
                name: required(v("name"), "name")?,
                quota_mb: default_u64(v("quota_mb"), "quota_mb")?,
                quota_inodes: default_u64(v("quota_inodes"), "quota_inodes")?,
                bandwidth_mb: default_u64(v("bandwidth_mb"), "bandwidth_mb")?,
                cpu_quota_percent: default_u32(v("cpu_quota_percent"), "cpu_quota_percent")?,
                memory_limit_mb: default_u64(v("memory_limit_mb"), "memory_limit_mb")?,
                io_weight: default_u32(v("io_weight"), "io_weight")?,
                max_processes: default_u32(v("max_processes"), "max_processes")?,
                bandwidth_rate_kbps: default_u32(v("bandwidth_rate_kbps"), "bandwidth_rate_kbps")?,
                max_domains: default_u32(v("max_domains"), "max_domains")?,
                max_databases: default_u32(v("max_databases"), "max_databases")?,
                max_ssh_keys: default_u32(v("max_ssh_keys"), "max_ssh_keys")?,
                max_cron_jobs: default_u32(v("max_cron_jobs"), "max_cron_jobs")?,
                sftp_enabled: optional_bool(v("sftp_enabled"), "sftp_enabled")?.unwrap_or(true),
                webdav_enabled: optional_bool(v("webdav_enabled"), "webdav_enabled")?
                    .unwrap_or(true),
                ssh_shell_enabled: optional_bool(v("ssh_shell_enabled"), "ssh_shell_enabled")?
                    .unwrap_or(false),
                php_enabled: optional_bool(v("php_enabled"), "php_enabled")?.unwrap_or(true),
                php_mode,
                max_apps: default_u32(v("max_apps"), "max_apps")?,
                cron_enabled: optional_bool(v("cron_enabled"), "cron_enabled")?.unwrap_or(true),
                default_php: required(v("default_php"), "default_php")?,
            };
            if form.kind == AddPackage {
                Ok(Effect::AddPackage { fields })
            } else {
                let id = form
                    .context
                    .package_id
                    .ok_or_else(|| "select a package first".to_string())?;
                Ok(Effect::UpdatePackage {
                    id,
                    name: form
                        .context
                        .package_name
                        .clone()
                        .unwrap_or_else(|| fields.name.clone()),
                    fields,
                })
            }
        }
        RemovePackage => {
            let id = form
                .context
                .package_id
                .ok_or_else(|| "select a package first".to_string())?;
            Ok(Effect::RemovePackage {
                id,
                name: form
                    .context
                    .package_name
                    .clone()
                    .unwrap_or_else(|| format!("#{id}")),
            })
        }
        AddDomain => {
            let user_id = parse_user_id(v("user_id"), data)?;
            let username = data.username(user_id);
            let options = domain_options_from_form(form)?;
            Ok(Effect::AddDomain {
                user_id,
                username,
                host: required(v("host"), "host")?,
                options,
            })
        }
        UpdateDomain => {
            let (user_id, username, host) = context_domain(&form.context, data)?;
            let options = domain_options_from_form(form)?;
            Ok(Effect::UpdateDomain {
                user_id,
                username,
                host,
                options,
            })
        }
        VerifyDomain => {
            let (user_id, username, host) = context_domain(&form.context, data)?;
            Ok(Effect::VerifyDomain {
                user_id,
                username,
                host,
            })
        }
        SetCustomTls => {
            let (user_id, username, host) = context_domain(&form.context, data)?;
            let cert_pem = v("cert_pem").to_string();
            let key_pem = v("key_pem").to_string();
            if cert_pem.trim().is_empty() != key_pem.trim().is_empty() {
                return Err(
                    "provide both cert_pem and key_pem, or leave both empty to clear".to_string(),
                );
            }
            Ok(Effect::SetCustomTls {
                user_id,
                username,
                host,
                cert_pem,
                key_pem,
            })
        }
        RemoveDomain => {
            let (user_id, username, host) = context_domain(&form.context, data)?;
            Ok(Effect::RemoveDomain {
                user_id,
                username,
                host,
            })
        }
        FileOperation => {
            let (user_id, username) = context_user(&form.context, data)?;
            let kind = required(v("kind"), "kind")?.to_ascii_lowercase();
            if !matches!(kind.as_str(), "chmod" | "compress" | "extract") {
                return Err("`kind` must be chmod, compress or extract".to_string());
            }
            let path = required(v("path"), "path")?.to_string();
            let mode = if kind == "chmod" {
                let value = trim(v("mode")).to_string();
                if value.is_empty() {
                    return Err("`mode` is required for chmod".to_string());
                }
                Some(value)
            } else {
                None
            };
            Ok(Effect::FileOperation {
                user_id,
                username,
                kind,
                path,
                mode,
            })
        }
        AddKey => {
            let user_id = parse_user_id(v("user_id"), data)?;
            let username = data.username(user_id);
            Ok(Effect::AddKey {
                user_id,
                username,
                name: required(v("name"), "name")?,
                public_key: required(v("public_key"), "public_key")?,
            })
        }
        RemoveKey => {
            let (user_id, username) = context_user(&form.context, data)?;
            let key_id = form
                .context
                .key_id
                .ok_or_else(|| "select a key first".to_string())?;
            Ok(Effect::RemoveKey {
                user_id,
                username,
                key_id,
                name: form
                    .context
                    .key_name
                    .clone()
                    .unwrap_or_else(|| format!("#{key_id}")),
            })
        }
        AddDatabase => {
            let user_id = parse_user_id(v("user_id"), data)?;
            let username = data.username(user_id);
            Ok(Effect::AddDatabase {
                user_id,
                username,
                name: required(v("name"), "name")?,
                password_user: optional_bool(v("password_user"), "password_user")?.unwrap_or(false),
            })
        }
        RemoveDatabase => {
            let (user_id, username, database_id, name) = context_database(&form.context, data)?;
            Ok(Effect::RemoveDatabase {
                user_id,
                username,
                database_id,
                name,
            })
        }
        SetDatabasePasswordUser => {
            let (user_id, username, database_id, name) = context_database(&form.context, data)?;
            Ok(Effect::SetDatabasePassword {
                user_id,
                username,
                database_id,
                name,
                enabled: bool_value(v("password_user"), "password_user")?,
            })
        }
        RotateDatabasePassword => {
            let (user_id, username, database_id, name) = context_database(&form.context, data)?;
            Ok(Effect::RotateDatabasePassword {
                user_id,
                username,
                database_id,
                name,
            })
        }
        RevealDatabasePassword => {
            let (user_id, username, database_id, name) = context_database(&form.context, data)?;
            Ok(Effect::RevealDatabasePassword {
                user_id,
                username,
                database_id,
                name,
            })
        }
        AddBackup => {
            let (user_id, username, database_id, _name) = context_database(&form.context, data)?;
            let status = match optional_string(v("status")) {
                Some(status) => Some(
                    databases::validate_backup_status(&status)
                        .map_err(|error| error.to_string())?,
                ),
                None => None,
            };
            Ok(Effect::AddBackup {
                user_id,
                username,
                database_id,
                label: required(v("label"), "label")?,
                size_bytes: default_u64(v("size_bytes"), "size_bytes")?,
                checksum_sha256: optional_string(v("checksum_sha256")),
                status,
            })
        }
        RemoveBackup => {
            let (user_id, username, database_id, database_name) =
                context_database(&form.context, data)?;
            let backup_id = required(v("backup_id"), "backup_id")?
                .parse::<i64>()
                .ok()
                .filter(|id| *id > 0)
                .ok_or_else(|| "`backup_id` must be a positive integer".to_string())?;
            Ok(Effect::RemoveBackup {
                user_id,
                username,
                database_id,
                database_name,
                backup_id,
            })
        }
        CreateAccountBackup => {
            let (user_id, username) = context_user(&form.context, data)?;
            Ok(Effect::CreateAccountBackup { user_id, username })
        }
        RestoreAccountBackup => {
            let (user_id, username) = context_user(&form.context, data)?;
            let backup_id = optional_i64(v("backup_id"), "backup_id")?;
            if backup_id.is_some_and(|id| id <= 0) {
                return Err("`backup_id` must be positive".to_string());
            }
            let archive_path = optional_string(v("archive_path"));
            if backup_id.is_none() && archive_path.is_none() {
                return Err("provide `backup_id` or `archive_path`".to_string());
            }
            if backup_id.is_some() && archive_path.is_some() {
                return Err("provide only one of `backup_id` or `archive_path`".to_string());
            }
            Ok(Effect::RestoreAccountBackup {
                user_id,
                username,
                backup_id,
                archive_path,
            })
        }
        AddCronJob => {
            let user_id = parse_user_id(v("user_id"), data)?;
            let username = data.username(user_id);
            Ok(Effect::AddCronJob {
                user_id,
                username,
                schedule: required(v("schedule"), "schedule")?,
                command: required(v("command"), "command")?,
                enabled: optional_bool(v("enabled"), "enabled")?.unwrap_or(true),
                timeout_seconds: optional_u32(v("timeout_seconds"), "timeout_seconds")?,
                memory_mb: optional_u32(v("memory_mb"), "memory_mb")?,
            })
        }
        UpdateCronJob => {
            let (user_id, username, job_id) = context_job(&form.context, data)?;
            Ok(Effect::UpdateCronJob {
                user_id,
                username,
                job_id,
                schedule: optional_string(v("schedule")),
                command: optional_string(v("command")),
                enabled: optional_bool(v("enabled"), "enabled")?,
                timeout_seconds: optional_u32(v("timeout_seconds"), "timeout_seconds")?,
                memory_mb: optional_u32(v("memory_mb"), "memory_mb")?,
            })
        }
        SetCronEnabled => {
            let (user_id, username, job_id) = context_job(&form.context, data)?;
            Ok(Effect::UpdateCronJob {
                user_id,
                username,
                job_id,
                schedule: None,
                command: None,
                enabled: Some(bool_value(v("enabled"), "enabled")?),
                timeout_seconds: None,
                memory_mb: None,
            })
        }
        RemoveCronJob => {
            let (user_id, username, job_id) = context_job(&form.context, data)?;
            Ok(Effect::RemoveCronJob {
                user_id,
                username,
                job_id,
            })
        }
        AddApp | UpdateApp => {
            let user_id = parse_user_id(v("user_id"), data)?;
            let username = data.username(user_id);
            let name = required(v("name"), "name")?;
            let runtime = required(v("runtime"), "runtime")?;
            crate::apps::validate_runtime(&runtime).map_err(|error| error.to_string())?;
            let command = required(v("command"), "command")?;
            let fields = crate::store::AppFields {
                name,
                runtime,
                working_dir: optional_string(v("working_dir")).unwrap_or_else(|| ".".to_string()),
                command,
                env_json: optional_string(v("env_json")).unwrap_or_else(|| "{}".to_string()),
                port: optional_u16(v("port"), "port")?,
                autostart: optional_bool(v("autostart"), "autostart")?.unwrap_or(true),
                enabled: optional_bool(v("enabled"), "enabled")?.unwrap_or(true),
            };
            if form.kind == AddApp {
                Ok(Effect::AddApp {
                    user_id,
                    username,
                    fields,
                })
            } else {
                let app_id = optional_i64(v("app_id"), "app_id")?
                    .or(form.context.app_id)
                    .ok_or_else(|| "`app_id` is required".to_string())?;
                Ok(Effect::UpdateApp {
                    user_id,
                    username,
                    app_id,
                    fields,
                })
            }
        }
        DeleteApp => {
            let user_id = parse_user_id(v("user_id"), data)?;
            let username = data.username(user_id);
            let app_id = optional_i64(v("app_id"), "app_id")?
                .or(form.context.app_id)
                .ok_or_else(|| "`app_id` is required".to_string())?;
            let name = form
                .context
                .app_name
                .clone()
                .unwrap_or_else(|| format!("#{app_id}"));
            Ok(Effect::DeleteApp {
                user_id,
                username,
                app_id,
                name,
            })
        }
        AppAction => {
            let user_id = parse_user_id(v("user_id"), data)?;
            let username = data.username(user_id);
            let app_id = optional_i64(v("app_id"), "app_id")?
                .or(form.context.app_id)
                .ok_or_else(|| "`app_id` is required".to_string())?;
            let action = required(v("action"), "action")?;
            if !matches!(action.as_str(), "start" | "stop" | "restart" | "deploy") {
                return Err("`action` must be start, stop, restart or deploy".to_string());
            }
            let name = form
                .context
                .app_name
                .clone()
                .unwrap_or_else(|| format!("#{app_id}"));
            Ok(Effect::AppAction {
                user_id,
                username,
                app_id,
                name,
                action,
            })
        }
        AddDomainRoute => {
            let user_id = parse_user_id(v("user_id"), data)?;
            let username = data.username(user_id);
            let target_kind = required(v("target_kind"), "target_kind")?;
            if !matches!(target_kind.as_str(), "app" | "static") {
                return Err("`target_kind` must be app or static".to_string());
            }
            let options = crate::control::DomainRouteOptions {
                path_prefix: required(v("path_prefix"), "path_prefix")?,
                target_kind,
                app_id: optional_i64(v("app_id"), "app_id")?,
                target_port: optional_u16(v("target_port"), "target_port")?,
                web_path: optional_string(v("web_path")),
            };
            Ok(Effect::AddDomainRoute {
                user_id,
                username,
                host: required(v("host"), "host")?,
                options,
            })
        }
        DeleteDomainRoute => {
            let user_id = parse_user_id(v("user_id"), data)?;
            let username = data.username(user_id);
            let host = required(v("host"), "host")?;
            let route_id = optional_i64(v("route_id"), "route_id")?
                .or(form.context.route_id)
                .ok_or_else(|| "`route_id` is required".to_string())?;
            Ok(Effect::DeleteDomainRoute {
                user_id,
                username,
                host,
                route_id,
            })
        }
        SetAuditLimit => {
            let limit = required(v("limit"), "limit")?
                .parse::<u32>()
                .ok()
                .filter(|limit| (1..=1000).contains(limit))
                .ok_or_else(|| "`limit` must be between 1 and 1000".to_string())?;
            Ok(Effect::SetAuditLimit { limit })
        }
        PhpReload => Ok(Effect::PhpReload),
        CheckUpdate => Ok(Effect::CheckUpdate),
        RequestUpdate => {
            let target_version = required(v("target_version"), "target_version")?;
            let target_version = crate::update_job::validate_version(&target_version)
                .map_err(|error| format!("`target_version`: {error}"))?;
            Ok(Effect::RequestUpdate { target_version })
        }
    }
}

/// Confirmation prompt for an action.
pub fn confirm_prompt(kind: ActionKind, context: &ActionContext) -> String {
    let detail = if let Some(username) = &context.username {
        if let Some(host) = &context.host {
            format!("{username} / {host}")
        } else if let Some(database_name) = &context.database_name {
            format!("{username} / {database_name}")
        } else if let Some(job_id) = context.cron_job_id {
            format!("{username} / job {job_id}")
        } else if let Some(key_id) = context.key_id {
            format!("{username} / key {key_id}")
        } else if let Some(backup_id) = context.backup_id {
            format!("{username} / backup {backup_id}")
        } else {
            username.clone()
        }
    } else if let Some(name) = &context.package_name {
        name.clone()
    } else {
        "selected item".to_string()
    };
    let extra = if kind == ActionKind::RenameUser {
        "\n\nThe helper will stop nothing until a maintenance job runs; all database names and secrets are migrated."
    } else if kind == ActionKind::DeleteUser {
        "\n\nThe helper will soft-delete the account and schedule retention purge."
    } else {
        ""
    };
    format!(
        "{} for {detail}?\n\n[y] confirm   [n] cancel{extra}",
        kind.title()
    )
}

/// Convert action context + field values to a BTreeMap for tests/debugging.
pub fn field_values(form: &FormState) -> BTreeMap<&'static str, String> {
    form.fields
        .iter()
        .map(|field| (field.key, field.value.clone()))
        .collect()
}
