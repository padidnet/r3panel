//! JSON control API over a unix socket.
//!
//! The server is single-threaded and speaks only `AF_UNIX`. nginx terminates
//! HTTP and proxies `/v1/` to the socket. Authentication is an argon2id
//! password plus a hashed session cookie; mutations require the session's CSRF
//! token. Every tenant access passes one authorization check.

use std::net::{IpAddr, Ipv6Addr};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use crate::accounts::User;
use crate::auth;
use crate::config::Config;
use crate::http::{Request, Response};
use crate::modes::{normalize_file, DATABASE_MODE};
use crate::present;
use crate::{control, domains, hosting, store, token, tokens};

mod adminer;
mod app_handlers;
mod backup_handlers;
mod bandwidth_handlers;
mod files;
mod metrics;
mod notification_handlers;
mod openapi;
mod package_handlers;
mod php_handlers;
mod routes;
mod system_handlers;
mod token_handlers;
mod totp_handlers;
mod update_handlers;
mod user_handlers;
mod users;

/// Result of checking a panel password with login throttles applied.
enum PasswordOutcome {
    Valid(Box<User>),
    Invalid,
    Blocked,
}

/// Generated OpenAPI document derived from the API route table.
pub fn openapi_json() -> &'static str {
    openapi::document()
}

const AUDIT_RETENTION: i64 = crate::store::AUDIT_RETENTION_SECONDS;
const IDEMPOTENCY_RETENTION: i64 = 24 * 60 * 60;
use crate::system::{LOGIN_ATTEMPTS, LOGIN_IP_ATTEMPTS, LOGIN_WINDOW};
const COOKIE_MAX_AGE: i64 = auth::ABSOLUTE_SECONDS;

/// Access policy for one matched route (used when authenticating API tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RouteAccess {
    Public,
    SessionOnly,
    Scope(tokens::Scope),
}

/// Which saved-account session cookie the current browser request selected.
enum AccountSelection {
    Absent,
    Invalid,
    Name(String),
}

/// Result of probing the browser's multi-account session cookie jar.
enum CookieCandidates {
    None,
    Authorized(User),
    Unauthorized(User),
}

/// An authenticated request.
struct Auth {
    user: User,
    csrf: Vec<u8>,
    token_hash: Vec<u8>,
    api_token: Option<store::ApiToken>,
    session_cookie: Option<String>,
}

/// API failure with a client-safe shape.
struct ApiError {
    status: u16,
    code: &'static str,
    message: String,
    challenge: bool,
}

impl ApiError {
    fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            challenge: false,
        }
    }

    fn bad(message: impl Into<String>) -> Self {
        Self::new(400, "invalid_request", message)
    }

    fn forbidden(message: impl Into<String>) -> Self {
        Self::new(403, "forbidden", message)
    }

    fn unauthenticated() -> Self {
        Self::new(401, "unauthenticated", "login required")
    }

    fn unauthenticated_basic() -> Self {
        let mut error = Self::unauthenticated();
        error.challenge = true;
        error
    }

    fn not_found() -> Self {
        Self::new(404, "not_found", "not found")
    }

    fn internal(error: impl std::fmt::Display) -> Self {
        eprintln!("r3panel api: {error}");
        Self::new(500, "internal", "internal error")
    }

    fn response(&self) -> Response {
        let response = Response::error(self.status, self.code, &self.message);
        if self.challenge {
            response.challenge()
        } else {
            response
        }
    }
}

/// The API process state.
pub struct App {
    config: Config,
    store: store::Store,
    dummy_hash: String,
    access: RouteAccess,
    api_metrics: crate::metrics::ApiMetrics,
}

impl App {
    /// Open configuration and state, applying migrations and pruning old rows.
    pub fn open(config_path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let config = Config::load(config_path)?;
        let database = config.state_dir.join("state.db");
        if !database.is_file() {
            return Err(format!("database {} missing (run init)", database.display()).into());
        }
        normalize_file(&database, DATABASE_MODE)?;
        let mut store = store::Store::open(&database)?;
        store.migrate()?;
        let now = now();
        store.prune_sessions(now)?;
        store.prune_audit(now - AUDIT_RETENTION)?;
        store.prune_notifications_read(now - AUDIT_RETENTION)?;
        store.prune_idempotency(now - IDEMPOTENCY_RETENTION)?;
        store.prune_login_throttle(now - LOGIN_WINDOW)?;
        let dummy = token::random_hex(32)?;
        let dummy_hash = auth::hash_password(&dummy).map_err(|error| format!("api: {error}"))?;
        Ok(Self {
            config,
            store,
            dummy_hash,
            access: RouteAccess::Public,
            api_metrics: crate::metrics::ApiMetrics::default(),
        })
    }

    /// Handle one request.
    pub fn handle(&mut self, request: Request) -> Response {
        let route = routes::match_route(&request.method, &request.path)
            .map(|(route, _)| route.path)
            .unwrap_or("unmatched");
        let response = match self.route(&request) {
            Ok(response) => response,
            Err(error) => error.response(),
        };
        self.api_metrics
            .record(&request.method, route, response.status);
        response
    }

    fn route(&mut self, request: &Request) -> Result<Response, ApiError> {
        let Some((route, params)) = routes::match_route(&request.method, &request.path) else {
            return Err(ApiError::not_found());
        };
        self.access = required_access(route.handler, request);
        match route.handler {
            routes::Handler::Health => Ok(Response::json(200, json!({ "ok": true }))),
            routes::Handler::Openapi => Ok(Response {
                status: 200,
                body: openapi_json().to_string(),
                content_type: None,
                set_cookie: None,
                www_authenticate: None,
            }),
            routes::Handler::Branding => self.branding(),
            routes::Handler::Login => self.login(request),
            routes::Handler::Logout => self.logout(request),
            routes::Handler::Me => self.me(request),
            routes::Handler::ChangePassword => self.change_password(request),
            routes::Handler::GetTotpStatus => self.get_totp_status(request),
            routes::Handler::SetupTotp => self.setup_totp(request),
            routes::Handler::EnableTotp => self.enable_totp(request),
            routes::Handler::DisableTotp => self.disable_totp(request),
            routes::Handler::ListNotifications => self.list_notifications(request),
            routes::Handler::MarkNotificationsRead => self.mark_notifications_read(request),
            routes::Handler::ListApiTokens => self.list_api_tokens(request),
            routes::Handler::CreateApiToken => self.create_api_token(request),
            routes::Handler::RevokeApiToken => self.revoke_api_token(request, params[0]),
            routes::Handler::AdminerAuthorize => self.adminer_authorize(request),
            routes::Handler::FilesAuthorize => self.files_authorize(request),
            routes::Handler::RequestFileOperation => {
                self.request_file_operation(request, params[0])
            }
            routes::Handler::Metrics => self.metrics(request),
            routes::Handler::MetricsPrometheus => self.metrics_prometheus(),
            routes::Handler::Status => self.status(request),
            routes::Handler::Audit => self.audit(request, None),
            routes::Handler::AuditLimit => self.audit(request, Some(params[0])),
            routes::Handler::Jobs => self.jobs(request),
            routes::Handler::UpdateStatus => self.update_status(request),
            routes::Handler::CheckUpdate => self.check_update(request),
            routes::Handler::RequestUpdate => self.request_update(request),
            routes::Handler::ListPackages => self.list_packages(request),
            routes::Handler::AddPackage => self.add_package(request),
            routes::Handler::GetPackage => self.get_package(request, params[0]),
            routes::Handler::UpdatePackage => self.update_package(request, params[0]),
            routes::Handler::RemovePackage => self.remove_package(request, params[0]),
            routes::Handler::ListUsers => self.list_users(request),
            routes::Handler::CreateUser => self.create_user(request),
            routes::Handler::GetUser => self.get_user(request, params[0]),
            routes::Handler::UpdateUser => self.update_user(request, params[0]),
            routes::Handler::RequestUserRename => self.request_user_rename(request, params[0]),
            routes::Handler::GetUserRename => self.get_user_rename(request, params[0]),
            routes::Handler::UserAction => self.user_action(request, params[0]),
            routes::Handler::SetUserPackage => self.set_user_package(request, params[0]),
            routes::Handler::GetUserLimits => self.get_user_limits(request, params[0]),
            routes::Handler::GetUserBandwidth => self.get_user_bandwidth(request, params[0]),
            routes::Handler::GetUserUsage => self.get_user_usage(request, params[0]),
            routes::Handler::UpdateUserLimits => self.update_user_limits(request, params[0]),
            routes::Handler::ListUserKeys => self.list_user_keys(request, params[0]),
            routes::Handler::AddUserKey => self.add_user_key(request, params[0]),
            routes::Handler::RemoveUserKey => self.remove_user_key(request, params[0], params[1]),
            routes::Handler::ListUserDatabases => self.list_user_databases(request, params[0]),
            routes::Handler::AddUserDatabase => self.add_user_database(request, params[0]),
            routes::Handler::UpdateUserDatabase => {
                self.update_user_database(request, params[0], params[1])
            }
            routes::Handler::RemoveUserDatabase => {
                self.remove_user_database(request, params[0], params[1])
            }
            routes::Handler::GetUserDatabasePassword => {
                self.get_user_database_password(request, params[0], params[1])
            }
            routes::Handler::RotateUserDatabasePassword => {
                self.rotate_user_database_password(request, params[0], params[1])
            }
            routes::Handler::ListDatabaseBackups => {
                self.list_database_backups(request, params[0], params[1])
            }
            routes::Handler::AddDatabaseBackup => {
                self.add_database_backup(request, params[0], params[1])
            }
            routes::Handler::RemoveDatabaseBackup => {
                self.remove_database_backup(request, params[0], params[1], params[2])
            }
            routes::Handler::ListUserBackups => self.list_user_backups(request, params[0]),
            routes::Handler::CreateUserBackup => self.create_user_backup(request, params[0]),
            routes::Handler::RestoreUserBackup => self.restore_user_backup(request, params[0]),
            routes::Handler::ListCronJobs => self.list_cron_jobs(request, params[0]),
            routes::Handler::AddCronJob => self.add_cron_job(request, params[0]),
            routes::Handler::UpdateCronJob => self.update_cron_job(request, params[0], params[1]),
            routes::Handler::RemoveCronJob => self.remove_cron_job(request, params[0], params[1]),
            routes::Handler::ListUserDomains => self.list_user_domains(request, params[0]),
            routes::Handler::CreateUserDomain => self.create_user_domain(request, params[0]),
            routes::Handler::GetUserDomain => self.get_user_domain(request, params[0], params[1]),
            routes::Handler::UpdateUserDomain => {
                self.update_user_domain(request, params[0], params[1])
            }
            routes::Handler::VerifyUserDomain => {
                self.verify_user_domain(request, params[0], params[1])
            }
            routes::Handler::SetUserDomainCustomTls => {
                self.set_user_domain_custom_tls(request, params[0], params[1])
            }
            routes::Handler::DeleteUserDomain => {
                self.delete_user_domain(request, params[0], params[1])
            }
            routes::Handler::PhpVersions => self.php_versions(),
            routes::Handler::PhpRuntime => self.php_runtime(request),
            routes::Handler::PhpReload => self.php_reload(request),
            routes::Handler::ListUserApps => self.list_user_apps(request, params[0]),
            routes::Handler::CreateApp => self.create_user_app(request, params[0]),
            routes::Handler::GetUserApp => self.get_user_app(request, params[0], params[1]),
            routes::Handler::UpdateApp => self.update_user_app(request, params[0], params[1]),
            routes::Handler::DeleteApp => self.delete_user_app(request, params[0], params[1]),
            routes::Handler::AppAction => self.user_app_action(request, params[0], params[1]),
            routes::Handler::GetUserAppLogs => {
                self.get_user_app_logs(request, params[0], params[1])
            }
            routes::Handler::GetUserAppDiagnostics => {
                self.get_user_app_diagnostics(request, params[0], params[1])
            }
            routes::Handler::ListUserDomainRoutes => {
                self.list_user_domain_routes(request, params[0], params[1])
            }
            routes::Handler::AddUserDomainRoute => {
                self.add_user_domain_route(request, params[0], params[1])
            }
            routes::Handler::DeleteUserDomainRoute => {
                self.delete_user_domain_route(request, params[0], params[1], params[2])
            }
        }
    }

    fn login(&mut self, request: &Request) -> Result<Response, ApiError> {
        let body = object(request)?;
        only(&body, &["username", "password", "totp_code"])?;
        let username = field_str(&body, "username")?;
        let password = field_str(&body, "password")?;
        let totp_code = match body.get("totp_code") {
            None | Some(Value::Null) => None,
            Some(value) => Some(field_str_value(value, "totp_code")?.to_string()),
        };
        let key = login_key(username)?;
        let ip = client_ip(request);
        let now = now();
        let user = match self.attempt_password(&key, password, &ip, now)? {
            PasswordOutcome::Blocked => {
                return Err(ApiError::new(
                    429,
                    "rate_limited",
                    "too many login attempts; try again later",
                ));
            }
            PasswordOutcome::Invalid => {
                return Err(ApiError::new(
                    401,
                    "invalid_credentials",
                    "invalid username or password",
                ));
            }
            PasswordOutcome::Valid(user) => *user,
        };
        if control::totp_status(&self.store, user.id)
            .map_err(map_control)?
            .enabled
        {
            let Some(code) = totp_code.filter(|code| !code.trim().is_empty()) else {
                return Err(ApiError::new(
                    401,
                    "totp_required",
                    "one-time code required",
                ));
            };
            if !control::verify_totp(&mut self.store, &self.config, user.id, &code, now)
                .map_err(map_control)?
            {
                self.store
                    .login_failed(&key, now, LOGIN_WINDOW)
                    .map_err(ApiError::internal)?;
                self.store
                    .login_ip_failed(&ip, now, LOGIN_WINDOW)
                    .map_err(ApiError::internal)?;
                return Err(ApiError::new(
                    401,
                    "invalid_credentials",
                    "invalid username, password or one-time code",
                ));
            }
        }

        let existing_primary = match cookie(request, auth::SESSION_COOKIE) {
            Some(existing) => self.session_user_if_valid(existing)?,
            None => None,
        };
        let token = auth::new_token().map_err(ApiError::internal)?;
        let csrf = auth::new_csrf().map_err(ApiError::internal)?;
        let token_hash = auth::token_hash(&token);
        self.store
            .create_session(
                user.id,
                &token_hash,
                &csrf,
                now,
                now + auth::IDLE_SECONDS,
                now + auth::ABSOLUTE_SECONDS,
            )
            .map_err(ApiError::internal)?;
        self.store
            .audit(Some(user.id), None, "login", "", now)
            .map_err(ApiError::internal)?;
        let cookie = if existing_primary.is_some() {
            account_session_cookie(&user.username, &token)
        } else {
            session_cookie(&token)
        };
        Ok(Response::json(
            200,
            json!({ "user": present::user(&user), "csrf": auth::hex(&csrf) }),
        )
        .cookie(cookie))
    }

    fn attempt_password(
        &mut self,
        key: &str,
        password: &str,
        ip: &str,
        now: i64,
    ) -> Result<PasswordOutcome, ApiError> {
        let blocked = self
            .store
            .login_blocked(key, now, LOGIN_WINDOW, LOGIN_ATTEMPTS)
            .map_err(ApiError::internal)?
            || self
                .store
                .login_ip_blocked(ip, now, LOGIN_WINDOW, LOGIN_IP_ATTEMPTS)
                .map_err(ApiError::internal)?;
        if blocked {
            return Ok(PasswordOutcome::Blocked);
        }
        let found = self.store.user_by_name(key).map_err(ApiError::internal)?;
        let candidate = if password.len() <= auth::MAX_PASSWORD {
            password
        } else {
            ""
        };
        let valid = match &found {
            Some((user, hash)) => {
                auth::verify_password(hash, candidate)
                    && !user.disabled
                    && !matches!(user.state.as_str(), "suspended" | "deleting" | "deleted")
            }
            None => {
                let _ = auth::verify_password(&self.dummy_hash, candidate);
                false
            }
        };
        if valid {
            if let Some((user, _)) = found {
                self.store
                    .login_succeeded(key)
                    .map_err(ApiError::internal)?;
                return Ok(PasswordOutcome::Valid(Box::new(user)));
            }
        }
        self.store
            .login_failed(key, now, LOGIN_WINDOW)
            .map_err(ApiError::internal)?;
        self.store
            .login_ip_failed(ip, now, LOGIN_WINDOW)
            .map_err(ApiError::internal)?;
        Ok(PasswordOutcome::Invalid)
    }

    /// Authenticate an `auth_request` call with a session cookie, scoped API
    /// token (Bearer or Basic password) or HTTP Basic panel password.
    ///
    /// For browser navigations to `/adminer/<username>/` or `/files/<username>/`
    /// there is no per-tab selector header, so prefer a saved session cookie for
    /// that tenant, then the legacy primary session, then any other account
    /// cookie that is authorized to act on the tenant (for example a root
    /// account managing a user's files).
    fn authorize_request_user(
        &mut self,
        request: &Request,
        preferred_username: Option<&str>,
    ) -> Result<User, ApiError> {
        let mut fallback_cookie_user: Option<User> = None;
        if request.header("cookie").is_some() {
            match self.cookie_candidate_auth(request, preferred_username)? {
                CookieCandidates::Authorized(user) => return Ok(user),
                CookieCandidates::Unauthorized(user) => fallback_cookie_user = Some(user),
                CookieCandidates::None => {}
            }
        }
        if let Some(raw) = request_bearer_token(request) {
            return match self.authenticate_token(raw, None, now()) {
                Ok(auth) => Ok(auth.user),
                Err(error) if error.status == 401 => Err(ApiError::unauthenticated_basic()),
                Err(error) => Err(error),
            };
        }
        let Some(header) = request.header("authorization") else {
            if let Some(user) = fallback_cookie_user {
                return Ok(user);
            }
            return Err(ApiError::unauthenticated_basic());
        };
        let ip = client_ip(request);
        let now = now();
        let Some((username, password)) = auth::parse_basic(header) else {
            self.store
                .login_ip_failed(&ip, now, LOGIN_WINDOW)
                .map_err(ApiError::internal)?;
            return Err(ApiError::unauthenticated_basic());
        };
        let key = match login_key(&username) {
            Ok(key) => key,
            Err(_) => {
                self.store
                    .login_ip_failed(&ip, now, LOGIN_WINDOW)
                    .map_err(ApiError::internal)?;
                return Err(ApiError::unauthenticated_basic());
            }
        };
        if tokens::looks_like_token(&password) {
            let token_hash = tokens::hash(&password);
            if let Some(token) = self
                .store
                .api_token_by_hash(&token_hash)
                .map_err(ApiError::internal)?
            {
                return match self.finish_token_auth(token, Some(&key), now) {
                    Ok(auth) => Ok(auth.user),
                    Err(error) if error.status == 401 => Err(ApiError::unauthenticated_basic()),
                    Err(error) => Err(error),
                };
            }
        }
        match self
            .attempt_password(&key, &password, &ip, now)
            .map_err(|_| ApiError::unauthenticated_basic())?
        {
            PasswordOutcome::Valid(user) => {
                if control::totp_status(&self.store, user.id)
                    .map_err(ApiError::internal)?
                    .enabled
                {
                    Err(ApiError::unauthenticated_basic())
                } else {
                    Ok(*user)
                }
            }
            PasswordOutcome::Invalid | PasswordOutcome::Blocked => {
                Err(ApiError::unauthenticated_basic())
            }
        }
    }

    fn logout(&mut self, request: &Request) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let now = now();
        self.store
            .delete_session(&auth.token_hash)
            .map_err(ApiError::internal)?;
        self.store
            .audit(Some(auth.user.id), None, "logout", "", now)
            .map_err(ApiError::internal)?;
        let cookie_name = auth
            .session_cookie
            .as_deref()
            .unwrap_or(auth::SESSION_COOKIE);
        Ok(Response::json(200, json!({ "ok": true })).cookie(expired_cookie(cookie_name)))
    }

    fn me(&mut self, request: &Request) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        Ok(Response::json(
            200,
            json!({ "user": present::user(&auth.user), "csrf": auth::hex(&auth.csrf) }),
        ))
    }

    fn authenticate(&mut self, request: &Request) -> Result<Auth, ApiError> {
        if let Some(raw) = request_bearer_token(request) {
            return self.authenticate_token(raw, None, now());
        }
        if let Some(header) = request.header("authorization") {
            if let Some((username, password)) = auth::parse_basic(header) {
                if tokens::looks_like_token(&password) {
                    let token_hash = tokens::hash(&password);
                    if let Some(token) = self
                        .store
                        .api_token_by_hash(&token_hash)
                        .map_err(ApiError::internal)?
                    {
                        return self.finish_token_auth(token, Some(&username), now());
                    }
                }
            }
        }
        match account_selection(request) {
            AccountSelection::Invalid => Err(ApiError::unauthenticated()),
            AccountSelection::Absent => {
                let token =
                    cookie(request, auth::SESSION_COOKIE).ok_or_else(ApiError::unauthenticated)?;
                self.authenticate_session(auth::SESSION_COOKIE, token, None)
            }
            AccountSelection::Name(username) => {
                let mut candidates: Vec<(String, String)> = Vec::new();
                let account_cookie = account_cookie_name(&username);
                if let Some(token) = cookie(request, &account_cookie) {
                    candidates.push((account_cookie, token.to_string()));
                }
                if let Some(token) = cookie(request, auth::SESSION_COOKIE) {
                    candidates.push((auth::SESSION_COOKIE.to_string(), token.to_string()));
                }
                for (cookie_name, token) in candidates {
                    match self.authenticate_session(&cookie_name, &token, Some(&username)) {
                        Ok(auth) => return Ok(auth),
                        Err(error) if error.status == 401 => {}
                        Err(error) => return Err(error),
                    }
                }
                Err(ApiError::unauthenticated())
            }
        }
    }

    fn authenticate_session(
        &mut self,
        cookie_name: &str,
        token: &str,
        expected_username: Option<&str>,
    ) -> Result<Auth, ApiError> {
        if token.is_empty() || token.len() > 128 {
            return Err(ApiError::unauthenticated());
        }
        let token_hash = auth::token_hash(token);
        let now = now();
        let Some(session) = self
            .store
            .session(&token_hash)
            .map_err(ApiError::internal)?
        else {
            return Err(ApiError::unauthenticated());
        };
        if session.user.disabled
            || matches!(
                session.user.state.as_str(),
                "suspended" | "deleting" | "deleted"
            )
            || session.expires_at <= now
            || session.absolute_expires_at <= now
        {
            let _ = self.store.delete_session(&token_hash);
            return Err(ApiError::unauthenticated());
        }
        if expected_username.is_some_and(|expected| session.user.username != expected) {
            return Err(ApiError::unauthenticated());
        }
        let expires = (now + auth::IDLE_SECONDS).min(session.absolute_expires_at);
        self.store
            .touch_session(&token_hash, expires)
            .map_err(ApiError::internal)?;
        Ok(Auth {
            user: session.user,
            csrf: session.csrf,
            token_hash,
            api_token: None,
            session_cookie: Some(cookie_name.to_string()),
        })
    }

    fn session_user_if_valid(&self, token: &str) -> Result<Option<User>, ApiError> {
        if token.is_empty() || token.len() > 128 {
            return Ok(None);
        }
        let token_hash = auth::token_hash(token);
        let Some(session) = self
            .store
            .session(&token_hash)
            .map_err(ApiError::internal)?
        else {
            return Ok(None);
        };
        let now = now();
        if session.user.disabled
            || matches!(
                session.user.state.as_str(),
                "suspended" | "deleting" | "deleted"
            )
            || session.expires_at <= now
            || session.absolute_expires_at <= now
        {
            return Ok(None);
        }
        Ok(Some(session.user))
    }

    fn cookie_candidate_auth(
        &mut self,
        request: &Request,
        preferred_username: Option<&str>,
    ) -> Result<CookieCandidates, ApiError> {
        let pairs = cookies(request);
        let mut ordered: Vec<(String, String)> = Vec::new();
        if let Some(username) = preferred_username {
            let account_cookie = account_cookie_name(username);
            if let Some((_, token)) = pairs.iter().find(|(name, _)| *name == account_cookie) {
                ordered.push((account_cookie, (*token).to_string()));
            }
        }
        if let Some(token) = cookie(request, auth::SESSION_COOKIE) {
            ordered.push((auth::SESSION_COOKIE.to_string(), token.to_string()));
        }
        for (name, token) in &pairs {
            if name.starts_with(ACCOUNT_COOKIE_PREFIX)
                && !ordered.iter().any(|(seen, _)| seen == name)
            {
                ordered.push(((*name).to_string(), (*token).to_string()));
            }
        }
        let mut unauthorized: Option<User> = None;
        for (cookie_name, token) in ordered {
            match self.authenticate_session(&cookie_name, &token, None) {
                Ok(auth) => {
                    let authorized = match preferred_username {
                        None => true,
                        Some(username) => {
                            auth.user.role == "root"
                                || auth.user.username.eq_ignore_ascii_case(username)
                        }
                    };
                    if authorized {
                        return Ok(CookieCandidates::Authorized(auth.user));
                    }
                    if unauthorized.is_none() {
                        unauthorized = Some(auth.user);
                    }
                }
                Err(error) if error.status == 401 => {}
                Err(error) => return Err(error),
            }
        }
        Ok(match unauthorized {
            Some(user) => CookieCandidates::Unauthorized(user),
            None => CookieCandidates::None,
        })
    }

    fn authenticate_token(
        &mut self,
        raw: &str,
        expected_username: Option<&str>,
        now: i64,
    ) -> Result<Auth, ApiError> {
        if !tokens::looks_like_token(raw) {
            return Err(ApiError::unauthenticated());
        }
        let token_hash = tokens::hash(raw);
        let Some(token) = self
            .store
            .api_token_by_hash(&token_hash)
            .map_err(ApiError::internal)?
        else {
            return Err(ApiError::unauthenticated());
        };
        self.finish_token_auth(token, expected_username, now)
    }

    fn finish_token_auth(
        &mut self,
        token: store::ApiToken,
        expected_username: Option<&str>,
        now: i64,
    ) -> Result<Auth, ApiError> {
        if token.expires_at.is_some_and(|expires_at| expires_at <= now) {
            return Err(ApiError::unauthenticated());
        }
        let Some(user) = self.store.user(token.user_id).map_err(ApiError::internal)? else {
            return Err(ApiError::unauthenticated());
        };
        if user.disabled || matches!(user.state.as_str(), "suspended" | "deleted" | "deleting") {
            return Err(ApiError::unauthenticated());
        }
        if let Some(expected) = expected_username {
            if login_key(expected).ok().as_deref() != Some(user.username.as_str()) {
                return Err(ApiError::unauthenticated());
            }
        }
        match self.access {
            RouteAccess::Public => {}
            RouteAccess::SessionOnly => {
                return Err(ApiError::forbidden(
                    "session authentication is required for this endpoint",
                ));
            }
            RouteAccess::Scope(required) => {
                if !tokens::allows(&token.scopes, required) {
                    return Err(ApiError::forbidden(format!(
                        "API token is missing required scope `{required}`"
                    )));
                }
            }
        }
        self.store
            .touch_api_token(token.id, now)
            .map_err(ApiError::internal)?;
        Ok(Auth {
            user,
            csrf: Vec::new(),
            token_hash: Vec::new(),
            api_token: Some(token),
            session_cookie: None,
        })
    }

    fn user_target(&self, auth: &Auth, id: i64) -> Result<store::User, ApiError> {
        self.authorize_user_access(auth, id)?;
        self.store
            .user(id)
            .map_err(map_store)?
            .ok_or_else(ApiError::not_found)
    }

    fn authorize_user_access(&self, auth: &Auth, user_id: i64) -> Result<(), ApiError> {
        if auth.user.role == "root" || auth.user.id == user_id {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "user is not accessible to this account",
            ))
        }
    }

    fn authorize_own_or_root(&mut self, request: &Request, id: i64) -> Result<Auth, ApiError> {
        let auth = self.authenticate(request)?;
        self.authorize_user_access(&auth, id)?;
        Ok(auth)
    }

    fn authorize_target_user(&self, user: &User, target_id: i64) -> Result<(), ApiError> {
        if user.role == "root" || user.id == target_id {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "user is not accessible to this account",
            ))
        }
    }

    fn require_root(&self, auth: &Auth) -> Result<(), ApiError> {
        if auth.user.role == "root" {
            Ok(())
        } else {
            Err(ApiError::forbidden("root role required"))
        }
    }

    /// Socket path used by `r3panel serve`.
    pub fn socket_path(&self) -> std::path::PathBuf {
        self.config.run_dir.join("api.sock")
    }
}

/// Extract the token from an `Authorization: Bearer ...` header.
fn request_bearer_token(request: &Request) -> Option<&str> {
    let header = request.header("authorization")?;
    let (scheme, rest) = header.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    Some(rest.trim())
}

/// Required capability/authentication policy for one route.
fn required_access(handler: routes::Handler, request: &Request) -> RouteAccess {
    use routes::Handler::*;
    use tokens::Scope::*;
    match handler {
        Health | Openapi | Branding | Login | MetricsPrometheus | PhpVersions => {
            RouteAccess::Public
        }
        Logout | ChangePassword | GetTotpStatus | SetupTotp | EnableTotp | DisableTotp
        | ListApiTokens | CreateApiToken | RevokeApiToken => RouteAccess::SessionOnly,
        Me
        | GetUser
        | GetUserLimits
        | GetUserBandwidth
        | GetUserUsage
        | ListUserKeys
        | ListUserDatabases
        | ListDatabaseBackups
        | ListCronJobs
        | ListUserDomains
        | GetUserDomain
        | ListUserApps
        | GetUserApp
        | GetUserAppLogs
        | GetUserAppDiagnostics
        | ListUserDomainRoutes
        | ListUserBackups
        | ListNotifications => RouteAccess::Scope(AccountRead),
        UserAction
        | AddUserKey
        | RemoveUserKey
        | AddUserDatabase
        | UpdateUserDatabase
        | RemoveUserDatabase
        | GetUserDatabasePassword
        | RotateUserDatabasePassword
        | AddDatabaseBackup
        | RemoveDatabaseBackup
        | AddCronJob
        | UpdateCronJob
        | RemoveCronJob
        | CreateUserDomain
        | UpdateUserDomain
        | VerifyUserDomain
        | SetUserDomainCustomTls
        | DeleteUserDomain
        | CreateApp
        | UpdateApp
        | DeleteApp
        | AppAction
        | AddUserDomainRoute
        | DeleteUserDomainRoute
        | CreateUserBackup
        | RestoreUserBackup
        | MarkNotificationsRead
        | AdminerAuthorize => RouteAccess::Scope(AccountWrite),
        RequestFileOperation => RouteAccess::Scope(FilesWrite),
        FilesAuthorize => {
            let method = request
                .header("x-original-method")
                .unwrap_or("")
                .trim()
                .to_ascii_uppercase();
            if matches!(method.as_str(), "GET" | "HEAD" | "OPTIONS" | "PROPFIND") {
                RouteAccess::Scope(FilesRead)
            } else {
                RouteAccess::Scope(FilesWrite)
            }
        }
        Metrics | Status | Audit | AuditLimit | Jobs | UpdateStatus | ListPackages | GetPackage
        | ListUsers | GetUserRename | PhpRuntime => RouteAccess::Scope(AdminRead),
        CreateUser | UpdateUser | RequestUserRename | AddPackage | UpdatePackage
        | RemovePackage | SetUserPackage | UpdateUserLimits | CheckUpdate | RequestUpdate
        | PhpReload => RouteAccess::Scope(AdminWrite),
    }
}

/// Normalize and bound a login name before it becomes a throttle subject.
fn login_key(username: &str) -> Result<String, ApiError> {
    let key = username.trim().to_ascii_lowercase();
    if key.is_empty() || key.len() > 128 || key.bytes().any(|byte| byte < 0x20 || byte == 0x7f) {
        return Err(ApiError::bad(
            "username must be 1-128 printable non-control characters",
        ));
    }
    Ok(key)
}

const ACCOUNT_COOKIE_PREFIX: &str = "__Host-r3panel-a-";

fn account_cookie_name(username: &str) -> String {
    format!("{ACCOUNT_COOKIE_PREFIX}{username}")
}

fn account_selection(request: &Request) -> AccountSelection {
    let Some(raw) = request.header("x-r3panel-account") else {
        return AccountSelection::Absent;
    };
    match auth::validate_username(raw) {
        Ok(username) => AccountSelection::Name(username),
        Err(_) => AccountSelection::Invalid,
    }
}

fn session_cookie_named(name: &str, token: &str) -> String {
    format!("{name}={token}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={COOKIE_MAX_AGE}")
}

fn session_cookie(token: &str) -> String {
    session_cookie_named(auth::SESSION_COOKIE, token)
}

fn account_session_cookie(username: &str, token: &str) -> String {
    session_cookie_named(&account_cookie_name(username), token)
}

fn expired_cookie(name: &str) -> String {
    format!("{name}=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0")
}

fn cookies(request: &Request) -> Vec<(&str, &str)> {
    request
        .header("cookie")
        .map(|header| {
            header
                .split(';')
                .filter_map(|part| {
                    let (key, value) = part.trim().split_once('=')?;
                    Some((key.trim(), value.trim()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn cookie<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    cookies(request)
        .into_iter()
        .find_map(|(key, value)| (key == name).then_some(value))
}

fn client_ip(request: &Request) -> String {
    match request
        .header("x-real-ip")
        .and_then(|value| value.parse::<IpAddr>().ok())
    {
        Some(IpAddr::V4(ip)) => ip.to_string(),
        Some(IpAddr::V6(ip)) => match ip.to_ipv4_mapped() {
            Some(ipv4) => ipv4.to_string(),
            None => {
                let network = u128::from(ip) & (u128::MAX << 64);
                format!("{}/64", Ipv6Addr::from(network))
            }
        },
        None => "local".to_string(),
    }
}

fn require_csrf(auth: &Auth, request: &Request) -> Result<(), ApiError> {
    if auth.api_token.is_some() {
        return Ok(());
    }
    let value = request
        .header("x-csrf-token")
        .ok_or_else(|| ApiError::new(403, "csrf", "missing CSRF token"))?;
    let bytes =
        auth::decode_hex(value).ok_or_else(|| ApiError::new(403, "csrf", "invalid CSRF token"))?;
    if auth::constant_time_eq(&bytes, &auth.csrf) {
        Ok(())
    } else {
        Err(ApiError::new(403, "csrf", "invalid CSRF token"))
    }
}

fn idempotency_key(request: &Request) -> Result<&str, ApiError> {
    let key = request
        .header("idempotency-key")
        .ok_or_else(|| ApiError::bad("Idempotency-Key header is required"))?;
    if key.is_empty() || key.len() > 128 || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(ApiError::bad(
            "Idempotency-Key must be 1-128 printable ASCII characters",
        ));
    }
    Ok(key)
}

fn object(request: &Request) -> Result<Map<String, Value>, ApiError> {
    let content_type = request.header("content-type").unwrap_or("");
    let json_type = content_type
        .split(';')
        .next()
        .map(str::trim)
        .is_some_and(|value| value.eq_ignore_ascii_case("application/json"));
    if !json_type {
        return Err(ApiError::new(
            415,
            "unsupported_media_type",
            "Content-Type must be application/json",
        ));
    }
    let value: Value =
        serde_json::from_slice(&request.body).map_err(|_| ApiError::bad("malformed JSON body"))?;
    value
        .as_object()
        .cloned()
        .ok_or_else(|| ApiError::bad("body must be a JSON object"))
}

fn only(object: &Map<String, Value>, allowed: &[&str]) -> Result<(), ApiError> {
    if let Some(key) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(ApiError::bad(format!("unknown field `{key}`")));
    }
    Ok(())
}

fn field_str<'a>(object: &'a Map<String, Value>, name: &str) -> Result<&'a str, ApiError> {
    object
        .get(name)
        .ok_or_else(|| ApiError::bad(format!("missing `{name}`")))
        .and_then(|value| field_str_value(value, name))
}

fn field_str_value<'a>(value: &'a Value, name: &str) -> Result<&'a str, ApiError> {
    value
        .as_str()
        .ok_or_else(|| ApiError::bad(format!("`{name}` must be a string")))
}

fn field_u64_value(value: &Value, name: &str) -> Result<u64, ApiError> {
    value
        .as_u64()
        .ok_or_else(|| ApiError::bad(format!("`{name}` must be a non-negative integer")))
}

fn parse_user_id(value: &str) -> Result<i64, ApiError> {
    let id = value.parse::<i64>().map_err(|_| ApiError::not_found())?;
    hosting::validate_id(id).map_err(|_| ApiError::not_found())?;
    Ok(id)
}

fn parse_domain(value: &str) -> Result<String, ApiError> {
    domains::normalize(value).map_err(|_| ApiError::not_found())
}

fn map_system(error: crate::system::SystemError) -> ApiError {
    ApiError::internal(error)
}

fn map_control(error: control::ControlError) -> ApiError {
    match error {
        control::ControlError::Hosting(error) => ApiError::bad(error.to_string()),
        control::ControlError::Domain(error) => ApiError::bad(error.to_string()),
        control::ControlError::Backup(error) => ApiError::bad(error.to_string()),
        control::ControlError::Database(error) => ApiError::bad(error.to_string()),
        control::ControlError::Key(error) => ApiError::bad(error.to_string()),
        control::ControlError::Cron(error) => ApiError::bad(error.to_string()),
        control::ControlError::Quota(error) => ApiError::bad(error.to_string()),
        control::ControlError::Store(error) => map_store(error),
        control::ControlError::Accounts(error) => users::map_account(error),
        control::ControlError::Io(error) => ApiError::internal(error),
        control::ControlError::Secret(error) => ApiError::internal(error),
        control::ControlError::RenameConflict(message) => ApiError::new(409, "conflict", message),
        control::ControlError::RenameInvalid(message) => ApiError::bad(message),
        control::ControlError::UpdateConflict(message) => ApiError::new(409, "conflict", message),
        control::ControlError::UpdateInvalid(message) => ApiError::bad(message),
        control::ControlError::InvalidPassword(message) => ApiError::bad(message),
        control::ControlError::InvalidRole(message) => ApiError::bad(message),
        control::ControlError::Crypto(error) => ApiError::internal(error),
        control::ControlError::OsPassword(error) => ApiError::internal(error),
        control::ControlError::Package(error) => ApiError::bad(error.to_string()),
        control::ControlError::MissingPackage(_) => ApiError::not_found(),
        control::ControlError::PackageLimit(message) => ApiError::new(409, "conflict", message),
        control::ControlError::MissingSecret(_) => ApiError::internal("database secret is missing"),
        control::ControlError::DatabasePasswordDisabled(_) => {
            ApiError::new(409, "conflict", "database password user is not enabled")
        }
        control::ControlError::MissingUser(_)
        | control::ControlError::MissingDomain(_)
        | control::ControlError::MissingKey(_)
        | control::ControlError::MissingDatabase(_)
        | control::ControlError::MissingBackup(_)
        | control::ControlError::MissingCron(_) => ApiError::not_found(),
        control::ControlError::Token(error) => match error {
            crate::tokens::TokenError::Limit => ApiError::new(409, "conflict", error.to_string()),
            other => ApiError::bad(other.to_string()),
        },
        control::ControlError::App(error) => ApiError::bad(error.to_string()),
        control::ControlError::Php(error) => ApiError::bad(error.to_string()),
        control::ControlError::Totp(message) => ApiError::bad(message),
        control::ControlError::Feature(message) => ApiError::new(403, "forbidden", message),
        control::ControlError::File(message) => ApiError::bad(message),
        control::ControlError::PhpRuntime(message) => ApiError::bad(message),
        control::ControlError::AppInUse(_) => ApiError::new(
            409,
            "conflict",
            "app is still referenced by a domain or route",
        ),
        control::ControlError::MissingApp(_) | control::ControlError::MissingRoute(_) => {
            ApiError::not_found()
        }
        control::ControlError::MissingToken(_) => ApiError::not_found(),
    }
}

fn map_store(error: store::StoreError) -> ApiError {
    match error {
        store::StoreError::DuplicateUsername(_) => {
            ApiError::new(409, "conflict", "username already exists")
        }
        store::StoreError::DuplicateDomain(_) => {
            ApiError::new(409, "conflict", "domain is already bound")
        }
        store::StoreError::DuplicateDatabaseName(_) => {
            ApiError::new(409, "conflict", "database name already exists")
        }
        store::StoreError::DuplicateKeyName(_) => {
            ApiError::new(409, "conflict", "key name already exists")
        }
        store::StoreError::DuplicateKey(_) => {
            ApiError::new(409, "conflict", "key is already installed")
        }
        store::StoreError::DuplicatePackageName(_) => {
            ApiError::new(409, "conflict", "package name already exists")
        }
        store::StoreError::PackageInUse(_) => {
            ApiError::new(409, "conflict", "package is assigned to users")
        }
        store::StoreError::DuplicateTokenName(_) => {
            ApiError::new(409, "conflict", "API token name already exists")
        }
        store::StoreError::DuplicateAppName(_) => {
            ApiError::new(409, "conflict", "app name already exists")
        }
        store::StoreError::DuplicateDomainRoute(_) => ApiError::new(
            409,
            "conflict",
            "route prefix already exists on this domain",
        ),
        store::StoreError::MissingApp(_) => ApiError::not_found(),
        store::StoreError::BackupJobActive(_) => {
            ApiError::new(409, "conflict", "a backup or restore job is already active")
        }
        store::StoreError::AppDeployActive(_) => {
            ApiError::new(409, "conflict", "an app deployment is already active")
        }
        store::StoreError::RenamePending(_) => {
            ApiError::new(409, "conflict", "rename is already pending for this user")
        }
        store::StoreError::RenameConflict => {
            ApiError::new(409, "conflict", "rename conflicts with current state")
        }
        store::StoreError::NotFound(_) => ApiError::not_found(),
        other => ApiError::internal(other),
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "api/tests.rs"]
mod tests;
