//! Single route table used for both request dispatch and OpenAPI generation.
//!
//! Paths are matched segment by segment; `{name}` segments capture values in
//! left-to-right order. Handler implementations still perform all
//! authentication/authorization checks; the metadata here drives docs only.

/// Handler invoked for one route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Handler {
    Health,
    Openapi,
    Login,
    Logout,
    Me,
    ChangePassword,
    AdminerAuthorize,
    FilesAuthorize,
    Metrics,
    MetricsPrometheus,
    ListUsers,
    CreateUser,
    GetUser,
    UpdateUser,
    RequestUserRename,
    GetUserRename,
    UserAction,
    ListUserKeys,
    AddUserKey,
    RemoveUserKey,
    ListUserDatabases,
    AddUserDatabase,
    UpdateUserDatabase,
    RemoveUserDatabase,
    GetUserDatabasePassword,
    RotateUserDatabasePassword,
    ListDatabaseBackups,
    AddDatabaseBackup,
    RemoveDatabaseBackup,
    ListCronJobs,
    AddCronJob,
    UpdateCronJob,
    RemoveCronJob,
    ListUserDomains,
    CreateUserDomain,
    GetUserDomain,
    UpdateUserDomain,
    VerifyUserDomain,
    DeleteUserDomain,
}

/// Documentation-only authentication shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuthKind {
    /// No session required.
    Public,
    /// Cookie session.
    Session,
    /// Cookie session or HTTP Basic (auth_request endpoints).
    BasicOrSession,
}

/// JSON/OpenAPI schema reference or inline schema.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Schema {
    /// Reference to `#/components/schemas/<name>`.
    Ref(&'static str),
    /// Array of `#/components/schemas/<name>`.
    Array(&'static str),
    /// Inline JSON schema text.
    Inline(&'static str),
}

/// One HTTP route.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Route {
    pub method: &'static str,
    pub path: &'static str,
    pub handler: Handler,
    pub operation_id: &'static str,
    pub summary: &'static str,
    pub auth: AuthKind,
    pub csrf: bool,
    pub request: Option<Schema>,
    pub success_status: u16,
    pub success: Option<Schema>,
}

#[allow(clippy::too_many_arguments)]
const fn route(
    method: &'static str,
    path: &'static str,
    handler: Handler,
    operation_id: &'static str,
    summary: &'static str,
    auth: AuthKind,
    csrf: bool,
    request: Option<Schema>,
    success_status: u16,
    success: Option<Schema>,
) -> Route {
    Route {
        method,
        path,
        handler,
        operation_id,
        summary,
        auth,
        csrf,
        request,
        success_status,
        success,
    }
}

const OK_OBJECT: Schema = Schema::Inline(r##"{"type":"object"}"##);
const EMPTY_OBJECT: Schema = Schema::Inline(r##"{"type":"object","additionalProperties":false}"##);
const REMOVED_ID: Schema = Schema::Inline(
    r##"{"type":"object","required":["id","removed"],"properties":{"id":{"type":"integer"},"removed":{"type":"boolean"}}}"##,
);
const REMOVED_HOST: Schema = Schema::Inline(
    r##"{"type":"object","required":["host","removed"],"properties":{"host":{"type":"string"},"removed":{"type":"boolean"}}}"##,
);
const DELETED_DB: Schema = Schema::Inline(
    r##"{"type":"object","required":["id","deleting"],"properties":{"id":{"type":"integer"},"deleting":{"type":"boolean"}}}"##,
);
const ME_RESPONSE: Schema = Schema::Inline(
    r##"{"type":"object","required":["user","csrf"],"properties":{"user":{"$ref":"#/components/schemas/User"},"csrf":{"type":"string"}}}"##,
);
const DOMAIN_UPDATE: Schema = Schema::Inline(
    r##"{"type":"object","additionalProperties":false,"properties":{"web_path":{"type":"string"},"php":{"type":"string"}}}"##,
);
const TEXT_SCHEMA: Schema = Schema::Inline(r##"{"type":"string"}"##);

pub(crate) const ROUTES: &[Route] = &[
    route(
        "GET",
        "/v1/health",
        Handler::Health,
        "health",
        "Liveness probe",
        AuthKind::Public,
        false,
        None,
        200,
        Some(OK_OBJECT),
    ),
    route(
        "GET",
        "/v1/openapi.json",
        Handler::Openapi,
        "openapi",
        "This OpenAPI document",
        AuthKind::Public,
        false,
        None,
        200,
        Some(OK_OBJECT),
    ),
    route(
        "POST",
        "/v1/auth/login",
        Handler::Login,
        "login",
        "Start a panel session",
        AuthKind::Public,
        false,
        Some(Schema::Ref("LoginRequest")),
        200,
        Some(Schema::Ref("LoginResponse")),
    ),
    route(
        "POST",
        "/v1/auth/logout",
        Handler::Logout,
        "logout",
        "End the current session",
        AuthKind::Session,
        true,
        None,
        200,
        Some(Schema::Ref("Ok")),
    ),
    route(
        "GET",
        "/v1/auth/me",
        Handler::Me,
        "me",
        "Current user and CSRF token",
        AuthKind::Session,
        false,
        None,
        200,
        Some(ME_RESPONSE),
    ),
    route(
        "POST",
        "/v1/auth/password",
        Handler::ChangePassword,
        "changePassword",
        "Change own password",
        AuthKind::Session,
        true,
        Some(Schema::Ref("PasswordChange")),
        200,
        Some(Schema::Ref("PasswordChanged")),
    ),
    route(
        "GET",
        "/v1/adminer/authorize",
        Handler::AdminerAuthorize,
        "adminerAuthorize",
        "Internal Adminer auth_request",
        AuthKind::BasicOrSession,
        false,
        None,
        204,
        None,
    ),
    route(
        "GET",
        "/v1/files/authorize",
        Handler::FilesAuthorize,
        "filesAuthorize",
        "Internal file-access auth_request",
        AuthKind::BasicOrSession,
        false,
        None,
        204,
        None,
    ),
    route(
        "GET",
        "/v1/metrics",
        Handler::Metrics,
        "metrics",
        "Aggregate login throttle counters",
        AuthKind::Public,
        false,
        None,
        200,
        Some(Schema::Ref("ThrottleMetrics")),
    ),
    route(
        "GET",
        "/v1/metrics/prometheus",
        Handler::MetricsPrometheus,
        "metricsPrometheus",
        "Prometheus throttle counters",
        AuthKind::Public,
        false,
        None,
        200,
        Some(TEXT_SCHEMA),
    ),
    route(
        "GET",
        "/v1/users",
        Handler::ListUsers,
        "listUsers",
        "List hosting users (root)",
        AuthKind::Session,
        false,
        None,
        200,
        Some(Schema::Array("User")),
    ),
    route(
        "POST",
        "/v1/users",
        Handler::CreateUser,
        "createUser",
        "Create a hosting user (root)",
        AuthKind::Session,
        true,
        Some(Schema::Ref("CreateUser")),
        201,
        Some(Schema::Ref("User")),
    ),
    route(
        "GET",
        "/v1/users/{user_id}",
        Handler::GetUser,
        "getUser",
        "Get a hosting user (root or self)",
        AuthKind::Session,
        false,
        None,
        200,
        Some(Schema::Ref("User")),
    ),
    route(
        "PATCH",
        "/v1/users/{user_id}",
        Handler::UpdateUser,
        "updateUser",
        "Update password, role, disabled or display name (root)",
        AuthKind::Session,
        true,
        Some(Schema::Ref("UpdateUser")),
        200,
        Some(Schema::Ref("User")),
    ),
    route(
        "POST",
        "/v1/users/{user_id}/rename",
        Handler::RequestUserRename,
        "requestUserRename",
        "Queue an explicit admin-only rename maintenance job for a stopped user",
        AuthKind::Session,
        true,
        Some(Schema::Ref("RequestRename")),
        202,
        Some(Schema::Ref("RenameJob")),
    ),
    route(
        "GET",
        "/v1/users/{user_id}/rename",
        Handler::GetUserRename,
        "getUserRename",
        "Get the latest admin rename maintenance job for a user",
        AuthKind::Session,
        false,
        None,
        200,
        Some(Schema::Ref("RenameJob")),
    ),
    route(
        "POST",
        "/v1/users/{user_id}/actions",
        Handler::UserAction,
        "userAction",
        "Start, stop or delete a hosting user",
        AuthKind::Session,
        true,
        Some(Schema::Ref("UserAction")),
        200,
        Some(Schema::Ref("User")),
    ),
    route(
        "GET",
        "/v1/users/{user_id}/keys",
        Handler::ListUserKeys,
        "listUserKeys",
        "List user SSH keys",
        AuthKind::Session,
        false,
        None,
        200,
        Some(Schema::Array("UserKey")),
    ),
    route(
        "POST",
        "/v1/users/{user_id}/keys",
        Handler::AddUserKey,
        "addUserKey",
        "Install a user SSH key",
        AuthKind::Session,
        true,
        Some(Schema::Ref("CreateUserKey")),
        201,
        Some(Schema::Ref("UserKey")),
    ),
    route(
        "DELETE",
        "/v1/users/{user_id}/keys/{key_id}",
        Handler::RemoveUserKey,
        "removeUserKey",
        "Remove a user SSH key",
        AuthKind::Session,
        true,
        None,
        200,
        Some(REMOVED_ID),
    ),
    route(
        "GET",
        "/v1/users/{user_id}/databases",
        Handler::ListUserDatabases,
        "listUserDatabases",
        "List active user databases",
        AuthKind::Session,
        false,
        None,
        200,
        Some(Schema::Array("UserDatabase")),
    ),
    route(
        "POST",
        "/v1/users/{user_id}/databases",
        Handler::AddUserDatabase,
        "addUserDatabase",
        "Create a prefixed user database",
        AuthKind::Session,
        true,
        Some(Schema::Ref("CreateUserDatabase")),
        201,
        Some(Schema::Ref("UserDatabase")),
    ),
    route(
        "PATCH",
        "/v1/users/{user_id}/databases/{database_id}",
        Handler::UpdateUserDatabase,
        "updateUserDatabase",
        "Enable or disable the optional per-database password user",
        AuthKind::Session,
        true,
        Some(Schema::Ref("UpdateUserDatabase")),
        200,
        Some(Schema::Ref("UserDatabase")),
    ),
    route(
        "DELETE",
        "/v1/users/{user_id}/databases/{database_id}",
        Handler::RemoveUserDatabase,
        "removeUserDatabase",
        "Request helper deletion of a user database",
        AuthKind::Session,
        true,
        None,
        200,
        Some(DELETED_DB),
    ),
    route(
        "GET",
        "/v1/users/{user_id}/databases/{database_id}/password",
        Handler::GetUserDatabasePassword,
        "getUserDatabasePassword",
        "Reveal the generated password for an enabled database password user",
        AuthKind::Session,
        false,
        None,
        200,
        Some(Schema::Ref("DatabaseCredentials")),
    ),
    route(
        "POST",
        "/v1/users/{user_id}/databases/{database_id}/rotate",
        Handler::RotateUserDatabasePassword,
        "rotateUserDatabasePassword",
        "Rotate the database password and return the new credentials once",
        AuthKind::Session,
        true,
        Some(EMPTY_OBJECT),
        200,
        Some(Schema::Ref("DatabaseCredentials")),
    ),
    route(
        "GET",
        "/v1/users/{user_id}/databases/{database_id}/backups",
        Handler::ListDatabaseBackups,
        "listDatabaseBackups",
        "List recorded backup metadata for a user database",
        AuthKind::Session,
        false,
        None,
        200,
        Some(Schema::Array("DatabaseBackup")),
    ),
    route(
        "POST",
        "/v1/users/{user_id}/databases/{database_id}/backups",
        Handler::AddDatabaseBackup,
        "addDatabaseBackup",
        "Record backup metadata for a user database",
        AuthKind::Session,
        true,
        Some(Schema::Ref("CreateDatabaseBackup")),
        201,
        Some(Schema::Ref("DatabaseBackup")),
    ),
    route(
        "DELETE",
        "/v1/users/{user_id}/databases/{database_id}/backups/{backup_id}",
        Handler::RemoveDatabaseBackup,
        "removeDatabaseBackup",
        "Remove one backup metadata record",
        AuthKind::Session,
        true,
        None,
        200,
        Some(REMOVED_ID),
    ),
    route(
        "GET",
        "/v1/users/{user_id}/cron",
        Handler::ListCronJobs,
        "listCronJobs",
        "List user cron jobs",
        AuthKind::Session,
        false,
        None,
        200,
        Some(Schema::Array("CronJob")),
    ),
    route(
        "POST",
        "/v1/users/{user_id}/cron",
        Handler::AddCronJob,
        "addCronJob",
        "Add a user crontab entry",
        AuthKind::Session,
        true,
        Some(Schema::Ref("CreateCronJob")),
        201,
        Some(Schema::Ref("CronJob")),
    ),
    route(
        "PATCH",
        "/v1/users/{user_id}/cron/{job_id}",
        Handler::UpdateCronJob,
        "updateCronJob",
        "Update a user crontab entry",
        AuthKind::Session,
        true,
        Some(Schema::Ref("UpdateCronJob")),
        200,
        Some(Schema::Ref("CronJob")),
    ),
    route(
        "DELETE",
        "/v1/users/{user_id}/cron/{job_id}",
        Handler::RemoveCronJob,
        "removeCronJob",
        "Remove a user crontab entry",
        AuthKind::Session,
        true,
        None,
        200,
        Some(Schema::Ref("RemovedId")),
    ),
    route(
        "GET",
        "/v1/users/{user_id}/domains",
        Handler::ListUserDomains,
        "listUserDomains",
        "List user domains",
        AuthKind::Session,
        false,
        None,
        200,
        Some(Schema::Array("Domain")),
    ),
    route(
        "POST",
        "/v1/users/{user_id}/domains",
        Handler::CreateUserDomain,
        "createUserDomain",
        "Bind a hostname to the user's relative web path",
        AuthKind::Session,
        true,
        Some(Schema::Ref("CreateDomain")),
        201,
        Some(Schema::Ref("Domain")),
    ),
    route(
        "GET",
        "/v1/users/{user_id}/domains/{host}",
        Handler::GetUserDomain,
        "getUserDomain",
        "Get a user domain",
        AuthKind::Session,
        false,
        None,
        200,
        Some(Schema::Ref("Domain")),
    ),
    route(
        "DELETE",
        "/v1/users/{user_id}/domains/{host}",
        Handler::DeleteUserDomain,
        "deleteUserDomain",
        "Unbind a user domain",
        AuthKind::Session,
        true,
        None,
        200,
        Some(REMOVED_HOST),
    ),
    route(
        "PATCH",
        "/v1/users/{user_id}/domains/{host}",
        Handler::UpdateUserDomain,
        "updateUserDomain",
        "Update a domain's web path or PHP version",
        AuthKind::Session,
        true,
        Some(DOMAIN_UPDATE),
        200,
        Some(Schema::Ref("Domain")),
    ),
    route(
        "POST",
        "/v1/users/{user_id}/domains/{host}/verify",
        Handler::VerifyUserDomain,
        "verifyUserDomain",
        "Queue DNS verification for a user domain",
        AuthKind::Session,
        true,
        None,
        200,
        Some(Schema::Ref("Verify")),
    ),
];

/// Match a request method/path against the table, returning captured params.
pub(crate) fn match_route<'a>(
    method: &str,
    path: &'a str,
) -> Option<(&'static Route, Vec<&'a str>)> {
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    for route in ROUTES {
        if route.method != method {
            continue;
        }
        let pattern: Vec<&str> = route
            .path
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        if pattern.len() != segments.len() {
            continue;
        }
        let mut params = Vec::new();
        let mut matched = true;
        for (expected, actual) in pattern.iter().zip(&segments) {
            if expected.starts_with('{') && expected.ends_with('}') {
                params.push(*actual);
            } else if expected != actual {
                matched = false;
                break;
            }
        }
        if matched {
            return Some((route, params));
        }
    }
    None
}
