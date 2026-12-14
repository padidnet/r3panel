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
use crate::{domains, queue, quota, store, tenants, token};

mod metrics;
mod users;

/// Served OpenAPI document.
pub const OPENAPI: &str = include_str!("../openapi.json");

const AUDIT_RETENTION: i64 = 90 * 24 * 60 * 60;
const IDEMPOTENCY_RETENTION: i64 = 24 * 60 * 60;
const LOGIN_WINDOW: i64 = 15 * 60;
const LOGIN_ATTEMPTS: u32 = 10;
const LOGIN_IP_ATTEMPTS: u32 = 30;
const COOKIE_MAX_AGE: i64 = auth::ABSOLUTE_SECONDS;

/// An authenticated request.
struct Auth {
    user: User,
    csrf: Vec<u8>,
    token_hash: Vec<u8>,
}

/// API failure with a client-safe shape.
struct ApiError {
    status: u16,
    code: &'static str,
    message: String,
}

impl ApiError {
    fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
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

    fn not_found() -> Self {
        Self::new(404, "not_found", "not found")
    }

    fn internal(error: impl std::fmt::Display) -> Self {
        eprintln!("r3panel api: {error}");
        Self::new(500, "internal", "internal error")
    }

    fn response(&self) -> Response {
        Response::error(self.status, self.code, &self.message)
    }
}

/// The API process state.
pub struct App {
    config: Config,
    store: store::Store,
    dummy_hash: String,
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
        store.prune_idempotency(now - IDEMPOTENCY_RETENTION)?;
        store.prune_login_throttle(now - LOGIN_WINDOW)?;
        store.prune_login_ip(now - LOGIN_WINDOW)?;
        let dummy = token::random_hex(32)?;
        let dummy_hash = auth::hash_password(&dummy).map_err(|error| format!("api: {error}"))?;
        Ok(Self {
            config,
            store,
            dummy_hash,
        })
    }

    /// Handle one request.
    pub fn handle(&mut self, request: Request) -> Response {
        match self.route(&request) {
            Ok(response) => response,
            Err(error) => error.response(),
        }
    }

    fn route(&mut self, request: &Request) -> Result<Response, ApiError> {
        let segments: Vec<&str> = request
            .path
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        match (request.method.as_str(), segments.as_slice()) {
            ("GET", ["v1", "health"]) => Ok(Response::json(200, json!({ "ok": true }))),
            ("GET", ["v1", "openapi.json"]) => Ok(Response {
                status: 200,
                body: OPENAPI.to_string(),
                content_type: None,
                set_cookie: None,
            }),
            ("POST", ["v1", "auth", "login"]) => self.login(request),
            ("POST", ["v1", "auth", "logout"]) => self.logout(request),
            ("GET", ["v1", "auth", "me"]) => self.me(request),
            ("POST", ["v1", "auth", "password"]) => self.change_password(request),
            ("GET", ["v1", "metrics"]) => self.metrics(request),
            ("GET", ["v1", "metrics", "prometheus"]) => self.metrics_prometheus(),
            ("GET", ["v1", "users"]) => self.list_users(request),
            ("POST", ["v1", "users"]) => self.create_user(request),
            ("GET", ["v1", "users", username]) => self.get_user(request, username),
            ("PATCH", ["v1", "users", username]) => self.update_user(request, username),
            ("PUT", ["v1", "users", username, "tenants", id]) => {
                self.grant_tenant(request, username, id)
            }
            ("DELETE", ["v1", "users", username, "tenants", id]) => {
                self.revoke_tenant(request, username, id)
            }
            ("GET", ["v1", "tenants"]) => self.list_tenants(request),
            ("POST", ["v1", "tenants"]) => self.create_tenant(request),
            ("GET", ["v1", "tenants", id]) => self.get_tenant(request, id),
            ("PATCH", ["v1", "tenants", id]) => self.rename_tenant(request, id),
            ("POST", ["v1", "tenants", id, "actions"]) => self.tenant_action(request, id),
            ("GET", ["v1", "domains"]) => self.list_domains(request),
            ("POST", ["v1", "domains"]) => self.create_domain(request),
            ("GET", ["v1", "domains", host]) => self.get_domain(request, host),
            ("POST", ["v1", "domains", host, "verify"]) => self.verify_domain(request, host),
            ("DELETE", ["v1", "domains", host]) => self.delete_domain(request, host),
            _ => Err(ApiError::not_found()),
        }
    }

    fn login(&mut self, request: &Request) -> Result<Response, ApiError> {
        let body = object(request)?;
        only(&body, &["username", "password"])?;
        let username = field_str(&body, "username")?;
        let password = field_str(&body, "password")?;
        let key = username.trim().to_ascii_lowercase();
        let ip = client_ip(request);
        let now = now();
        let blocked = self
            .store
            .login_blocked(&key, now, LOGIN_WINDOW, LOGIN_ATTEMPTS)
            .map_err(ApiError::internal)?
            || self
                .store
                .login_ip_blocked(&ip, now, LOGIN_WINDOW, LOGIN_IP_ATTEMPTS)
                .map_err(ApiError::internal)?;
        if blocked {
            return Err(ApiError::new(
                429,
                "rate_limited",
                "too many login attempts; try again later",
            ));
        }

        let found = self.store.user_by_name(&key).map_err(ApiError::internal)?;
        let candidate = if password.len() <= auth::MAX_PASSWORD {
            password
        } else {
            ""
        };
        let valid = match &found {
            Some((user, hash)) => auth::verify_password(hash, candidate) && !user.disabled,
            None => {
                let _ = auth::verify_password(&self.dummy_hash, candidate);
                false
            }
        };
        let Some((user, _)) = found else {
            self.store
                .login_failed(&key, now, LOGIN_WINDOW)
                .map_err(ApiError::internal)?;
            self.store
                .login_ip_failed(&ip, now, LOGIN_WINDOW)
                .map_err(ApiError::internal)?;
            return Err(ApiError::new(
                401,
                "invalid_credentials",
                "invalid username or password",
            ));
        };
        if !valid {
            self.store
                .login_failed(&key, now, LOGIN_WINDOW)
                .map_err(ApiError::internal)?;
            self.store
                .login_ip_failed(&ip, now, LOGIN_WINDOW)
                .map_err(ApiError::internal)?;
            return Err(ApiError::new(
                401,
                "invalid_credentials",
                "invalid username or password",
            ));
        }
        self.store
            .login_succeeded(&key)
            .map_err(ApiError::internal)?;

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
        Ok(Response::json(
            200,
            json!({ "user": present::user(&user), "csrf": auth::hex(&csrf) }),
        )
        .cookie(session_cookie(&token)))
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
        Ok(Response::json(200, json!({ "ok": true })).cookie(expired_cookie()))
    }

    fn me(&mut self, request: &Request) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        Ok(Response::json(
            200,
            json!({ "user": present::user(&auth.user), "csrf": auth::hex(&auth.csrf) }),
        ))
    }

    fn authenticate(&mut self, request: &Request) -> Result<Auth, ApiError> {
        let token = cookie(request, auth::SESSION_COOKIE).ok_or_else(ApiError::unauthenticated)?;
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
        if session.user.disabled || session.expires_at <= now || session.absolute_expires_at <= now
        {
            let _ = self.store.delete_session(&token_hash);
            return Err(ApiError::unauthenticated());
        }
        let expires = (now + auth::IDLE_SECONDS).min(session.absolute_expires_at);
        self.store
            .touch_session(&token_hash, now, expires)
            .map_err(ApiError::internal)?;
        Ok(Auth {
            user: session.user,
            csrf: session.csrf,
            token_hash,
        })
    }

    fn list_tenants(&mut self, request: &Request) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        let tenants = self.visible_tenants(&auth)?;
        Ok(Response::json(
            200,
            json!(tenants.iter().map(present::tenant).collect::<Vec<_>>()),
        ))
    }

    fn get_tenant(&mut self, request: &Request, id: &str) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        let tenant = self.tenant(&auth, parse_tenant_id(id)?)?;
        Ok(Response::json(200, present::tenant(&tenant)))
    }

    fn create_tenant(&mut self, request: &Request) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let key = idempotency_key(request)?;
        if let Some((status, body)) = self
            .store
            .idempotent(auth.user.id, key)
            .map_err(ApiError::internal)?
        {
            return Ok(Response {
                status: u16::try_from(status).map_err(ApiError::internal)?,
                body,
                content_type: None,
                set_cookie: None,
            });
        }

        let body = object(request)?;
        only(&body, &["username", "php", "quota_mb"])?;
        self.store
            .prune_idempotency(now() - IDEMPOTENCY_RETENTION)
            .map_err(ApiError::internal)?;
        let username = field_str(&body, "username")?.to_string();
        tenants::validate_username(&username).map_err(|error| ApiError::bad(error.to_string()))?;
        let php = match body.get("php") {
            Some(value) => field_str_value(value, "php")?.to_string(),
            None => "8.2".to_string(),
        };
        tenants::validate_php(&php).map_err(|error| ApiError::bad(error.to_string()))?;
        let quota_mb = match body.get("quota_mb") {
            Some(value) => field_u64_value(value, "quota_mb")?,
            None => 0,
        };
        quota::validate(quota_mb).map_err(|error| ApiError::bad(error.to_string()))?;

        let now = now();
        let tenant = self
            .store
            .add_tenant(
                &store::NewTenant {
                    username,
                    php,
                    quota_mb,
                },
                now,
                self.config.id_base,
                &self.config.tenant_root,
            )
            .map_err(map_store)?;
        self.store
            .set_state(tenant.id, tenants::State::Starting, now)
            .map_err(map_store)?;
        queue::enqueue(&self.config.run_dir, tenant.id).map_err(ApiError::internal)?;
        let tenant = self
            .store
            .tenant(tenant.id)
            .map_err(map_store)?
            .ok_or_else(ApiError::not_found)?;
        self.store
            .audit(
                Some(auth.user.id),
                Some(tenant.id),
                "tenant.create",
                "",
                now,
            )
            .map_err(ApiError::internal)?;
        let response = Response::json(201, present::tenant(&tenant));
        self.store
            .remember_idempotent(auth.user.id, key, now, 201, &response.body)
            .map_err(ApiError::internal)?;
        Ok(response)
    }

    fn rename_tenant(&mut self, request: &Request, id: &str) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let id = parse_tenant_id(id)?;
        let body = object(request)?;
        only(&body, &["username"])?;
        let username = field_str(&body, "username")?;
        tenants::validate_username(username).map_err(|error| ApiError::bad(error.to_string()))?;
        let now = now();
        self.store.rename(id, username, now).map_err(map_store)?;
        let tenant = self
            .store
            .tenant(id)
            .map_err(map_store)?
            .ok_or_else(ApiError::not_found)?;
        self.store
            .audit(Some(auth.user.id), Some(id), "tenant.rename", username, now)
            .map_err(ApiError::internal)?;
        Ok(Response::json(200, present::tenant(&tenant)))
    }

    fn tenant_action(&mut self, request: &Request, id: &str) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let id = parse_tenant_id(id)?;
        let body = object(request)?;
        only(&body, &["action", "confirm"])?;
        let action = field_str(&body, "action")?;
        let state = match action {
            "start" => tenants::State::Starting,
            "stop" => tenants::State::Stopping,
            "delete" => {
                self.require_root(&auth)?;
                if body.get("confirm").and_then(Value::as_bool) != Some(true) {
                    return Err(ApiError::bad("delete requires `confirm: true`"));
                }
                tenants::State::Deleting
            }
            _ => return Err(ApiError::bad("action must be start, stop or delete")),
        };
        let tenant = self.tenant(&auth, id)?;
        if action == "delete" {
            self.store
                .remove_domains_for(tenant.id)
                .map_err(map_store)?;
        }
        let now = now();
        self.store
            .set_state(tenant.id, state, now)
            .map_err(map_store)?;
        queue::enqueue(&self.config.run_dir, tenant.id).map_err(ApiError::internal)?;
        let tenant = self
            .store
            .tenant(tenant.id)
            .map_err(map_store)?
            .ok_or_else(ApiError::not_found)?;
        self.store
            .audit(
                Some(auth.user.id),
                Some(tenant.id),
                "tenant.action",
                action,
                now,
            )
            .map_err(ApiError::internal)?;
        Ok(Response::json(200, present::tenant(&tenant)))
    }

    fn list_domains(&mut self, request: &Request) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        let domains = self.visible_domains(&auth)?;
        Ok(Response::json(
            200,
            json!(domains.iter().map(present::domain).collect::<Vec<_>>()),
        ))
    }

    fn get_domain(&mut self, request: &Request, host: &str) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        let domain = self.domain(&auth, &parse_domain(host)?)?;
        Ok(Response::json(200, present::domain(&domain)))
    }

    fn create_domain(&mut self, request: &Request) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let body = object(request)?;
        only(&body, &["tenant_id", "host"])?;
        let tenant_id = field_i64(&body, "tenant_id")?;
        let host = domains::normalize(field_str(&body, "host")?)
            .map_err(|error| ApiError::bad(error.to_string()))?;
        self.tenant(&auth, tenant_id)?;
        let token = token::random_hex(32).map_err(ApiError::internal)?;
        match self.store.add_domain(&host, tenant_id, &token) {
            Ok(()) => {}
            Err(store::StoreError::DuplicateDomain(_))
                if self.store.domain_owner(&host).map_err(map_store)? == Some(tenant_id) => {}
            Err(error) => return Err(map_store(error)),
        }
        queue::enqueue(&self.config.run_dir, tenant_id).map_err(ApiError::internal)?;
        let domain = self
            .store
            .domain(&host)
            .map_err(map_store)?
            .ok_or_else(ApiError::not_found)?;
        self.store
            .audit(
                Some(auth.user.id),
                Some(tenant_id),
                "domain.add",
                &host,
                now(),
            )
            .map_err(ApiError::internal)?;
        Ok(Response::json(201, present::domain(&domain)))
    }

    fn verify_domain(&mut self, request: &Request, host: &str) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let domain = self.domain(&auth, &parse_domain(host)?)?;
        queue::enqueue(&self.config.run_dir, domain.tenant_id).map_err(ApiError::internal)?;
        self.store
            .audit(
                Some(auth.user.id),
                Some(domain.tenant_id),
                "domain.verify",
                &domain.host,
                now(),
            )
            .map_err(ApiError::internal)?;
        Ok(Response::json(
            200,
            json!({ "host": domain.host, "tenant_id": domain.tenant_id, "queued": true }),
        ))
    }

    fn delete_domain(&mut self, request: &Request, host: &str) -> Result<Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let host = parse_domain(host)?;
        let domain = self.domain(&auth, &host)?;
        self.store.remove_domain(&domain.host).map_err(map_store)?;
        queue::enqueue(&self.config.run_dir, domain.tenant_id).map_err(ApiError::internal)?;
        self.store
            .audit(
                Some(auth.user.id),
                Some(domain.tenant_id),
                "domain.remove",
                &domain.host,
                now(),
            )
            .map_err(ApiError::internal)?;
        Ok(Response::json(
            200,
            json!({ "host": domain.host, "removed": true }),
        ))
    }

    fn tenant(&self, auth: &Auth, id: i64) -> Result<store::Tenant, ApiError> {
        self.authorize_tenant(auth, id)?;
        self.store
            .tenant(id)
            .map_err(map_store)?
            .ok_or_else(ApiError::not_found)
    }

    fn domain(&self, auth: &Auth, host: &str) -> Result<store::Domain, ApiError> {
        let domain = self
            .store
            .domain(host)
            .map_err(map_store)?
            .ok_or_else(ApiError::not_found)?;
        self.authorize_tenant(auth, domain.tenant_id)?;
        Ok(domain)
    }

    fn authorize_tenant(&self, auth: &Auth, tenant_id: i64) -> Result<(), ApiError> {
        if auth.user.role == "root" {
            return Ok(());
        }
        if self
            .store
            .can_access(auth.user.id, tenant_id)
            .map_err(ApiError::internal)?
        {
            Ok(())
        } else {
            Err(ApiError::forbidden("tenant is not assigned to this user"))
        }
    }

    fn require_root(&self, auth: &Auth) -> Result<(), ApiError> {
        if auth.user.role == "root" {
            Ok(())
        } else {
            Err(ApiError::forbidden("root role required"))
        }
    }

    fn visible_tenants(&self, auth: &Auth) -> Result<Vec<store::Tenant>, ApiError> {
        let all = self.store.tenants().map_err(map_store)?;
        if auth.user.role == "root" {
            return Ok(all);
        }
        let ids = self
            .store
            .tenant_ids(auth.user.id)
            .map_err(ApiError::internal)?;
        Ok(all
            .into_iter()
            .filter(|tenant| ids.contains(&tenant.id))
            .collect())
    }

    /// Socket path used by `r3panel serve`.
    pub fn socket_path(&self) -> std::path::PathBuf {
        self.config.run_dir.join("api.sock")
    }

    fn visible_domains(&self, auth: &Auth) -> Result<Vec<store::Domain>, ApiError> {
        let all = self.store.domains().map_err(map_store)?;
        if auth.user.role == "root" {
            return Ok(all);
        }
        let ids = self
            .store
            .tenant_ids(auth.user.id)
            .map_err(ApiError::internal)?;
        Ok(all
            .into_iter()
            .filter(|domain| ids.contains(&domain.tenant_id))
            .collect())
    }
}

fn session_cookie(token: &str) -> String {
    format!(
        "{}={token}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={COOKIE_MAX_AGE}",
        auth::SESSION_COOKIE
    )
}

fn expired_cookie() -> String {
    format!(
        "{}=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0",
        auth::SESSION_COOKIE
    )
}

fn cookie<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request.header("cookie")?.split(';').find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        (key == name).then_some(value)
    })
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

fn field_i64(object: &Map<String, Value>, name: &str) -> Result<i64, ApiError> {
    object
        .get(name)
        .and_then(Value::as_i64)
        .ok_or_else(|| ApiError::bad(format!("`{name}` must be an integer")))
}

fn parse_tenant_id(value: &str) -> Result<i64, ApiError> {
    let id = value.parse::<i64>().map_err(|_| ApiError::not_found())?;
    tenants::validate_id(id).map_err(|_| ApiError::not_found())?;
    Ok(id)
}

fn parse_domain(value: &str) -> Result<String, ApiError> {
    domains::normalize(value).map_err(|_| ApiError::not_found())
}

fn map_store(error: store::StoreError) -> ApiError {
    match error {
        store::StoreError::DuplicateUsername(_) => {
            ApiError::new(409, "conflict", "tenant username already exists")
        }
        store::StoreError::DuplicateDomain(_) => {
            ApiError::new(409, "conflict", "domain is already bound")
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
