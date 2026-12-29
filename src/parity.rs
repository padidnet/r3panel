//! Measures (and enforces) CLI/TUI parameter parity against the local API.
//!
//! The source of truth is the generated local OpenAPI document. Every local
//! operator mutation operation (`POST`/`PATCH`/`PUT`/`DELETE`, excluding the
//! session-auth endpoints that do not exist in the offline CLI/TUI model) has
//! its path and JSON body parameter names compared with the parameters the
//! CLI accepts and the parameters covered by TUI actions.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::api::openapi_json;
use crate::packages::Package;
use crate::store;
use crate::tui::actions::{
    self, ActionContext, ActionKind, FieldKind, FormState, ALL_ACTION_KINDS,
};
use crate::tui::model::Data;

#[derive(Debug, Clone)]
struct ParamShape {
    name: String,
    location: &'static str,
    ty: Option<String>,
    required: bool,
    nullable: bool,
    enum_values: Vec<String>,
}

impl ParamShape {
    fn from_schema(name: String, location: &'static str, required: bool, schema: &Value) -> Self {
        let enum_values = schema["enum"]
            .as_array()
            .map(|values| {
                values
                    .iter()
                    .map(|value| {
                        value
                            .as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| value.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            name,
            location,
            ty: schema["type"].as_str().map(str::to_string),
            required,
            nullable: schema["nullable"].as_bool().unwrap_or(false),
            enum_values,
        }
    }
}

#[derive(Debug, Clone)]
struct ApiOperation {
    id: String,
    method: String,
    path: String,
    params: BTreeMap<String, ParamShape>,
    has_body: bool,
}

impl ApiOperation {
    fn param_names(&self) -> BTreeSet<String> {
        self.params.keys().cloned().collect()
    }
}

fn resolve_schema<'a>(spec: &'a Value, schema: &'a Value) -> &'a Value {
    match schema.get("$ref").and_then(Value::as_str) {
        Some(reference) => {
            let name = reference.rsplit('/').next().unwrap_or("");
            &spec["components"]["schemas"][name]
        }
        None => schema,
    }
}

fn operation_params(
    spec: &Value,
    path: &str,
    item: &Value,
    operation: &Value,
) -> BTreeMap<String, ParamShape> {
    let mut params = BTreeMap::new();
    if let Some(path_parameters) = item["parameters"].as_array() {
        for parameter in path_parameters {
            let resolved = match parameter.get("$ref").and_then(Value::as_str) {
                Some(reference) => {
                    let name = reference.rsplit('/').next().unwrap_or("");
                    &spec["components"]["parameters"][name]
                }
                None => parameter,
            };
            let name = resolved["name"].as_str().unwrap().to_string();
            let required = resolved["required"].as_bool().unwrap_or(false);
            let schema = &resolved["schema"];
            params.insert(
                name.clone(),
                ParamShape::from_schema(name, "path", required, schema),
            );
        }
    }
    for segment in path.split('/') {
        if let Some(name) = segment
            .strip_prefix('{')
            .and_then(|segment| segment.strip_suffix('}'))
        {
            params
                .entry(name.to_string())
                .or_insert_with(|| ParamShape {
                    name: name.to_string(),
                    location: "path",
                    ty: Some("string".to_string()),
                    required: true,
                    nullable: false,
                    enum_values: Vec::new(),
                });
        }
    }
    if let Some(schema) = operation.pointer("/requestBody/content/application~1json/schema") {
        let resolved = resolve_schema(spec, schema);
        let required: BTreeSet<String> = resolved["required"]
            .as_array()
            .map(|values| {
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(properties) = resolved["properties"].as_object() {
            for (name, schema) in properties {
                let shape =
                    ParamShape::from_schema(name.clone(), "body", required.contains(name), schema);
                params.insert(name.clone(), shape);
            }
        }
    }
    params
}

fn all_operations() -> Vec<ApiOperation> {
    let document: Value = serde_json::from_str(openapi_json()).unwrap();
    let mut operations = Vec::new();
    let paths = document["paths"].as_object().unwrap();
    for (path, item) in paths {
        for method in ["get", "post", "patch", "put", "delete"] {
            let Some(operation) = item.get(method) else {
                continue;
            };
            let id = operation["operationId"].as_str().unwrap().to_string();
            let params = operation_params(&document, path, item, operation);
            let has_body = operation
                .pointer("/requestBody/content/application~1json/schema")
                .is_some();
            operations.push(ApiOperation {
                id,
                method: method.to_string(),
                path: path.clone(),
                params,
                has_body,
            });
        }
    }
    operations.sort_by(|left, right| left.id.cmp(&right.id));
    operations
}

fn local_mutation_operations() -> Vec<ApiOperation> {
    all_operations()
        .into_iter()
        .filter(|operation| {
            matches!(
                operation.method.as_str(),
                "post" | "patch" | "put" | "delete"
            ) && !operation.path.starts_with("/v1/auth/")
        })
        .collect()
}

/// Canonical API parameter names covered by CLI commands.
fn cli_parameters(operation_id: &str) -> Option<&'static [&'static str]> {
    use Operation::*;
    let operation = match operation_id {
        "createUser" => CreateUser,
        "updateUser" => UpdateUser,
        "requestUserRename" => RequestRename,
        "userAction" => UserAction,
        "addUserKey" => AddKey,
        "removeUserKey" => RemoveKey,
        "addUserDatabase" => AddDatabase,
        "updateUserDatabase" => UpdateDatabase,
        "removeUserDatabase" => RemoveDatabase,
        "rotateUserDatabasePassword" => RotateDatabasePassword,
        "addDatabaseBackup" => AddDatabaseBackup,
        "removeDatabaseBackup" => RemoveDatabaseBackup,
        "addCronJob" => AddCronJob,
        "updateCronJob" => UpdateCronJob,
        "removeCronJob" => RemoveCronJob,
        "createUserDomain" => CreateDomain,
        "updateUserDomain" => UpdateDomain,
        "verifyUserDomain" => VerifyDomain,
        "setUserDomainCustomTls" => SetCustomTls,
        "deleteUserDomain" => DeleteDomain,
        "addPackage" => AddPackage,
        "updatePackage" => UpdatePackage,
        "removePackage" => RemovePackage,
        "setUserPackage" => SetUserPackage,
        "updateUserLimits" => UpdateUserLimits,
        "createApp" => CreateApp,
        "updateApp" => UpdateApp,
        "deleteApp" => DeleteApp,
        "appAction" => AppAction,
        "addDomainRoute" => AddDomainRoute,
        "deleteDomainRoute" => DeleteDomainRoute,
        "createUserBackup" => CreateUserBackup,
        "restoreUserBackup" => RestoreUserBackup,
        "checkUpdate" => CheckUpdate,
        "requestUpdate" => RequestUpdate,
        "requestFileOperation" => FileOp,
        "phpReload" => PhpReload,
        _ => return None,
    };
    Some(operation.params())
}

enum Operation {
    CreateUser,
    UpdateUser,
    RequestRename,
    UserAction,
    AddKey,
    RemoveKey,
    AddDatabase,
    UpdateDatabase,
    RemoveDatabase,
    RotateDatabasePassword,
    AddDatabaseBackup,
    RemoveDatabaseBackup,
    AddCronJob,
    UpdateCronJob,
    RemoveCronJob,
    CreateDomain,
    UpdateDomain,
    VerifyDomain,
    SetCustomTls,
    DeleteDomain,
    AddPackage,
    UpdatePackage,
    RemovePackage,
    SetUserPackage,
    UpdateUserLimits,
    CreateApp,
    UpdateApp,
    DeleteApp,
    AppAction,
    AddDomainRoute,
    DeleteDomainRoute,
    CreateUserBackup,
    RestoreUserBackup,
    CheckUpdate,
    RequestUpdate,
    FileOp,
    PhpReload,
}

impl Operation {
    fn params(self) -> &'static [&'static str] {
        use Operation::*;
        match self {
            CreateUser => &[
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
            ],
            UpdateUser => &[
                "user_id",
                "password",
                "role",
                "disabled",
                "display_name",
                "email",
            ],
            RequestRename => &["user_id", "new_username", "confirm"],
            UserAction => &["user_id", "action", "confirm", "reason"],
            AddKey => &["user_id", "name", "public_key"],
            RemoveKey => &["user_id", "key_id"],
            AddDatabase => &["user_id", "name", "password_user"],
            UpdateDatabase => &["user_id", "database_id", "password_user"],
            RemoveDatabase => &["user_id", "database_id"],
            RotateDatabasePassword => &["user_id", "database_id"],
            AddDatabaseBackup => &[
                "user_id",
                "database_id",
                "label",
                "size_bytes",
                "checksum_sha256",
                "status",
            ],
            RemoveDatabaseBackup => &["user_id", "database_id", "backup_id"],
            AddCronJob => &[
                "user_id",
                "schedule",
                "command",
                "enabled",
                "timeout_seconds",
                "memory_mb",
            ],
            UpdateCronJob => &[
                "user_id",
                "job_id",
                "schedule",
                "command",
                "enabled",
                "timeout_seconds",
                "memory_mb",
            ],
            RemoveCronJob => &["user_id", "job_id"],
            CreateDomain => &[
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
            ],
            UpdateDomain => &[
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
            ],
            // CLI resolves the owning user_id from the unique host target.
            VerifyDomain => &["user_id", "host"],
            SetCustomTls => &["user_id", "host", "cert_pem", "key_pem"],
            DeleteDomain => &["user_id", "host"],
            AddPackage => &[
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
            ],
            UpdatePackage => &[
                "package_id",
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
            ],
            RemovePackage => &["package_id"],
            SetUserPackage => &["user_id", "package_id"],
            UpdateUserLimits => &[
                "user_id",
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
            ],
            CreateApp => &[
                "user_id",
                "name",
                "runtime",
                "working_dir",
                "command",
                "env_json",
                "port",
                "autostart",
                "enabled",
            ],
            UpdateApp => &[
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
            ],
            DeleteApp => &["user_id", "app_id"],
            AppAction => &["user_id", "app_id", "action"],
            AddDomainRoute => &[
                "user_id",
                "host",
                "path_prefix",
                "target_kind",
                "app_id",
                "target_port",
                "web_path",
            ],
            DeleteDomainRoute => &["user_id", "host", "route_id"],
            CreateUserBackup => &["user_id"],
            RestoreUserBackup => &["user_id", "backup_id", "archive_path", "confirm"],
            CheckUpdate => &[],
            RequestUpdate => &["target_version", "confirm"],
            FileOp => &["user_id", "kind", "path", "mode"],
            PhpReload => &[],
        }
    }
}

fn tui_parameters(operation_id: &str) -> BTreeSet<String> {
    let mut params = BTreeSet::new();
    for kind in ALL_ACTION_KINDS {
        let spec = actions::spec(kind);
        if spec.operation_id == operation_id {
            params.extend(spec.path_params.iter().map(|param| param.to_string()));
            params.extend(spec.body_params.iter().map(|param| param.to_string()));
        }
    }
    params
}

#[test]
fn tui_action_forms_match_declared_spec_fields() {
    let data = Data::default();
    for kind in ALL_ACTION_KINDS {
        let spec = actions::spec(kind);
        let form = actions::build_form(kind, ActionContext::default(), &data);
        let actual: Vec<&str> = form.fields.iter().map(|field| field.key).collect();
        assert_eq!(
            actual,
            spec.form_fields.to_vec(),
            "{kind:?} form fields drift from parity spec"
        );
        for field in spec.form_fields {
            assert!(
                spec.path_params.contains(field) || spec.body_params.contains(field),
                "{kind:?} form field `{field}` is not declared in its API spec"
            );
        }
        assert!(
            !spec.operation_id.is_empty(),
            "{kind:?} missing operationId"
        );
    }
}

#[test]
fn cli_and_tui_cover_local_api_mutation_parameters() {
    let operations = local_mutation_operations();
    assert!(!operations.is_empty());
    let mut total_params = 0usize;
    let mut cli_covered = 0usize;
    let mut tui_covered = 0usize;
    let mut cli_operations = 0usize;
    let mut tui_operations = 0usize;
    let mut missing_cli = Vec::new();
    let mut missing_tui = Vec::new();
    let mut missing_cli_operations = Vec::new();
    let mut missing_tui_operations = Vec::new();
    let mut unexpected = Vec::new();
    let mut operation_ids = BTreeMap::new();

    for operation in &operations {
        operation_ids.insert(operation.id.clone(), operation.params.len());
        total_params += operation.params.len();
        let cli = cli_parameters(&operation.id)
            .map(|params| params.iter().copied().collect::<BTreeSet<_>>());
        if cli.is_some() {
            cli_operations += 1;
        } else {
            missing_cli_operations.push(operation.id.clone());
        }
        let cli = cli.unwrap_or_default();
        let tui = tui_parameters(&operation.id);
        let has_tui_action = ALL_ACTION_KINDS
            .iter()
            .any(|kind| actions::spec(*kind).operation_id == operation.id);
        if !has_tui_action {
            missing_tui_operations.push(operation.id.clone());
        } else {
            tui_operations += 1;
        }
        let expected = operation.param_names();
        for param in &expected {
            if cli.contains(param.as_str()) {
                cli_covered += 1;
            } else {
                missing_cli.push(format!("{}:{param}", operation.id));
            }
            if tui.contains(param) {
                tui_covered += 1;
            } else {
                missing_tui.push(format!("{}:{param}", operation.id));
            }
        }
        for param in &cli {
            if !expected.contains(*param) {
                unexpected.push(format!("cli {}:{param}", operation.id));
            }
        }
        for param in &tui {
            if !expected.contains(param) {
                unexpected.push(format!("tui {}:{param}", operation.id));
            }
        }
    }

    // Every TUI action must name a real operation in the generated local API.
    let document: Value = serde_json::from_str(openapi_json()).unwrap();
    for kind in ALL_ACTION_KINDS {
        let operation_id = actions::spec(kind).operation_id;
        let found = document["paths"].as_object().unwrap().values().any(|item| {
            ["get", "post", "patch", "put", "delete"]
                .iter()
                .any(|method| {
                    item.get(*method)
                        .and_then(|operation| operation.get("operationId"))
                        .and_then(Value::as_str)
                        == Some(operation_id)
                })
        });
        assert!(
            found,
            "TUI action {kind:?} references unknown API operation {operation_id}"
        );
    }

    let cli_percent = cli_covered as f64 * 100.0 / total_params as f64;
    let tui_percent = tui_covered as f64 * 100.0 / total_params as f64;
    let operation_count = operation_ids.len();
    eprintln!(
        "local API mutations: {operation_count} operations, {total_params} parameters; CLI ops {cli_operations}/{operation_count}, params {cli_covered}/{total_params} ({cli_percent:.1}%); TUI ops {tui_operations}/{operation_count}, params {tui_covered}/{total_params} ({tui_percent:.1}%)"
    );

    assert!(
        missing_cli_operations.is_empty(),
        "CLI missing API operations: {missing_cli_operations:?}"
    );
    assert!(
        missing_tui_operations.is_empty(),
        "TUI missing API operations: {missing_tui_operations:?}"
    );
    assert_eq!(cli_operations, operation_count);
    assert_eq!(tui_operations, operation_count);
    assert!(
        missing_cli.is_empty(),
        "CLI missing API params: {missing_cli:?}"
    );
    assert!(
        missing_tui.is_empty(),
        "TUI missing API params: {missing_tui:?}"
    );
    assert!(unexpected.is_empty(), "unexpected params: {unexpected:?}");
    assert_eq!(cli_covered, total_params);
    assert_eq!(tui_covered, total_params);
}

fn sample_data() -> Data {
    use crate::tui::model::{BandwidthRow, CronRow, DatabaseBackupRow, DatabaseRow, KeyRow};
    Data {
        users: vec![store::User {
            id: 30_000,
            username: "alice".to_string(),
            display_name: "Alice".to_string(),
            email: String::new(),
            role: "user".to_string(),
            disabled: false,
            root: "/home/alice".to_string(),
            php: "8.2".to_string(),
            state: "stopped".to_string(),
            quota_mb: 1024,
            quota_inodes: 5000,
            deleted_at: None,
            suspended_at: None,
            suspended_reason: String::new(),
            created_at: 1,
            package_id: Some(7),
        }],
        packages: vec![Package {
            id: 7,
            name: "starter".to_string(),
            quota_mb: 1024,
            quota_inodes: 5000,
            bandwidth_mb: 20_000,
            cpu_quota_percent: 100,
            memory_limit_mb: 512,
            io_weight: 100,
            max_processes: 64,
            bandwidth_rate_kbps: 0,
            max_domains: 4,
            max_databases: 4,
            max_ssh_keys: 4,
            max_cron_jobs: 4,
            sftp_enabled: true,
            webdav_enabled: true,
            ssh_shell_enabled: false,
            php_enabled: true,
            php_mode: "shared".to_string(),
            max_apps: 2,
            cron_enabled: true,
            default_php: "8.2".to_string(),
            created_at: 1,
            updated_at: 1,
        }],
        domains: vec![store::Domain {
            host: "shop.example.com".to_string(),
            user_id: 30_000,
            target_kind: "php".to_string(),
            web_path: "public_html".to_string(),
            php: "8.2".to_string(),
            php_settings_json: "{}".to_string(),
            php_extensions_json: "[]".to_string(),
            spa_fallback: false,
            app_id: None,
            target_port: None,
            token: "a".repeat(64),
            status: "pending".to_string(),
            verified_at: None,
            checked_at: None,
            failed_at: None,
            tls_mode: "off".to_string(),
            tls_source: "acme".to_string(),
            tls_status: "disabled".to_string(),
            tls_expires_at: None,
            tls_checked_at: None,
            tls_error: String::new(),
        }],
        databases: vec![DatabaseRow {
            username: "alice".to_string(),
            database: store::UserDatabase {
                id: 3,
                user_id: 30_000,
                name: "alice_shopdb".to_string(),
                state: "active".to_string(),
                created_at: 1,
                password_user: true,
                password_version: 1,
                password_rotated_at: Some(1),
            },
        }],
        keys: vec![KeyRow {
            username: "alice".to_string(),
            key: store::UserKey {
                id: 4,
                user_id: 30_000,
                name: "laptop".to_string(),
                public_key: "ssh-ed25519 AAAA".to_string(),
                fingerprint: "SHA256:abc".to_string(),
                created_at: 1,
            },
        }],
        cron: vec![CronRow {
            username: "alice".to_string(),
            job: store::CronJob {
                id: 5,
                user_id: 30_000,
                schedule: "*/5 * * * *".to_string(),
                command: "echo hi".to_string(),
                enabled: true,
                timeout_seconds: 60,
                memory_mb: 128,
                created_at: 1,
                updated_at: 1,
            },
        }],
        backups: vec![DatabaseBackupRow {
            username: "alice".to_string(),
            database_id: 3,
            backup: store::DatabaseBackup {
                id: 9,
                database_id: 3,
                user_id: 30_000,
                label: "nightly".to_string(),
                size_bytes: 1,
                checksum_sha256: "a".repeat(64),
                status: "verified".to_string(),
                created_at: 1,
                completed_at: Some(1),
            },
        }],
        php_versions: vec!["8.2".to_string(), "8.3".to_string()],
        bandwidth: vec![BandwidthRow {
            user_id: 30_000,
            view: crate::system::UserBandwidthView {
                period: "2026-12".to_string(),
                used_bytes: 0,
                limit_mb: 20_000,
                limit_bytes: 20_000 * 1024 * 1024,
                unlimited: false,
                percent: Some(0),
                limited: false,
                warned: false,
            },
        }],
        ..Data::default()
    }
}

fn sample_context(kind: ActionKind) -> ActionContext {
    use ActionKind::*;
    let user = ActionContext {
        user_id: Some(30_000),
        username: Some("alice".to_string()),
        ..ActionContext::default()
    };
    let package = ActionContext {
        package_id: Some(7),
        package_name: Some("starter".to_string()),
        ..ActionContext::default()
    };
    let domain = ActionContext {
        host: Some("shop.example.com".to_string()),
        ..user.clone()
    };
    let database = ActionContext {
        database_id: Some(3),
        database_name: Some("alice_shopdb".to_string()),
        ..user.clone()
    };
    let key = ActionContext {
        key_id: Some(4),
        key_name: Some("laptop".to_string()),
        ..user.clone()
    };
    let job = ActionContext {
        cron_job_id: Some(5),
        ..user.clone()
    };
    match kind {
        AddUser | AddPackage => ActionContext::default(),
        UpdatePackage | RemovePackage => package,
        UpdateDomain | VerifyDomain | SetCustomTls | RemoveDomain => domain,
        AddDomain | AddKey | AddDatabase | AddCronJob | AddApp => user,
        UpdateApp | DeleteApp | AppAction => user,
        AddDomainRoute | DeleteDomainRoute => domain,
        RemoveKey => key,
        RemoveDatabase
        | SetDatabasePasswordUser
        | RotateDatabasePassword
        | RevealDatabasePassword
        | AddBackup
        | RemoveBackup => database,
        UpdateCronJob | SetCronEnabled | RemoveCronJob => job,
        StartUser
        | StopUser
        | SuspendUser
        | DeleteUser
        | SetUserPassword
        | SetUserDisabled
        | SetUserRole
        | RenameUser
        | SetDisplayName
        | SetEmail
        | SetUserPackage
        | SetUserOverrides
        | CreateAccountBackup
        | RestoreAccountBackup
        | ActionKind::FileOperation => user,
        SetAuditLimit | CheckUpdate | RequestUpdate | PhpReload => ActionContext::default(),
    }
}

fn fill_valid_form(form: &mut FormState) {
    const KEY: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMQGMOBDD8CX7sPw+jpllYLxVjEUUYDt6JElenNBXORX laptop";
    for field in &mut form.fields {
        if !field.value.is_empty() {
            continue;
        }
        let value = match field.key {
            "username" => "carol",
            "email" => "carol@example.com",
            "password" => "correct horse battery",
            "role" => "user",
            "new_username" => "alice2",
            "host" => "new.example.com",
            "user_id" => "alice",
            "package_id" => "7",
            "name" => match form.kind {
                ActionKind::AddKey => "laptop",
                ActionKind::AddDatabase => "appdb",
                ActionKind::AddPackage | ActionKind::UpdatePackage => "starter",
                _ => "sample",
            },
            "public_key" => KEY,
            "schedule" => "*/5 * * * *",
            "command" => "echo hi",
            "label" => "nightly",
            "backup_id" => "9",
            "default_php" => "8.2",
            "runtime" => "python",
            "working_dir" => ".",
            "env_json" => "{}",
            "target_kind" => match form.kind {
                ActionKind::AddDomain | ActionKind::UpdateDomain => "php",
                ActionKind::AddDomainRoute => "app",
                _ => continue,
            },
            "action" => match form.kind {
                ActionKind::SuspendUser => "suspend",
                _ => "restart",
            },
            "reason" => "maintenance",
            "path_prefix" => "/api/",
            "path" => "public_html/index.php",
            "app_id" => match form.kind {
                ActionKind::UpdateApp | ActionKind::DeleteApp | ActionKind::AppAction => "1",
                _ => continue,
            },
            "target_version" => "0.12.0",
            "route_id" => match form.kind {
                ActionKind::DeleteDomainRoute => "1",
                _ => continue,
            },
            "cert_pem" => "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----",
            "key_pem" => "-----BEGIN PRIVATE KEY-----\nBBBB\n-----END PRIVATE KEY-----",
            _ => continue,
        };
        field.value = value.to_string();
    }
    if form.kind == ActionKind::SetUserOverrides
        && form
            .fields
            .iter()
            .filter(|field| field.key != "clear")
            .all(|field| field.value.trim().is_empty())
    {
        if let Some(field) = form.fields.iter_mut().find(|field| field.key == "quota_mb") {
            field.value = "1024".to_string();
        }
    }
}

fn api_operation_map() -> BTreeMap<String, ApiOperation> {
    all_operations()
        .into_iter()
        .map(|operation| (operation.id.clone(), operation))
        .collect()
}

#[test]
fn tui_forms_validate_types_enums_required_fields_and_booleans() {
    let data = sample_data();
    let operations = api_operation_map();
    for kind in ALL_ACTION_KINDS {
        let spec = actions::spec(kind);
        let operation = operations
            .get(spec.operation_id)
            .unwrap_or_else(|| panic!("{kind:?}: unknown API operation {}", spec.operation_id));
        let mut form = actions::build_form(kind, sample_context(kind), &data);
        fill_valid_form(&mut form);
        let valid = actions::parse_form(&form, &data);
        assert!(valid.is_ok(), "{kind:?}: valid form rejected: {valid:?}");

        for (index, field) in form.fields.iter().enumerate() {
            let shape = operation
                .params
                .get(field.key)
                .unwrap_or_else(|| panic!("{kind:?}: field `{}` not in API", field.key));
            if shape.ty.as_deref() == Some("boolean") {
                assert_eq!(
                    field.kind,
                    FieldKind::Bool,
                    "{kind:?}: boolean field `{}` must use bool toggle",
                    field.key
                );
            } else {
                assert_ne!(
                    field.kind,
                    FieldKind::Bool,
                    "{kind:?}: non-boolean field `{}` must not use bool toggle",
                    field.key
                );
            }
            if shape.ty.as_deref() == Some("boolean") {
                let mut bad = form.clone();
                bad.fields[index].value = "maybe".to_string();
                assert!(
                    actions::parse_form(&bad, &data).is_err(),
                    "{kind:?}: invalid boolean accepted for `{}`",
                    field.key
                );
            }
            if shape.ty.as_deref() == Some("integer") {
                let mut bad = form.clone();
                bad.fields[index].value = "not-an-integer".to_string();
                assert!(
                    actions::parse_form(&bad, &data).is_err(),
                    "{kind:?}: invalid integer accepted for `{}`",
                    field.key
                );
            }
            if !shape.enum_values.is_empty() {
                let mut bad = form.clone();
                bad.fields[index].value = "__invalid_enum__".to_string();
                assert!(
                    actions::parse_form(&bad, &data).is_err(),
                    "{kind:?}: invalid enum accepted for `{}`",
                    field.key
                );
            }
            if shape.required && !shape.nullable {
                let mut bad = form.clone();
                bad.fields[index].value.clear();
                assert!(
                    actions::parse_form(&bad, &data).is_err(),
                    "{kind:?}: clearing required field `{}` was accepted",
                    field.key
                );
            }
        }
    }

    // Every required body field must be a form field or an explicit implicit flag.
    let implicit = ["action", "confirm"];
    for operation in local_mutation_operations() {
        let form_fields: BTreeSet<String> = ALL_ACTION_KINDS
            .iter()
            .flat_map(|kind| {
                let spec = actions::spec(*kind);
                if spec.operation_id == operation.id {
                    spec.form_fields
                        .iter()
                        .map(|field| (*field).to_string())
                        .collect::<Vec<_>>()
                } else {
                    Vec::new()
                }
            })
            .collect();
        for shape in operation.params.values() {
            if shape.location == "body"
                && shape.required
                && !shape.nullable
                && !form_fields.contains(&shape.name)
                && !implicit.contains(&shape.name.as_str())
            {
                panic!(
                    "required body field `{}` of {} has no TUI form field",
                    shape.name, operation.id
                );
            }
        }
    }
}

const API_ONLY_OPERATIONS: &[(&str, &str)] = &[
    ("health", "liveness probe"),
    ("openapi", "API document metadata"),
    ("branding", "public branding metadata for login/header"),
    ("login", "session auth only"),
    ("logout", "session auth only"),
    ("me", "session auth only"),
    (
        "changePassword",
        "authenticated self-service session endpoint",
    ),
    ("adminerAuthorize", "internal nginx auth_request"),
    ("filesAuthorize", "internal nginx auth_request"),
    ("listApiTokens", "session-auth token management endpoint"),
    ("createApiToken", "session-auth token management endpoint"),
    ("revokeApiToken", "session-auth token management endpoint"),
    ("setupTotp", "session-auth two-factor enrollment endpoint"),
    ("enableTotp", "session-auth two-factor enrollment endpoint"),
    ("disableTotp", "session-auth two-factor enrollment endpoint"),
    (
        "markNotificationsRead",
        "authenticated notification inbox endpoint",
    ),
];

/// Read operation -> (CLI command surface, TUI screen/detail surface).
fn read_surface(operation_id: &str) -> Option<(&'static str, &'static str)> {
    Some(match operation_id {
        "metrics" => ("metrics --json", "Dashboard throttle user/ip"),
        "metricsPrometheus" => ("metrics (Prometheus text)", "Dashboard throttle user/ip"),
        "status" => ("status", "Dashboard overview"),
        "audit" => ("audit", "Audit screen"),
        "auditLimit" => ("audit <limit>", "Audit action Set the audit limit"),
        "jobs" => ("jobs", "Jobs screen queue/active jobs"),
        "updateStatus" => ("update info", "Dashboard updates"),
        "listPackages" => ("package list", "Packages screen"),
        "getPackage" => ("package list", "Packages detail"),
        "listUsers" => ("user list", "Users screen"),
        "getUser" => ("user list", "Users detail"),
        "getUserRename" => ("user rename-status", "Jobs screen latest rename jobs"),
        "getUserLimits" => ("user overrides", "Users detail limits/overrides"),
        "getUserBandwidth" => ("user bandwidth", "Users detail bandwidth"),
        "getUserUsage" => ("user usage", "Users detail resource usage"),
        "getTotpStatus" => ("user totp-status", "Account security"),
        "listNotifications" => ("notification list", "Account notifications"),
        "listUserKeys" => ("key list", "Keys screen"),
        "listUserDatabases" => ("database list", "Databases screen"),
        "getUserDatabasePassword" => ("database password", "Databases action Reveal password"),
        "listDatabaseBackups" => ("database backups", "Databases detail backups"),
        "listCronJobs" => ("cron list", "Cron screen"),
        "listUserDomains" => ("domain list", "Domains screen"),
        "getUserDomain" => ("domain list", "Domains detail"),
        "phpVersions" => ("php versions", "Dashboard PHP baseline"),
        "phpRuntime" => ("php status", "Packages PHP runtime/pools"),
        "listUserApps" => ("app list", "Users detail apps"),
        "getUserApp" => ("app list", "Users detail apps"),
        "getUserAppLogs" => ("app logs", "Users detail app logs"),
        "getUserAppDiagnostics" => ("app diagnostics", "Users detail apps diagnostics"),
        "listDomainRoutes" => ("domain route list", "Domains detail routes"),
        "listUserBackups" => ("backup list", "Users detail backups"),
        _ => return None,
    })
}

#[test]
fn read_operations_and_exclusions_are_intentional_and_mapped() {
    let operations = api_operation_map();
    let mutation_ids: BTreeSet<String> = local_mutation_operations()
        .into_iter()
        .map(|operation| operation.id)
        .collect();
    let api_only: BTreeSet<&str> = API_ONLY_OPERATIONS
        .iter()
        .map(|(operation, _)| *operation)
        .collect();
    for (operation, reason) in API_ONLY_OPERATIONS {
        assert!(
            !reason.is_empty(),
            "API-only operation {operation} needs a reason"
        );
        assert!(
            operations.contains_key(*operation),
            "stale API-only classification: {operation}"
        );
    }
    let mut mapped_reads = 0usize;
    for (id, operation) in &operations {
        if mutation_ids.contains(id) {
            assert!(
                !api_only.contains(id.as_str()),
                "operation {id} classified as both mutation and API-only"
            );
            continue;
        }
        if api_only.contains(id.as_str()) {
            assert!(
                read_surface(id).is_none(),
                "operation {id} classified as both API-only and read"
            );
            continue;
        }
        let (cli, tui) = read_surface(id)
            .unwrap_or_else(|| panic!("unclassified local API read operation {id}"));
        assert!(!cli.is_empty() && !tui.is_empty());
        assert_eq!(operation.method, "get", "{id} read mapping expects GET");
        mapped_reads += 1;
    }
    assert_eq!(mapped_reads, 32);
    // TUI actions used by the read map must exist.
    assert!(ALL_ACTION_KINDS.contains(&ActionKind::SetAuditLimit));
    assert!(ALL_ACTION_KINDS.contains(&ActionKind::RevealDatabasePassword));
    assert_eq!(
        actions::spec(ActionKind::SetAuditLimit).operation_id,
        "auditLimit"
    );
    assert_eq!(
        actions::spec(ActionKind::RevealDatabasePassword).operation_id,
        "getUserDatabasePassword"
    );
}

fn extract_only_sets(source: &str) -> Vec<BTreeSet<String>> {
    let mut sets = Vec::new();
    let mut position = 0usize;
    while let Some(offset) = source[position..].find("only(") {
        let call_start = position + offset + "only(".len();
        let Some(bracket_offset) = source[call_start..].find('[') else {
            break;
        };
        let bracket_start = call_start + bracket_offset;
        if !source[call_start..bracket_start].contains("&body") {
            // Skip the `fn only(object: ..., allowed: &[...])` definition and
            // any non-body calls rather than pairing them with later brackets.
            position = call_start;
            continue;
        }
        let Some(relative_end) = source[bracket_start..].find(']') else {
            break;
        };
        let bracket_end = bracket_start + relative_end;
        let segment = &source[bracket_start..=bracket_end];
        let mut fields = BTreeSet::new();
        let mut chars = segment.chars().peekable();
        while let Some(character) = chars.next() {
            if character != '"' {
                continue;
            }
            let mut field = String::new();
            for next in chars.by_ref() {
                if next == '"' {
                    break;
                }
                field.push(next);
            }
            fields.insert(field);
        }
        sets.push(fields);
        position = bracket_end + 1;
    }
    sets
}

#[test]
fn api_handler_allowed_fields_match_openapi_request_body_fields() {
    let mut actual = extract_only_sets(include_str!("api.rs"));
    for source in [
        include_str!("api/user_handlers.rs"),
        include_str!("api/backup_handlers.rs"),
        include_str!("api/users.rs"),
        include_str!("api/package_handlers.rs"),
        include_str!("api/app_handlers.rs"),
        include_str!("api/token_handlers.rs"),
        include_str!("api/totp_handlers.rs"),
        include_str!("api/notification_handlers.rs"),
        include_str!("api/update_handlers.rs"),
        include_str!("api/files.rs"),
    ] {
        actual.extend(extract_only_sets(source));
    }
    let mut expected: Vec<BTreeSet<String>> = all_operations()
        .into_iter()
        .filter(|operation| operation.has_body)
        .map(|operation| {
            operation
                .params
                .into_iter()
                .filter_map(|(name, shape)| (shape.location == "body").then_some(name))
                .collect::<BTreeSet<_>>()
        })
        .collect();
    actual.sort();
    expected.sort();
    assert_eq!(
        actual, expected,
        "API handler only(...) field lists drifted from OpenAPI request schemas"
    );
    assert_eq!(expected.len(), 33);
}

fn config_keys_from_rust(source: &str) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for line in source.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix('"') else {
            continue;
        };
        let Some((key, _)) = rest.split_once("\" =>") else {
            continue;
        };
        if !key.is_empty()
            && key
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        {
            keys.insert(key.to_string());
        }
    }
    keys
}

fn config_keys_from_block(block: &str) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for line in block.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, _)) = trimmed.split_once('=') else {
            continue;
        };
        keys.insert(key.trim().to_string());
    }
    keys
}

fn between<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let after_start = source
        .find(start)
        .unwrap_or_else(|| panic!("missing marker {start:?}"));
    let rest = &source[after_start + start.len()..];
    let end_offset = rest
        .find(end)
        .unwrap_or_else(|| panic!("missing end marker {end:?}"));
    &rest[..end_offset]
}

#[test]
fn config_template_parser_defaults_and_docs_match() {
    let parser_keys = config_keys_from_rust(include_str!("config.rs"));
    assert_eq!(parser_keys.len(), 62, "config parser keys changed");
    let install = include_str!("../scripts/install.sh");
    let template = between(install, "<<__R3PANEL_CONF__", "__R3PANEL_CONF__");
    let template = template
        .split_once('\n')
        .map(|(_, rest)| rest)
        .unwrap_or(template);
    let template_keys = config_keys_from_block(template);
    assert_eq!(
        template_keys, parser_keys,
        "installer config template drifted from Config parser keys"
    );
    let docs = include_str!("../docs/deployment.md");
    let docs_after = &docs[docs
        .find("The installed `r3panel.conf`")
        .expect("deployment docs missing installed config section")..];
    let docs_block = docs_after
        .split_once("```ini")
        .expect("deployment docs missing ini block")
        .1
        .split_once("```")
        .expect("deployment docs ini block not closed")
        .0;
    let docs_keys = config_keys_from_block(docs_block);
    assert_eq!(
        docs_keys, parser_keys,
        "deployment docs config example drifted from Config parser keys"
    );
}

#[test]
fn installer_upgrade_stops_units_preserves_config_and_validates_nginx() {
    let install = include_str!("../scripts/install.sh");
    for needle in [
        "systemctl stop r3panel-queue.path r3panel-helper.timer",
        "CONFIG_BACKUP=/etc/r3panel/r3panel.conf.pre-upgrade",
        "install -m 0600 -o root -g root \"$CONFIG_PATH\" \"$CONFIG_BACKUP\"",
        "record file \"$CONFIG_BACKUP\"",
        "awk '",
        "write_file \"$CONFIG_PATH\" 0640 root:r3panel-web < \"$CONFIG_MERGED\"",
        "nginx_dump=$(\"$NGINX_BIN\" -T 2>&1)",
        "'^# configuration file /etc/nginx/conf\\.d/r3panel\\.conf:'",
        "systemctl reload nginx",
        "systemctl start r3panel-helper.service",
    ] {
        assert!(
            install.contains(needle),
            "installer upgrade safety marker missing: {needle}"
        );
    }
    assert!(
        install.contains("if (key in old) {"),
        "installer config merge no longer overlays recognized old keys"
    );
    assert!(
        install.contains("print original"),
        "installer config merge no longer falls back to generated template keys"
    );
}

#[test]
fn nginx_map_and_bandwidth_log_match_rust_generators() {
    let install = include_str!("../scripts/install.sh");
    let placeholder = between(
        install,
        "write_file /etc/nginx/r3panel/generated/tenants.map 0644 root:root <<'__R3PANEL_EOF__'",
        "__R3PANEL_EOF__",
    );
    let placeholder_vars: BTreeSet<String> = placeholder
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("map ")
                .and_then(|rest| rest.split_whitespace().nth(1))
                .map(str::to_string)
        })
        .collect();

    let config = crate::config::Config::default();
    let rows = vec![crate::map::MapRow {
        host: "shop.example.com".to_string(),
        uid: 30_000,
        username: "shop".to_string(),
        kind: "php".to_string(),
        web_path: "public_html".to_string(),
        socket: "/run/php/php8.2-fpm-shop.sock".to_string(),
        proxy: String::new(),
        spa: false,
        php_value: String::new(),
        rate: 0,
        https_redirect: false,
    }];
    let rendered = crate::map::render(&rows, &[], &[], &config);
    let rendered_vars: BTreeSet<String> = rendered
        .lines()
        .filter_map(|line| {
            line.strip_prefix("map ")
                .and_then(|rest| rest.split_whitespace().nth(1))
                .map(str::to_string)
        })
        .collect();
    assert_eq!(
        placeholder_vars, rendered_vars,
        "nginx placeholder map drifted from map::render"
    );
    for variable in &rendered_vars {
        assert!(
            install.matches(variable.as_str()).count() >= 2,
            "nginx map variable {variable} is not referenced by installed configs"
        );
    }

    // Bandwidth log format fields and parser expectations must stay aligned.
    for field in [
        r#""ts":$msec"#,
        r#""host":"$host""#,
        r#""uri":"$request_uri""#,
        r#""status":$status"#,
        r#""bytes":$bytes_sent"#,
    ] {
        assert!(
            install.contains(field),
            "nginx bandwidth log format missing {field}"
        );
    }
    let sample =
        r#"{"ts":1767225600.5,"host":"shop.example.com","uri":"/","status":200,"bytes":42}"#;
    let entry = crate::bandwidth::parse_log_line(sample).unwrap();
    assert_eq!(entry.bytes, 42);
    assert_eq!(entry.host, "shop.example.com");
    assert_eq!(
        crate::bandwidth::period_for_timestamp(entry.timestamp),
        "2026-01"
    );
}

#[test]
fn web_openapi_snapshot_matches_generated_document() {
    let snapshot = include_str!("../web/openapi.json");
    assert_eq!(
        snapshot,
        openapi_json(),
        "web/openapi.json is stale; run `cd web && PATH=\"$HOME/.cargo/bin:$PATH\" npm run update:api`"
    );
}

#[test]
fn web_build_is_wired_into_the_static_installer() {
    let install = include_str!("../scripts/install.sh");
    for needle in [
        "--web-dir",
        "/usr/share/r3panel/web",
        "/etc/nginx/r3panel/security-headers.conf",
        "Content-Security-Policy",
        "Cache-Control \"no-store\"",
        "public, max-age=31536000, immutable",
        "try_files $uri $uri/ /index.html;",
        "location ^~ /.well-known/acme-challenge/",
        "root /var/lib/r3panel-acme-www;",
        "r3panel-acme-deploy",
        "$SCRIPT_DIR/adminer-wrapper.php",
        "/usr/share/r3panel/index.php",
        "/usr/share/r3panel/adminer.js",
        "/usr/share/r3panel/adminer.css",
        "ADMINER_THEME_REPO=padidnet/adminer-r3panel-theme",
        "ADMINER_THEME_BRANCH=main",
        "https://raw.githubusercontent.com/${ADMINER_THEME_REPO}/${ADMINER_THEME_BRANCH}",
    ] {
        assert!(
            install.contains(needle),
            "WebUI installer marker missing: {needle}"
        );
    }
}

#[test]
fn adminer_theme_is_self_hosted_and_wired() {
    let install = include_str!("../scripts/install.sh");
    let update = include_str!("../scripts/update.sh");
    let wrapper = include_str!("../scripts/adminer-wrapper.php");
    let release = include_str!("../.github/workflows/release.yml");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !root.join("scripts/adminer.js").exists()
            && !root.join("scripts/adminer.css").exists()
            && !root.join("web/src/adminer").exists()
            && !root.join("web/adminer.vite.config.ts").exists(),
        "r3panel must consume the isolated external theme, not embed its source/build"
    );
    for needle in [
        "ADMINER_THEME_REPO=padidnet/adminer-r3panel-theme",
        "ADMINER_THEME_BRANCH=main",
        "https://raw.githubusercontent.com/${ADMINER_THEME_REPO}/${ADMINER_THEME_BRANCH}",
        "download \"$ADMINER_THEME_BASE_URL/adminer.js\"",
        "download \"$ADMINER_THEME_BASE_URL/adminer.css\"",
        "downloaded Adminer theme JS is invalid",
        "downloaded Adminer theme CSS is invalid",
    ] {
        assert!(
            install.contains(needle),
            "Adminer theme installer latest-main download marker missing: {needle}"
        );
    }
    assert!(
        !install.contains("ADMINER_THEME_COMMIT") && !install.contains("ADMINER_THEME_JS_SHA"),
        "r3panel tracks the theme's latest validated main, not a pinned commit"
    );
    for needle in [
        "prepare_adminer_theme",
        "ADMINER_THEME_REPO=padidnet/adminer-r3panel-theme",
        "ADMINER_THEME_BRANCH=main",
        "https://raw.githubusercontent.com/${ADMINER_THEME_REPO}/${ADMINER_THEME_BRANCH}",
        "downloaded Adminer theme JS is invalid",
        "downloaded Adminer theme CSS is invalid",
    ] {
        assert!(
            update.contains(needle),
            "Adminer theme updater latest-main download marker missing: {needle}"
        );
    }
    assert!(
        !update.contains("ADMINER_THEME_COMMIT") && !update.contains("ADMINER_THEME_JS_SHA"),
        "updater must not pin the theme; main artifacts are validated by CI"
    );
    for needle in ["adminer.js?v=", "application/javascript", "script_src"] {
        assert!(
            wrapper.contains(needle),
            "r3panel Adminer wrapper marker missing: {needle}"
        );
    }
    assert!(
        wrapper.contains(
            "window.AdminerThemeConfig = { showDonationNote: false, showCreateDatabase: false, showLogout: false }"
        ),
        "r3panel Adminer wrapper must opt out of generic theme donation, database-creation, and logout actions"
    );
    for forbidden in [
        "r3panel_adminer_theme_config",
        "brand",
        "tokens",
        "darkTokens",
    ] {
        assert!(
            !wrapper.contains(forbidden),
            "r3panel wrapper must not apply a project-specific branding/token patch: {forbidden}"
        );
    }
    assert!(release.contains("scripts/adminer-wrapper.php"));
    assert!(!release.contains("scripts/adminer.js"));
    assert!(!release.contains("scripts/adminer.css"));
}

#[test]
fn adminer_wrapper_blocks_panel_managed_actions_server_side() {
    let wrapper = include_str!("../scripts/adminer-wrapper.php");
    let install = include_str!("../scripts/install.sh");
    for needle in [
        "r3panel: this Adminer action is disabled",
        "['privileges', 'processlist', 'variables', 'status', 'user']",
        "['kill', 'grant', 'revoke']",
        "!empty($_POST['drop']) && (!isset($_GET['db']) || isset($_GET['database']))",
        "isset($_GET['database']) && !isset($_GET['db'])",
        "$_COOKIE['adminer_engine'] = 'InnoDB'",
        "function head($dark = null)",
        "script_src('adminer.js?v=",
        "require __DIR__ . '/adminer.php'",
        "r3panel_adminer_autologin",
        "$_GET['limit'] = '100'",
        "application/javascript",
        "http_response_code(403)",
    ] {
        assert!(
            wrapper.contains(needle),
            "Adminer wrapper guard marker missing: {needle}"
        );
    }
    assert!(
        !wrapper.contains("prepareModel")
            && !wrapper.contains("softNavigate")
            && !wrapper.contains("at-adminer"),
        "Adminer wrapper must stay thin; theme JS belongs in the external bundle"
    );
    assert!(
        wrapper.len() < 8 * 1024,
        "Adminer wrapper unexpectedly contains embedded theme JavaScript or branding config"
    );
    for needle in [
        "adminer-wrapper.php",
        "adminer.js",
        "adminer.css",
        "/usr/share/r3panel/index.php",
        "/usr/share/r3panel/adminer.js",
        "/usr/share/r3panel/adminer.css",
    ] {
        assert!(
            install.contains(needle),
            "Adminer installer marker missing: {needle}"
        );
    }
}

#[test]
fn upstream_adminer_and_dufs_track_latest_verified_releases() {
    let install = include_str!("../scripts/install.sh");
    let update = include_str!("../scripts/update.sh");
    for (name, script) in [("installer", install), ("updater", update)] {
        for needle in [
            "https://api.github.com/repos/sigoden/dufs/releases/latest",
            "https://api.github.com/repos/vrana/adminer/releases/latest",
            "release_asset_digest",
            "\\\"digest\\\":\\\"sha256:",
            "/usr/bin/dufs",
            "adminer.php",
        ] {
            assert!(
                script.contains(needle),
                "{name} missing latest upstream dependency marker: {needle}"
            );
        }
        for forbidden in [
            "DUFS_VERSION=0.",
            "ADMINER_VERSION=6.",
            "ce483970a327d069b1e07e979b1e5fe201f5ba831a6f133b16edb8e404fc8ee3",
            "c715c44b195f6133ca0f47e6fdc8d6015ec64b7fd9ac8e1c578ca23a92206aa4",
            "faf1c961ad47c5d636b14956b6279e1278453517cd5d3c274d21d522b495800a",
        ] {
            assert!(
                !script.contains(forbidden),
                "{name} still pins an older upstream dependency: {forbidden}"
            );
        }
    }
}

#[test]
fn update_script_is_wired_for_signed_safe_updates() {
    let install = include_str!("../scripts/install.sh");
    let update = include_str!("../scripts/update.sh");
    let uninstall = include_str!("../scripts/uninstall.sh");
    let key = include_str!("../scripts/release-key.pub.pem");
    let helper = include_str!("bin/r3panel-helper/main.rs");
    let cli_update = include_str!("bin/r3panel/update.rs");
    for needle in [
        "\"$SCRIPT_DIR/release-key.pub.pem\"",
        "/usr/local/sbin/r3panel-update",
        "/etc/r3panel/release-key.pub.pem",
        "data_dir|/var/backups/r3panel",
        "record file /etc/r3panel/release-key.pub.pem",
        "ensure_dir /var/backups/r3panel 0700 root:root dir",
        "d /var/backups/r3panel 0700 root root -",
        "SystemCallFilter=@system-service @mount",
        "ProtectSystem=no",
    ] {
        assert!(
            install.contains(needle),
            "updater installer marker missing: {needle}"
        );
    }
    for needle in [
        "openssl pkeyutl -verify -pubin",
        "sha256sum",
        "flock -n 9",
        "BACKUP_ROOT=/var/backups/r3panel/updates",
        "systemctl stop r3panel-queue.path r3panel-helper.timer",
        "systemctl stop r3panel.service",
        "systemctl stop r3panel-helper.service",
        "systemctl start r3panel.service",
        "/v1/health",
        "preflight_migration",
        "restore_backup",
        "refusing downgrade",
        "--rollback",
        "--helper-job",
        "FROM_HELPER=1",
        "record_job_result",
        "update record",
        "\"$HELPER_PATH\" --config \"$CONFIG_PATH\" drain",
        "pending helper queue could not be drained",
        "--check-latest",
        "update progress",
        "record_stage",
        "record_log",
        "--percent",
        "--message",
    ] {
        assert!(
            update.contains(needle),
            "safe updater marker missing: {needle}"
        );
    }
    for needle in [
        "claim_update_job",
        "update.helper.start",
        "UPDATE_BIN",
        "/usr/local/sbin/r3panel-update",
        "\"drain\" => reconcile",
        "record_orphaned_update_failure",
        "claim_update_check",
        "run_update_check",
        "--check-latest",
        "update.check.start",
    ] {
        assert!(
            helper.contains(needle),
            "helper update job marker missing: {needle}"
        );
    }
    for needle in [
        "control::request_update",
        "control::record_update_result",
        "present::update_job",
        "update status",
        "update check",
        "update info",
        "update progress",
        "--percent",
        "--message",
        "present::update_status",
    ] {
        assert!(
            cli_update.contains(needle),
            "CLI update marker missing: {needle}"
        );
    }
    for forbidden in [
        "systemctl reload nginx",
        "systemctl restart nginx",
        "systemctl restart php",
        "systemctl reload php",
        "systemctl restart mariadb",
        "systemctl restart cron",
        "systemctl restart ssh",
        "systemctl restart sshd",
        "r3panel-dufs@",
        "r3panel-files@",
    ] {
        assert!(
            !update.contains(forbidden),
            "safe updater must not touch hosted-site services: {forbidden}"
        );
    }
    assert!(key.starts_with("-----BEGIN PUBLIC KEY-----"));
    assert!(key.trim_end().ends_with("-----END PUBLIC KEY-----"));
    assert!(uninstall.contains("update backups"));
}

#[test]
fn release_workflow_signs_release_checksums_with_pinned_key() {
    let release = include_str!("../.github/workflows/release.yml");
    for needle in [
        "scripts/update.sh",
        "scripts/acme-deploy.sh",
        "scripts/adminer-wrapper.php",
        "scripts/release-key.pub.pem",
        "SHA256SUMS.sig",
        "secrets.R3PANEL_RELEASE_SIGNING_KEY",
        "openssl pkeyutl -sign",
        "openssl pkeyutl -verify -pubin",
        "R3PANEL_RELEASE_SIGNING_KEY",
    ] {
        assert!(
            release.contains(needle),
            "release workflow signing marker missing: {needle}"
        );
    }
}

#[test]
fn schema_version_matches_openapi_version() {
    let root = std::env::temp_dir().join(format!("r3panel-parity-schema-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut store = crate::store::Store::open(&root.join("state.db")).unwrap();
    let version = store.migrate().unwrap();
    drop(store);
    let document: Value = serde_json::from_str(openapi_json()).unwrap();
    assert_eq!(
        document["x-r3panel-schema-version"],
        json!(version),
        "OpenAPI schema version drifted from Store schema"
    );
    let _ = std::fs::remove_dir_all(&root);
}
