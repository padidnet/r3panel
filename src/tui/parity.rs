//! Measures (and enforces) CLI/TUI parameter parity against the local API.
//!
//! The source of truth is the generated local OpenAPI document. Every local
//! operator mutation operation (`POST`/`PATCH`/`PUT`/`DELETE`, excluding the
//! session-auth endpoints that do not exist in the offline CLI/TUI model) has
//! its path and JSON body parameter names compared with the parameters the
//! CLI accepts and the parameters covered by TUI actions.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::api::openapi_json;
use crate::tui::actions::{self, ActionContext, ALL_ACTION_KINDS};
use crate::tui::model::Data;

struct ApiOperation {
    id: String,
    params: BTreeSet<String>,
}

fn schema_properties<'a>(spec: &'a Value, schema: &'a Value) -> Vec<String> {
    let resolved = match schema.get("$ref").and_then(Value::as_str) {
        Some(reference) => {
            let name = reference.rsplit('/').next().unwrap_or("");
            &spec["components"]["schemas"][name]
        }
        None => schema,
    };
    resolved["properties"]
        .as_object()
        .map(|properties| properties.keys().cloned().collect())
        .unwrap_or_default()
}

fn local_mutation_operations() -> Vec<ApiOperation> {
    let document: Value = serde_json::from_str(openapi_json()).unwrap();
    let mut operations = Vec::new();
    let paths = document["paths"].as_object().unwrap();
    for (path, item) in paths {
        if path.starts_with("/v1/auth/") {
            continue;
        }
        let path_params = path
            .split('/')
            .filter_map(|segment| {
                segment
                    .strip_prefix('{')
                    .and_then(|segment| segment.strip_suffix('}'))
                    .map(str::to_string)
            })
            .collect::<Vec<_>>();
        for method in ["post", "patch", "put", "delete"] {
            let Some(operation) = item.get(method) else {
                continue;
            };
            let id = operation["operationId"].as_str().unwrap().to_string();
            let mut params: BTreeSet<String> = path_params.iter().cloned().collect();
            if let Some(schema) = operation.pointer("/requestBody/content/application~1json/schema")
            {
                params.extend(schema_properties(&document, schema));
            }
            operations.push(ApiOperation { id, params });
        }
    }
    operations.sort_by(|left, right| left.id.cmp(&right.id));
    operations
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
        "deleteUserDomain" => DeleteDomain,
        "addPackage" => AddPackage,
        "updatePackage" => UpdatePackage,
        "removePackage" => RemovePackage,
        "setUserPackage" => SetUserPackage,
        "updateUserLimits" => UpdateUserLimits,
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
    DeleteDomain,
    AddPackage,
    UpdatePackage,
    RemovePackage,
    SetUserPackage,
    UpdateUserLimits,
}

impl Operation {
    fn params(self) -> &'static [&'static str] {
        use Operation::*;
        match self {
            CreateUser => &[
                "username",
                "display_name",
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
            ],
            UpdateUser => &["user_id", "password", "role", "disabled", "display_name"],
            RequestRename => &["user_id", "new_username", "confirm"],
            UserAction => &["user_id", "action", "confirm"],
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
            CreateDomain => &["user_id", "host", "web_path", "php"],
            UpdateDomain => &["user_id", "host", "web_path", "php"],
            // CLI resolves the owning user_id from the unique host target.
            VerifyDomain => &["user_id", "host"],
            DeleteDomain => &["user_id", "host"],
            AddPackage => &[
                "name",
                "quota_mb",
                "quota_inodes",
                "bandwidth_mb",
                "max_domains",
                "max_databases",
                "max_ssh_keys",
                "max_cron_jobs",
                "default_php",
            ],
            UpdatePackage => &[
                "package_id",
                "name",
                "quota_mb",
                "quota_inodes",
                "bandwidth_mb",
                "max_domains",
                "max_databases",
                "max_ssh_keys",
                "max_cron_jobs",
                "default_php",
            ],
            RemovePackage => &["package_id"],
            SetUserPackage => &["user_id", "package_id"],
            UpdateUserLimits => &[
                "user_id",
                "quota_mb",
                "quota_inodes",
                "bandwidth_mb",
                "max_domains",
                "max_databases",
                "max_ssh_keys",
                "max_cron_jobs",
                "php",
                "clear",
            ],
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
        if tui.is_empty() {
            missing_tui_operations.push(operation.id.clone());
        } else {
            tui_operations += 1;
        }
        for param in &operation.params {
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
            if !operation.params.contains(*param) {
                unexpected.push(format!("cli {}:{param}", operation.id));
            }
        }
        for param in &tui {
            if !operation.params.contains(param) {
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
