use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

struct Fixture {
    app: App,
    root: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn fixture(name: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!("r3panel-api-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("state")).unwrap();
    fs::create_dir_all(root.join("homes")).unwrap();
    fs::create_dir_all(root.join("run")).unwrap();
    let config = root.join("r3panel.conf");
    fs::write(
        &config,
        format!(
            "state_dir = {}\nuser_root = {}\nrun_dir = {}\nnginx_map = {}\nquota_backend = none\n",
            root.join("state").display(),
            root.join("homes").display(),
            root.join("run").display(),
            root.join("map").display()
        ),
    )
    .unwrap();
    let database = root.join("state/state.db");
    let mut state = store::Store::open(&database).unwrap();
    state.migrate().unwrap();
    drop(state);
    Fixture {
        app: App::open(&config).unwrap(),
        root,
    }
}

fn add_user(app: &mut App, name: &str, password: &str, role: &str) -> store::User {
    let hash = auth::hash_password(password).unwrap();
    app.store
        .add_user(
            &store::NewUser {
                username: name.to_string(),
                display_name: String::new(),
                email: String::new(),
                role: role.to_string(),
                php: "8.2".to_string(),
                quota_mb: 0,
            },
            &hash,
            now(),
            30_000,
            &app.config.user_root,
        )
        .unwrap()
}

fn grant_overrides(app: &mut App, user: &store::User, overrides: crate::packages::UserOverrides) {
    app.store
        .set_user_limits(
            user.id,
            user.package_id,
            user.quota_mb,
            user.quota_inodes,
            &user.php,
            &overrides,
            now(),
        )
        .unwrap();
}

fn request(method: &str, path: &str, body: Option<&str>) -> Request {
    let mut headers = vec![("content-type".to_string(), "application/json".to_string())];
    if body.is_some_and(|value| !value.is_empty()) {
        headers.push((
            "content-length".to_string(),
            body.unwrap().len().to_string(),
        ));
    }
    Request {
        method: method.to_string(),
        path: path.to_string(),
        headers,
        body: body.unwrap_or("").as_bytes().to_vec(),
    }
}

fn authed(method: &str, path: &str, cookie: &str, csrf: &str, body: Option<&str>) -> Request {
    let mut request = request(method, path, body);
    request
        .headers
        .push(("cookie".to_string(), cookie.to_string()));
    request
        .headers
        .push(("x-csrf-token".to_string(), csrf.to_string()));
    request
}

fn login(app: &mut App, name: &str, password: &str) -> (String, String) {
    let body = json!({ "username": name, "password": password }).to_string();
    let response = app.handle(request("POST", "/v1/auth/login", Some(&body)));
    assert_eq!(response.status, 200, "{}", response.body);
    let body: Value = serde_json::from_str(&response.body).unwrap();
    let cookie = response
        .set_cookie
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    (cookie, body["csrf"].as_str().unwrap().to_string())
}

fn value(response: &Response) -> Value {
    serde_json::from_str(&response.body).unwrap()
}

fn basic_header(name: &str, password: &str) -> String {
    let mut encoded = crate::base64::encode_unpadded(format!("{name}:{password}").as_bytes());
    while encoded.len() % 4 != 0 {
        encoded.push('=');
    }
    format!("Basic {encoded}")
}

fn bearer(method: &str, path: &str, token: &str, body: Option<&str>) -> Request {
    let mut request = request(method, path, body);
    request
        .headers
        .push(("authorization".to_string(), format!("Bearer {token}")));
    request
}

fn basic(method: &str, path: &str, name: &str, password: &str, extra: &[(&str, &str)]) -> Request {
    let mut request = request(method, path, None);
    request
        .headers
        .push(("authorization".to_string(), basic_header(name, password)));
    for (key, value) in extra {
        request
            .headers
            .push(((*key).to_string(), (*value).to_string()));
    }
    request
}

fn create_token(
    app: &mut App,
    cookie: &str,
    csrf: &str,
    name: &str,
    scopes: &[&str],
    expires_at: Option<i64>,
) -> (i64, String) {
    let mut body = json!({ "name": name, "scopes": scopes });
    if let Some(expires_at) = expires_at {
        body["expires_at"] = json!(expires_at);
    }
    let response = app.handle(authed(
        "POST",
        "/v1/auth/tokens",
        cookie,
        csrf,
        Some(&body.to_string()),
    ));
    assert_eq!(response.status, 201, "{}", response.body);
    let body = value(&response);
    (
        body["id"].as_i64().unwrap(),
        body["token"].as_str().unwrap().to_string(),
    )
}

fn test_key_line(name: &str) -> String {
    format!(
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMQGMOBDD8CX7sPw+jpllYLxVjEUUYDt6JElenNBXORX {name}"
    )
}

#[test]
fn branding_is_public_and_uses_root_configuration() {
    let mut fixture = fixture("branding");
    let response = fixture.app.handle(request("GET", "/v1/branding", None));
    assert_eq!(response.status, 200, "{}", response.body);
    let body = value(&response);
    assert_eq!(body["title"], json!("r3panel"));
    assert_eq!(body["description"], json!("rock-style control panel"));
    assert_eq!(body["logo"], json!(crate::config::DEFAULT_BRAND_LOGO));

    fixture.app.config.brand_title = "Acme Hosting".to_string();
    fixture.app.config.brand_description = "Custom panel".to_string();
    fixture.app.config.brand_logo = "/assets/acme.svg".to_string();
    let response = fixture.app.handle(request("GET", "/v1/branding", None));
    assert_eq!(response.status, 200, "{}", response.body);
    let body = value(&response);
    assert_eq!(body["title"], json!("Acme Hosting"));
    assert_eq!(body["description"], json!("Custom panel"));
    assert_eq!(body["logo"], json!("/assets/acme.svg"));
}

#[test]
fn login_sessions_and_csrf() {
    let mut fixture = fixture("auth");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let app = &mut fixture.app;
    let wrong = app.handle(request(
        "POST",
        "/v1/auth/login",
        Some(r#"{"username":"admin","password":"wrong"}"#),
    ));
    assert_eq!(wrong.status, 401);
    let (cookie, csrf) = login(app, "admin", "correct horse battery");
    assert!(cookie.starts_with("__Host-r3panel="));
    let me = app.handle(authed("GET", "/v1/auth/me", &cookie, "", None));
    assert_eq!(me.status, 200);
    assert_eq!(value(&me)["user"]["role"], json!("root"));
    let no_csrf = app.handle(authed(
        "POST",
        "/v1/users",
        &cookie,
        "",
        Some(r#"{"username":"shop","password":"correct horse battery"}"#),
    ));
    assert_eq!(no_csrf.status, 403);
    assert_eq!(value(&no_csrf)["code"], json!("csrf"));
    let (_, logout_csrf) = (csrf.clone(), csrf);
    let logout = app.handle(authed(
        "POST",
        "/v1/auth/logout",
        &cookie,
        &logout_csrf,
        None,
    ));
    assert_eq!(logout.status, 200);
    let after = app.handle(authed("GET", "/v1/auth/me", &cookie, "", None));
    assert_eq!(after.status, 401);
}

#[test]
fn multi_account_sessions_use_separate_cookies_and_selector() {
    let mut fixture = fixture("multi-session");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (admin_cookie, _) = login(app, "admin", "correct horse battery");

    let alice_body = json!({
        "username": "alice",
        "password": "correct horse battery"
    })
    .to_string();
    let mut alice_login = request("POST", "/v1/auth/login", Some(&alice_body));
    alice_login
        .headers
        .push(("cookie".to_string(), admin_cookie.clone()));
    let alice_response = app.handle(alice_login);
    assert_eq!(alice_response.status, 200, "{}", alice_response.body);
    let alice_value: Value = serde_json::from_str(&alice_response.body).unwrap();
    let alice_csrf = alice_value["csrf"].as_str().unwrap().to_string();
    let alice_cookie = alice_response
        .set_cookie
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    assert!(alice_cookie.starts_with("__Host-r3panel-a-alice="));
    let jar = format!("{admin_cookie}; {alice_cookie}");

    let mut me_alice = authed("GET", "/v1/auth/me", &jar, "", None);
    me_alice
        .headers
        .push(("x-r3panel-account".to_string(), "alice".to_string()));
    let response = app.handle(me_alice);
    assert_eq!(response.status, 200, "{}", response.body);
    assert_eq!(value(&response)["user"]["username"], json!("alice"));

    let mut me_admin = authed("GET", "/v1/auth/me", &jar, "", None);
    me_admin
        .headers
        .push(("x-r3panel-account".to_string(), "admin".to_string()));
    let response = app.handle(me_admin);
    assert_eq!(response.status, 200, "{}", response.body);
    assert_eq!(value(&response)["user"]["role"], json!("root"));

    let mut unknown = authed("GET", "/v1/auth/me", &admin_cookie, "", None);
    unknown
        .headers
        .push(("x-r3panel-account".to_string(), "nobody".to_string()));
    assert_eq!(app.handle(unknown).status, 401);

    // Browser Adminer/Files navigation sends no selector header; auth_request
    // chooses the saved session matching the tenant in X-Original-URI.
    let mut files = request("GET", "/v1/files/authorize", None);
    files.headers.push(("cookie".to_string(), jar.clone()));
    files
        .headers
        .push(("x-original-uri".to_string(), "/files/alice/".to_string()));
    files
        .headers
        .push(("x-original-method".to_string(), "GET".to_string()));
    assert_eq!(app.handle(files).status, 204);

    let mut logout = authed("POST", "/v1/auth/logout", &jar, &alice_csrf, None);
    logout
        .headers
        .push(("x-r3panel-account".to_string(), "alice".to_string()));
    let response = app.handle(logout);
    assert_eq!(response.status, 200, "{}", response.body);
    let expired = response.set_cookie.unwrap();
    assert!(expired.starts_with("__Host-r3panel-a-alice=;"));
    assert!(expired.contains("Max-Age=0"));

    let mut alice_me = authed("GET", "/v1/auth/me", &jar, "", None);
    alice_me
        .headers
        .push(("x-r3panel-account".to_string(), "alice".to_string()));
    assert_eq!(app.handle(alice_me).status, 401);
    let mut admin_me = authed("GET", "/v1/auth/me", &jar, "", None);
    admin_me
        .headers
        .push(("x-r3panel-account".to_string(), "admin".to_string()));
    assert_eq!(app.handle(admin_me).status, 200);
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn user_provisioning_is_root_only_idempotent_and_self_scoped() {
    let mut fixture = fixture("users");
    let admin = add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");

    let mut create = authed(
        "POST",
        "/v1/users",
        &root_cookie,
        &root_csrf,
        Some(
            r#"{"username":"shop","display_name":"Shop Inc.","email":"Shop@Example.COM","password":"shop correct horse battery","quota_mb":512}"#,
        ),
    );
    create
        .headers
        .push(("idempotency-key".to_string(), "u1".to_string()));
    let created = app.handle(create.clone());
    assert_eq!(created.status, 201, "{}", created.body);
    let first = value(&created);
    let replay = app.handle(create);
    assert_eq!(replay.status, 201);
    assert_eq!(value(&replay), first);
    let user_id = first["id"].as_i64().unwrap();
    assert_eq!(first["state"], json!("starting"));
    assert_eq!(first["unix_user"], json!("shop"));
    assert_eq!(first["display_name"], json!("Shop Inc."));
    assert_eq!(first["email"], json!("shop@example.com"));
    let expected_root = fixture.root.join("homes/shop").display().to_string();
    assert_eq!(first["root"], json!(expected_root));
    assert!(first.get("password_hash").is_none());

    let mut duplicate_request = authed(
        "POST",
        "/v1/users",
        &root_cookie,
        &root_csrf,
        Some(r#"{"username":"shop","password":"shop correct horse battery"}"#),
    );
    duplicate_request
        .headers
        .push(("idempotency-key".to_string(), "u2".to_string()));
    let duplicate = app.handle(duplicate_request);
    assert_eq!(duplicate.status, 409);

    let users = app.handle(authed("GET", "/v1/users", &root_cookie, "", None));
    assert_eq!(value(&users).as_array().unwrap().len(), 3);
    assert_eq!(
        app.handle(authed("GET", "/v1/users", &alice_cookie, "", None))
            .status,
        403
    );
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{user_id}"),
            &alice_cookie,
            "",
            None,
        ))
        .status,
        403
    );
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{user_id}"),
            &root_cookie,
            "",
            None,
        ))
        .status,
        200
    );
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{}", alice.id),
            &alice_cookie,
            "",
            None,
        ))
        .status,
        200
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            "/v1/users",
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"username":"nope","password":"nope correct horse battery"}"#),
        ))
        .status,
        403
    );

    let stopped = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/actions", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"action":"stop"}"#),
    ));
    assert_eq!(stopped.status, 200, "{}", stopped.body);
    assert_eq!(value(&stopped)["state"], json!("stopping"));
    let cannot_delete = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/actions", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"action":"delete","confirm":true}"#),
    ));
    assert_eq!(cannot_delete.status, 403);
    let deleted = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/actions", user_id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"action":"delete","confirm":true}"#),
    ));
    assert_eq!(deleted.status, 200);
    assert_eq!(value(&deleted)["state"], json!("deleting"));

    let renamed = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{user_id}"),
        &root_cookie,
        &root_csrf,
        Some(r#"{"display_name":"Shop Team"}"#),
    ));
    assert_eq!(renamed.status, 200, "{}", renamed.body);
    assert_eq!(value(&renamed)["username"], json!("shop"));
    assert_eq!(value(&renamed)["display_name"], json!("Shop Team"));
    assert_eq!(value(&renamed)["root"], json!(expected_root));
    let email = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{user_id}"),
        &root_cookie,
        &root_csrf,
        Some(r#"{"email":"Shop@Example.ORG"}"#),
    ));
    assert_eq!(email.status, 200, "{}", email.body);
    assert_eq!(value(&email)["email"], json!("shop@example.org"));
    let bad_email = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{user_id}"),
        &root_cookie,
        &root_csrf,
        Some(r#"{"email":"not-an-email"}"#),
    ));
    assert_eq!(bad_email.status, 400);
    let cleared_email = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{user_id}"),
        &root_cookie,
        &root_csrf,
        Some(r#"{"email":""}"#),
    ));
    assert_eq!(cleared_email.status, 200, "{}", cleared_email.body);
    assert_eq!(value(&cleared_email)["email"], json!(""));
    let immutable = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{user_id}"),
        &root_cookie,
        &root_csrf,
        Some(r#"{"username":"other"}"#),
    ));
    assert_eq!(immutable.status, 400);
    let disabled = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{}", alice.id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"disabled":true}"#),
    ));
    assert_eq!(disabled.status, 200);
    assert_eq!(value(&disabled)["disabled"], json!(true));
    let last_root = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{}", admin.id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"role":"user"}"#),
    ));
    assert_eq!(last_root.status, 409);
}

#[test]
fn weak_password_creation_requires_explicit_flag_and_reserved_names_fail_early() {
    let mut fixture = fixture("weak-password");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");

    let weak = |body: &str, idempotency: &str| {
        let mut request = authed("POST", "/v1/users", &root_cookie, &root_csrf, Some(body));
        request
            .headers
            .push(("idempotency-key".to_string(), idempotency.to_string()));
        request
    };
    let rejected = app.handle(weak(
        r#"{"username":"weak","password":"short"}"#,
        "weak-default",
    ));
    assert_eq!(rejected.status, 400);
    assert_eq!(
        value(&rejected)["message"],
        json!("password must be at least 12 characters")
    );
    let empty_override = app.handle(weak(
        r#"{"username":"weak","password":"","allow_weak_password":true}"#,
        "weak-empty",
    ));
    assert_eq!(empty_override.status, 400);
    assert_eq!(
        value(&empty_override)["message"],
        json!("password must not be empty")
    );
    let created = app.handle(weak(
        r#"{"username":"weak","password":"short","allow_weak_password":true}"#,
        "weak-flag",
    ));
    assert_eq!(created.status, 201, "{}", created.body);
    assert_eq!(value(&created)["username"], json!("weak"));

    let reserved = app.handle(weak(
        r#"{"username":"root","password":"correct horse battery"}"#,
        "reserved",
    ));
    assert_eq!(reserved.status, 400);
    assert!(value(&reserved)["message"]
        .as_str()
        .unwrap()
        .contains("is reserved"));
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn domains_follow_user_scope_and_web_path() {
    let mut fixture = fixture("domains");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let bob = add_user(&mut fixture.app, "bob", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");
    let (bob_cookie, bob_csrf) = login(app, "bob", "correct horse battery");
    grant_overrides(
        app,
        &alice,
        crate::packages::UserOverrides {
            max_domains: Some(10),
            max_databases: Some(10),
            max_ssh_keys: Some(10),
            max_cron_jobs: Some(10),
            max_apps: Some(10),
            ..Default::default()
        },
    );

    let added = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/domains", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"host":"Shop.Example.COM","web_path":"sites/shop/public"}"#),
    ));
    assert_eq!(added.status, 201, "{}", added.body);
    let domain = value(&added);
    assert_eq!(domain["host"], json!("shop.example.com"));
    assert_eq!(domain["web_path"], json!("sites/shop/public"));
    assert_eq!(domain["php"], json!("8.2"));
    assert_eq!(domain["user_id"], json!(alice.id));

    let default_path = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/domains", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"host":"blog.example.com"}"#),
    ));
    assert_eq!(default_path.status, 201);
    assert_eq!(value(&default_path)["web_path"], json!("public_html"));
    assert_eq!(value(&default_path)["php"], json!("8.2"));
    let php_domain = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/domains", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"host":"php85.example.com","web_path":"sites/php85","php":"8.5"}"#),
    ));
    assert_eq!(php_domain.status, 201, "{}", php_domain.body);
    assert_eq!(value(&php_domain)["php"], json!("8.5"));
    let updated_domain = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{}/domains/php85.example.com", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"php":"8.2","web_path":"sites/moved"}"#),
    ));
    assert_eq!(updated_domain.status, 200, "{}", updated_domain.body);
    assert_eq!(value(&updated_domain)["php"], json!("8.2"));
    assert_eq!(value(&updated_domain)["web_path"], json!("sites/moved"));
    assert_eq!(
        app.handle(authed(
            "PATCH",
            &format!("/v1/users/{}/domains/php85.example.com", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"php":"9.9"}"#),
        ))
        .status,
        400
    );
    let tls_disabled = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{}/domains/php85.example.com", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"tls_mode":"on"}"#),
    ));
    assert_eq!(tls_disabled.status, 403, "{}", tls_disabled.body);
    app.config.acme_enabled = true;
    app.config.acme_email = "admin@example.com".to_string();
    let tls_enabled = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{}/domains/php85.example.com", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"tls_mode":"redirect"}"#),
    ));
    assert_eq!(tls_enabled.status, 200, "{}", tls_enabled.body);
    assert_eq!(value(&tls_enabled)["tls_mode"], json!("redirect"));
    assert_eq!(value(&tls_enabled)["tls_status"], json!("pending"));
    let tls_off = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{}/domains/php85.example.com", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"tls_mode":"off"}"#),
    ));
    assert_eq!(tls_off.status, 200, "{}", tls_off.body);
    assert_eq!(value(&tls_off)["tls_status"], json!("disabled"));
    let wildcard = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/domains", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"host":"*.example.com","tls_mode":"on"}"#),
    ));
    assert_eq!(wildcard.status, 403, "{}", wildcard.body);
    assert_eq!(
        app.handle(authed(
            "DELETE",
            &format!("/v1/users/{}/domains/php85.example.com", alice.id),
            &alice_cookie,
            &alice_csrf,
            None,
        ))
        .status,
        200
    );

    let bad_path = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/domains", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"host":"bad.example.com","web_path":"../etc"}"#),
    ));
    assert_eq!(bad_path.status, 400);
    let duplicate = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/domains", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"host":"shop.example.com"}"#),
    ));
    assert_eq!(duplicate.status, 409);
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/domains", bob.id),
            &bob_cookie,
            &bob_csrf,
            Some(r#"{"host":"shop.example.com","web_path":"public_html"}"#),
        ))
        .status,
        409
    );

    let list = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/domains", alice.id),
        &alice_cookie,
        "",
        None,
    ));
    assert_eq!(list.status, 200);
    assert_eq!(value(&list).as_array().unwrap().len(), 2);
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{}/domains", alice.id),
            &bob_cookie,
            "",
            None,
        ))
        .status,
        403
    );
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{}/domains/shop.example.com", alice.id),
            &root_cookie,
            "",
            None,
        ))
        .status,
        200
    );
    let verify = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/domains/shop.example.com/verify", alice.id),
        &alice_cookie,
        &alice_csrf,
        None,
    ));
    assert_eq!(verify.status, 200);
    assert_eq!(value(&verify)["queued"], json!(true));

    let removed = app.handle(authed(
        "DELETE",
        &format!("/v1/users/{}/domains/shop.example.com", alice.id),
        &alice_cookie,
        &alice_csrf,
        None,
    ));
    assert_eq!(removed.status, 200);
    assert!(!app
        .handle(authed(
            "GET",
            &format!("/v1/users/{}/domains", alice.id),
            &alice_cookie,
            "",
            None,
        ))
        .body
        .contains("shop.example.com"));
    // Root can create for another user and use a custom web path.
    let root_created = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/domains", bob.id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"host":"bob.example.com","web_path":"www"}"#),
    ));
    assert_eq!(root_created.status, 201, "{}", root_created.body);
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn keys_databases_and_cron_are_managed_per_user() {
    let mut fixture = fixture("resources");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let bob = add_user(&mut fixture.app, "bob", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, _root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");
    let (bob_cookie, bob_csrf) = login(app, "bob", "correct horse battery");

    // Keys.
    let body = json!({ "name": "Laptop", "public_key": test_key_line("work") }).to_string();
    let added = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/keys", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(&body),
    ));
    assert_eq!(added.status, 201, "{}", added.body);
    let key = value(&added);
    let key_id = key["id"].as_i64().unwrap();
    assert_eq!(key["name"], json!("laptop"));
    assert!(key["fingerprint"].as_str().unwrap().starts_with("SHA256:"));
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/keys", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(&json!({ "name": "laptop", "public_key": test_key_line("other") }).to_string()),
        ))
        .status,
        409
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/keys", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(
                &json!({
                    "name": "bad",
                    "public_key": format!("command=\"/bin/sh\" {}", test_key_line("x"))
                })
                .to_string(),
            ),
        ))
        .status,
        400
    );
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{}/keys", alice.id),
            &bob_cookie,
            "",
            None,
        ))
        .status,
        403
    );
    let root_list = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/keys", alice.id),
        &root_cookie,
        "",
        None,
    ));
    assert_eq!(root_list.status, 200);
    assert_eq!(value(&root_list).as_array().unwrap().len(), 1);
    let removed = app.handle(authed(
        "DELETE",
        &format!("/v1/users/{}/keys/{key_id}", alice.id),
        &alice_cookie,
        &alice_csrf,
        None,
    ));
    assert_eq!(removed.status, 200);
    assert_eq!(
        app.handle(authed(
            "DELETE",
            &format!("/v1/users/{}/keys/{key_id}", alice.id),
            &alice_cookie,
            &alice_csrf,
            None,
        ))
        .status,
        404
    );

    // Databases.
    let db = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/databases", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"name":"blog_db"}"#),
    ));
    assert_eq!(db.status, 201, "{}", db.body);
    let database = value(&db);
    let database_id = database["id"].as_i64().unwrap();
    assert_eq!(database["name"], json!("alice_blog_db"));
    for (name, status) in [("blog_db", 409), ("bad-name", 400)] {
        assert_eq!(
            app.handle(authed(
                "POST",
                &format!("/v1/users/{}/databases", alice.id),
                &alice_cookie,
                &alice_csrf,
                Some(&json!({ "name": name }).to_string()),
            ))
            .status,
            status,
            "{name}"
        );
    }
    let bob_db = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/databases", bob.id),
        &bob_cookie,
        &bob_csrf,
        Some(r#"{"name":"blog_db"}"#),
    ));
    assert_eq!(bob_db.status, 201);
    assert_eq!(value(&bob_db)["name"], json!("bob_blog_db"));
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{}/databases", alice.id),
            &bob_cookie,
            "",
            None,
        ))
        .status,
        403
    );
    let databases = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/databases", alice.id),
        &root_cookie,
        "",
        None,
    ));
    assert_eq!(value(&databases).as_array().unwrap().len(), 1);
    let deleted_db = app.handle(authed(
        "DELETE",
        &format!("/v1/users/{}/databases/{database_id}", alice.id),
        &alice_cookie,
        &alice_csrf,
        None,
    ));
    assert_eq!(deleted_db.status, 200);
    assert_eq!(value(&deleted_db)["deleting"], json!(true));
    let databases = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/databases", alice.id),
        &alice_cookie,
        "",
        None,
    ));
    assert_eq!(value(&databases).as_array().unwrap().len(), 0);

    // Cron.
    let job = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/cron", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"schedule":"*/5 * * * *","command":"php cron.php"}"#),
    ));
    assert_eq!(job.status, 201, "{}", job.body);
    let job_value = value(&job);
    let job_id = job_value["id"].as_i64().unwrap();
    assert_eq!(job_value["schedule"], json!("*/5 * * * *"));
    assert_eq!(job_value["timeout_seconds"], json!(3600));
    assert_eq!(job_value["memory_mb"], json!(512));
    assert_eq!(
        job_value["log_file"],
        json!(format!("logs/cron/{job_id}.log"))
    );
    for body in [
        r#"{"schedule":"bad","command":"echo x"}"#,
        r#"{"schedule":"* * * * *","command":"echo a\necho b"}"#,
    ] {
        assert_eq!(
            app.handle(authed(
                "POST",
                &format!("/v1/users/{}/cron", alice.id),
                &alice_cookie,
                &alice_csrf,
                Some(body),
            ))
            .status,
            400
        );
    }
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{}/cron", alice.id),
            &bob_cookie,
            "",
            None,
        ))
        .status,
        403
    );
    let updated = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{}/cron/{job_id}", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"enabled":false,"schedule":"0 3 * * *","timeout_seconds":120,"memory_mb":256}"#),
    ));
    assert_eq!(updated.status, 200, "{}", updated.body);
    assert_eq!(value(&updated)["enabled"], json!(false));
    assert_eq!(value(&updated)["schedule"], json!("0 3 * * *"));
    assert_eq!(value(&updated)["timeout_seconds"], json!(120));
    assert_eq!(value(&updated)["memory_mb"], json!(256));
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/cron", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"schedule":"* * * * *","command":"echo x","memory_mb":99999999}"#),
        ))
        .status,
        400
    );
    let removed_job = app.handle(authed(
        "DELETE",
        &format!("/v1/users/{}/cron/{job_id}", alice.id),
        &alice_cookie,
        &alice_csrf,
        None,
    ));
    assert_eq!(removed_job.status, 200);
    assert_eq!(
        app.handle(authed(
            "DELETE",
            &format!("/v1/users/{}/cron/{job_id}", alice.id),
            &alice_cookie,
            &alice_csrf,
            None,
        ))
        .status,
        404
    );

    let actions: Vec<String> = app
        .store
        .conn
        .prepare("SELECT action FROM audit WHERE action LIKE 'key.%' OR action LIKE 'database.%' OR action LIKE 'cron.%' ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for expected in [
        "key.add",
        "key.remove",
        "database.create",
        "database.delete",
        "cron.add",
        "cron.update",
        "cron.remove",
    ] {
        assert!(
            actions.iter().any(|action| action == expected),
            "missing {expected}"
        );
    }
}

#[test]
fn files_authorize_accepts_cookie_and_basic_with_user_scope() {
    let mut fixture = fixture("files-auth");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let bob = add_user(&mut fixture.app, "bob", "correct horse battery", "user");
    add_user(
        &mut fixture.app,
        "disabled",
        "correct horse battery",
        "user",
    );
    let app = &mut fixture.app;
    app.store.set_disabled("disabled", true).unwrap();
    let (root_cookie, _) = login(app, "admin", "correct horse battery");
    let (alice_cookie, _) = login(app, "alice", "correct horse battery");
    let with_uri = |auth: Option<&str>, uri: &str| {
        let mut request = request("GET", "/v1/files/authorize", None);
        if let Some(value) = auth {
            if value.starts_with("Basic ") {
                request
                    .headers
                    .push(("authorization".to_string(), value.to_string()));
            } else {
                request
                    .headers
                    .push(("cookie".to_string(), value.to_string()));
            }
        }
        request
            .headers
            .push(("x-original-uri".to_string(), uri.to_string()));
        request
    };
    let alice_uri = format!("/files/{}/?x=1", alice.username);
    let bob_uri = format!("/files/{}/", bob.username);
    assert_eq!(
        app.handle(with_uri(Some(&root_cookie), &alice_uri)).status,
        204
    );
    assert_eq!(
        app.handle(with_uri(Some(&alice_cookie), &alice_uri)).status,
        204
    );
    assert_eq!(
        app.handle(with_uri(Some(&alice_cookie), &bob_uri)).status,
        403
    );
    let root_basic = basic_header("admin", "correct horse battery");
    let alice_basic = basic_header("alice", "correct horse battery");
    assert_eq!(
        app.handle(with_uri(Some(&root_basic), &alice_uri)).status,
        204
    );
    assert_eq!(
        app.handle(with_uri(Some(&alice_basic), &alice_uri)).status,
        204
    );
    assert_eq!(
        app.handle(with_uri(Some(&alice_basic), &bob_uri)).status,
        403
    );
    assert_eq!(
        app.handle(with_uri(
            Some(&basic_header("alice", "wrong horse battery")),
            &alice_uri
        ))
        .status,
        401
    );
    let unauthorized = app.handle(with_uri(None, &alice_uri));
    assert_eq!(unauthorized.status, 401);
    assert_eq!(
        unauthorized.www_authenticate,
        Some("Basic realm=\"r3panel\", charset=\"UTF-8\"")
    );
    assert_eq!(
        app.handle(with_uri(
            Some(&basic_header("disabled", "correct horse battery")),
            &alice_uri
        ))
        .status,
        401
    );
    assert_eq!(
        app.handle(with_uri(Some("Basic !!!!"), &alice_uri)).status,
        401
    );
    assert_eq!(
        app.handle(with_uri(Some(&root_basic), "/files/not-an-id/"))
            .status,
        404
    );
    let mut adminer = request("GET", "/v1/adminer/authorize", None);
    adminer
        .headers
        .push(("authorization".to_string(), alice_basic));
    adminer.headers.push((
        "x-original-uri".to_string(),
        format!("/adminer/{}/", alice.username),
    ));
    assert_eq!(app.handle(adminer).status, 204);
    let mut adminer_other = request("GET", "/v1/adminer/authorize", None);
    adminer_other.headers.push((
        "authorization".to_string(),
        basic_header("bob", "correct horse battery"),
    ));
    adminer_other.headers.push((
        "x-original-uri".to_string(),
        format!("/adminer/{}/", alice.username),
    ));
    // bob password is "correct horse battery" too; unassigned must still fail.
    assert_eq!(app.handle(adminer_other).status, 403);
}

#[test]
fn basic_auth_shares_login_throttling() {
    let mut fixture = fixture("files-throttle");
    let admin = add_user(
        &mut fixture.app,
        "siteadmin",
        "correct horse battery",
        "root",
    );
    let app = &mut fixture.app;
    for _ in 0..LOGIN_ATTEMPTS {
        let mut request = request("GET", "/v1/files/authorize", None);
        request.headers.push((
            "authorization".to_string(),
            basic_header("siteadmin", "wrong horse battery"),
        ));
        request.headers.push((
            "x-original-uri".to_string(),
            format!("/files/{}/", admin.username),
        ));
        assert_eq!(app.handle(request).status, 401);
    }
    let mut blocked = request("GET", "/v1/files/authorize", None);
    blocked.headers.push((
        "authorization".to_string(),
        basic_header("siteadmin", "correct horse battery"),
    ));
    blocked.headers.push((
        "x-original-uri".to_string(),
        format!("/files/{}/", admin.username),
    ));
    assert_eq!(app.handle(blocked).status, 401);
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn api_tokens_are_hashed_scoped_and_session_managed() {
    let mut fixture = fixture("api-tokens");
    let admin = add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let bob = add_user(&mut fixture.app, "bob", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");
    let future = now() + 3600;

    for body in [
        json!({"name": "bad", "scopes": []}),
        json!({"name": "bad", "scopes": ["root"]}),
        json!({"name": "bad name", "scopes": ["files:read"]}),
        json!({"name": "bad", "scopes": ["files:read"], "expires_at": now() - 1}),
        json!({"name": "bad", "scopes": "files:read"}),
    ] {
        let response = app.handle(authed(
            "POST",
            "/v1/auth/tokens",
            &alice_cookie,
            &alice_csrf,
            Some(&body.to_string()),
        ));
        assert_eq!(response.status, 400, "{body}: {}", response.body);
    }

    let created = app.handle(authed(
        "POST",
        "/v1/auth/tokens",
        &alice_cookie,
        &alice_csrf,
        Some(
            &json!({"name": "ci", "scopes": ["account:read", "files:read"], "expires_at": future})
                .to_string(),
        ),
    ));
    assert_eq!(created.status, 201, "{}", created.body);
    let created = value(&created);
    let token_id = created["id"].as_i64().unwrap();
    let secret = created["token"].as_str().unwrap().to_string();
    assert!(crate::tokens::looks_like_token(&secret));
    assert_eq!(created["name"], json!("ci"));
    assert_eq!(created["scopes"], json!(["account:read", "files:read"]));
    assert_eq!(created["expires_at"], json!(future));
    assert_eq!(created["last_used_at"], Value::Null);

    let duplicate = app.handle(authed(
        "POST",
        "/v1/auth/tokens",
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"name":"ci","scopes":["files:read"]}"#),
    ));
    assert_eq!(duplicate.status, 409);

    // Only a SHA-256 hash is persisted; list responses never expose it.
    let stored_hash: Vec<u8> = rusqlite::Connection::open(fixture.root.join("state/state.db"))
        .unwrap()
        .query_row(
            "SELECT token_hash FROM api_tokens WHERE id = ?1",
            [token_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored_hash, crate::tokens::hash(&secret));
    assert_ne!(stored_hash.as_slice(), secret.as_bytes());
    let listed = app.handle(authed("GET", "/v1/auth/tokens", &alice_cookie, "", None));
    assert_eq!(listed.status, 200);
    let listed = value(&listed);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert!(listed[0].get("token").is_none());
    assert!(listed[0].get("token_hash").is_none());
    assert_eq!(listed[0]["name"], json!("ci"));

    // The token carries scopes but not session-only management/password powers.
    let me = app.handle(bearer("GET", "/v1/auth/me", &secret, None));
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(value(&me)["user"]["username"], json!("alice"));
    assert_eq!(value(&me)["csrf"], json!(""));
    assert!(app.store.api_tokens(alice.id).unwrap()[0]
        .last_used_at
        .is_some());
    assert_eq!(
        app.handle(bearer(
            "GET",
            &format!("/v1/users/{}", alice.id),
            &secret,
            None
        ))
        .status,
        200
    );
    assert_eq!(
        app.handle(bearer(
            "GET",
            &format!("/v1/users/{}", bob.id),
            &secret,
            None
        ))
        .status,
        403
    );
    assert_eq!(
        app.handle(bearer("GET", "/v1/status", &secret, None))
            .status,
        403
    );
    for (method, path, body) in [
        (
            "POST",
            "/v1/auth/tokens",
            Some(r#"{"name":"x","scopes":["files:read"]}"#),
        ),
        ("GET", "/v1/auth/tokens", None),
        ("DELETE", &format!("/v1/auth/tokens/{token_id}"), None),
        ("POST", "/v1/auth/logout", None),
        (
            "POST",
            "/v1/auth/password",
            Some(
                r#"{"current_password":"correct horse battery","new_password":"alice new correct horse battery"}"#,
            ),
        ),
        (
            "POST",
            &format!("/v1/users/{}/keys", alice.id),
            Some(
                r#"{"name":"k","public_key":"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMQGMOBDD8CX7sPw+jpllYLxVjEUUYDt6JElenNBXORX k"}"#,
            ),
        ),
    ] {
        let response = app.handle(bearer(method, path, &secret, body));
        assert_eq!(response.status, 403, "{method} {path}: {}", response.body);
    }
    assert_eq!(
        app.handle(bearer("GET", "/v1/auth/me", "r3t_invalid", None))
            .status,
        401
    );

    // account:write allows un-CSRF'd JSON mutations, including via Basic token.
    let (write_id, write_secret) = create_token(
        app,
        &alice_cookie,
        &alice_csrf,
        "deploy",
        &["account:write"],
        None,
    );
    let key = app.handle(bearer(
        "POST",
        &format!("/v1/users/{}/keys", alice.id),
        &write_secret,
        Some(r#"{"name":"deploy","public_key":"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMQGMOBDD8CX7sPw+jpllYLxVjEUUYDt6JElenNBXORX"}"#),
    ));
    assert_eq!(key.status, 201, "{}", key.body);
    let mut basic_mutation = basic(
        "POST",
        &format!("/v1/users/{}/cron", alice.id),
        "alice",
        &write_secret,
        &[],
    );
    let body = r#"{"schedule":"*/5 * * * *","command":"echo basic-token"}"#;
    basic_mutation
        .headers
        .push(("content-length".to_string(), body.len().to_string()));
    basic_mutation.body = body.as_bytes().to_vec();
    assert_eq!(app.handle(basic_mutation).status, 201);

    // Revocation is immediate, and expired/disabled owners are rejected.
    let revoked = app.handle(authed(
        "DELETE",
        &format!("/v1/auth/tokens/{token_id}"),
        &alice_cookie,
        &alice_csrf,
        None,
    ));
    assert_eq!(revoked.status, 200, "{}", revoked.body);
    assert_eq!(revoked.status, 200);
    assert_eq!(
        app.handle(bearer("GET", "/v1/auth/me", &secret, None))
            .status,
        401
    );
    let expired_secret = crate::tokens::new_token().unwrap();
    app.store
        .add_api_token(
            alice.id,
            "expired",
            &crate::tokens::hash(&expired_secret),
            "account:read",
            Some(1),
            now(),
        )
        .unwrap();
    assert_eq!(
        app.handle(bearer("GET", "/v1/auth/me", &expired_secret, None))
            .status,
        401
    );
    let disabled_secret = crate::tokens::new_token().unwrap();
    app.store
        .add_api_token(
            alice.id,
            "disabled",
            &crate::tokens::hash(&disabled_secret),
            "account:read",
            None,
            now(),
        )
        .unwrap();
    app.store.set_disabled("alice", true).unwrap();
    assert_eq!(
        app.handle(bearer("GET", "/v1/auth/me", &disabled_secret, None))
            .status,
        401
    );
    let _ = (admin, write_id, bob);
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn file_tokens_enforce_read_write_scopes_and_basic_auth() {
    let mut fixture = fixture("file-tokens");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let bob = add_user(&mut fixture.app, "bob", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");

    let (_, read_token) = create_token(
        app,
        &alice_cookie,
        &alice_csrf,
        "read",
        &["files:read"],
        None,
    );
    let (_, write_token) = create_token(
        app,
        &alice_cookie,
        &alice_csrf,
        "write",
        &["files:write"],
        None,
    );
    let (_, account_write) = create_token(
        app,
        &alice_cookie,
        &alice_csrf,
        "db-admin",
        &["account:write"],
        None,
    );
    let alice_uri = format!("/files/{}/", alice.username);
    let bob_uri = format!("/files/{}/", bob.username);

    let auth = |token: &str| bearer("GET", "/v1/files/authorize", token, None);
    let mut request = auth(&read_token);
    request
        .headers
        .push(("x-original-method".to_string(), "GET".to_string()));
    request
        .headers
        .push(("x-original-uri".to_string(), alice_uri.clone()));
    assert_eq!(app.handle(request).status, 204);

    let mut request = auth(&read_token);
    request
        .headers
        .push(("x-original-method".to_string(), "PUT".to_string()));
    request
        .headers
        .push(("x-original-uri".to_string(), alice_uri.clone()));
    assert_eq!(app.handle(request).status, 403);

    let mut request = auth(&write_token);
    request
        .headers
        .push(("x-original-method".to_string(), "PUT".to_string()));
    request
        .headers
        .push(("x-original-uri".to_string(), alice_uri.clone()));
    assert_eq!(app.handle(request).status, 204);

    let mut request = auth(&write_token);
    request
        .headers
        .push(("x-original-method".to_string(), "PROPFIND".to_string()));
    request
        .headers
        .push(("x-original-uri".to_string(), alice_uri.clone()));
    assert_eq!(app.handle(request).status, 403);

    let mut request = auth(&read_token);
    request
        .headers
        .push(("x-original-method".to_string(), "GET".to_string()));
    request
        .headers
        .push(("x-original-uri".to_string(), bob_uri.clone()));
    assert_eq!(app.handle(request).status, 403);

    // WebDAV clients use HTTP Basic with the token as password.
    let mut request = basic(
        "GET",
        "/v1/files/authorize",
        "alice",
        &read_token,
        &[("x-original-method", "GET"), ("x-original-uri", &alice_uri)],
    );
    assert_eq!(app.handle(request).status, 204);
    request = basic(
        "GET",
        "/v1/files/authorize",
        "alice",
        &read_token,
        &[("x-original-method", "PUT"), ("x-original-uri", &alice_uri)],
    );
    assert_eq!(app.handle(request).status, 403);
    request = basic(
        "GET",
        "/v1/files/authorize",
        "alice",
        &write_token,
        &[("x-original-method", "PUT"), ("x-original-uri", &alice_uri)],
    );
    assert_eq!(app.handle(request).status, 204);
    request = basic(
        "GET",
        "/v1/files/authorize",
        "alice",
        &read_token,
        &[("x-original-method", "GET"), ("x-original-uri", &bob_uri)],
    );
    assert_eq!(app.handle(request).status, 403);
    request = basic(
        "GET",
        "/v1/files/authorize",
        "bob",
        &read_token,
        &[("x-original-method", "GET"), ("x-original-uri", &bob_uri)],
    );
    assert_eq!(app.handle(request).status, 401);

    // Adminer auth requires account:write for tokens.
    let mut request = bearer("GET", "/v1/adminer/authorize", &read_token, None);
    request.headers.push((
        "x-original-uri".to_string(),
        format!("/adminer/{}/", alice.username),
    ));
    assert_eq!(app.handle(request).status, 403);
    let mut request = bearer("GET", "/v1/adminer/authorize", &account_write, None);
    request.headers.push((
        "x-original-uri".to_string(),
        format!("/adminer/{}/", alice.username),
    ));
    assert_eq!(app.handle(request).status, 204);

    // A root owner token inherits root checks within its scopes.
    let (_, root_admin_read) = create_token(
        app,
        &root_cookie,
        &root_csrf,
        "root-read",
        &["admin:read"],
        None,
    );
    assert_eq!(
        app.handle(bearer("GET", "/v1/status", &root_admin_read, None))
            .status,
        200
    );
    let denied = app.handle(bearer(
        "POST",
        "/v1/packages",
        &root_admin_read,
        Some(r#"{"name":"starter","default_php":"8.2"}"#),
    ));
    assert_eq!(denied.status, 403);
    let (_, root_admin_write) = create_token(
        app,
        &root_cookie,
        &root_csrf,
        "root-write",
        &["admin:write"],
        None,
    );
    let created = app.handle(bearer(
        "POST",
        "/v1/packages",
        &root_admin_write,
        Some(r#"{"name":"starter","default_php":"8.2"}"#),
    ));
    assert_eq!(created.status, 201, "{}", created.body);
}

#[test]
fn password_change_keeps_current_session_and_revokes_others() {
    let mut fixture = fixture("password");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let app = &mut fixture.app;
    let (first_cookie, first_csrf) = login(app, "admin", "correct horse battery");
    let (second_cookie, _) = login(app, "admin", "correct horse battery");
    let wrong = app.handle(authed(
        "POST",
        "/v1/auth/password",
        &first_cookie,
        &first_csrf,
        Some(r#"{"current_password":"wrong","new_password":"new correct horse battery"}"#),
    ));
    assert_eq!(wrong.status, 400);
    let changed = app.handle(authed(
        "POST",
        "/v1/auth/password",
        &first_cookie,
        &first_csrf,
        Some(
            r#"{"current_password":"correct horse battery",
                "new_password":"new correct horse battery"}"#,
        ),
    ));
    assert_eq!(changed.status, 200, "{}", changed.body);
    assert_eq!(value(&changed)["sessions_revoked"], json!(1));
    let staged = fixture.root.join("run/os-passwords/30000");
    assert_eq!(fs::read(&staged).unwrap(), b"new correct horse battery");
    assert_eq!(
        fs::metadata(&staged).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        app.handle(authed("GET", "/v1/auth/me", &first_cookie, "", None))
            .status,
        200
    );
    assert_eq!(
        app.handle(authed("GET", "/v1/auth/me", &second_cookie, "", None))
            .status,
        401
    );
    login(app, "admin", "new correct horse battery");
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn metrics_are_root_only_and_count_active_throttles() {
    let mut fixture = fixture("metrics");
    let admin = add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    for (user, disk, database, over) in [
        (&admin, 1000_u64, 2000_u64, true),
        (&alice, 500_u64, 1500_u64, false),
    ] {
        app.store
            .upsert_user_usage(&store::UserUsage {
                user_id: user.id,
                disk_bytes: disk,
                database_bytes: database,
                database_over_quota: over,
                updated_at: 10,
                ..store::UserUsage::default()
            })
            .unwrap();
    }
    let (root_cookie, _) = login(app, "admin", "correct horse battery");
    let now = now();
    for _ in 0..LOGIN_ATTEMPTS {
        app.store.login_failed("admin", now, LOGIN_WINDOW).unwrap();
    }
    app.store.login_failed("other", now, LOGIN_WINDOW).unwrap();
    for _ in 0..LOGIN_IP_ATTEMPTS {
        app.store
            .login_ip_failed("203.0.113.5", now, LOGIN_WINDOW)
            .unwrap();
    }
    app.store
        .record_helper_run(10, 12, false, "probe failure")
        .unwrap();
    let response = app.handle(authed("GET", "/v1/metrics", &root_cookie, "", None));
    assert_eq!(response.status, 200, "{}", response.body);
    let body = value(&response);
    assert_eq!(body["username"]["tracked"], json!(2));
    assert_eq!(body["username"]["blocked"], json!(1));
    assert_eq!(body["username"]["failures"], json!(11));
    assert_eq!(body["ip"]["tracked"], json!(1));
    assert_eq!(body["ip"]["blocked"], json!(1));
    assert_eq!(body["ip"]["failures"], json!(30));
    assert_eq!(body["users"]["total"], json!(2));
    assert_eq!(body["users"]["by_state"]["stopped"], json!(2));
    assert_eq!(body["users"]["disabled"], json!(0));
    assert_eq!(body["users"]["root"], json!(1));
    assert_eq!(body["domains"]["total"], json!(0));
    assert_eq!(body["helper"]["runs_total"], json!(1));
    assert_eq!(body["helper"]["failures_total"], json!(1));
    assert_eq!(body["helper"]["consecutive_failures"], json!(1));
    assert_eq!(body["helper"]["last_success_at"], Value::Null);
    assert_eq!(body["helper"]["last_error"], json!("probe failure"));
    assert_eq!(body["helper"]["queue_pending"], json!(0));
    assert_eq!(body["bandwidth"]["used_bytes"], json!(0));
    assert_eq!(body["capacity"]["usage_snapshots"], json!(2));
    assert_eq!(body["capacity"]["disk_bytes"], json!(1500));
    assert_eq!(body["capacity"]["database_bytes"], json!(3500));
    assert_eq!(body["capacity"]["database_restricted_users"], json!(1));
    assert_eq!(body["capacity"]["apps_total"], json!(0));
    assert_eq!(body["capacity"]["apps_enabled"], json!(0));
    assert_eq!(body["capacity"]["app_deployments_active"], json!(0));
    assert_eq!(body["capacity"]["account_backups_active"], json!(0));
    assert!(body["api"]["requests_total"].as_u64().unwrap() >= 1);
    assert_eq!(body["api"]["failures_total"], json!(0));
    assert!(body["api"]["series"].as_u64().unwrap() >= 1);
    let (alice_cookie, _) = login(app, "alice", "correct horse battery");
    assert_eq!(
        app.handle(authed("GET", "/v1/metrics", &alice_cookie, "", None))
            .status,
        403
    );
    let prometheus = app.handle(request("GET", "/v1/metrics/prometheus", None));
    assert_eq!(prometheus.status, 200);
    for line in [
        "r3panel_login_throttle_window_seconds 900",
        "r3panel_login_throttle_limit{scope=\"username\"} 10",
        "r3panel_login_throttle_tracked{scope=\"username\"} 2",
        "r3panel_login_throttle_blocked{scope=\"username\"} 1",
        "r3panel_login_throttle_failures{scope=\"ip\"} 30",
        "r3panel_helper_runs_total 1",
        "r3panel_helper_failures_total 1",
        "r3panel_helper_consecutive_failures 1",
        "r3panel_helper_last_success_timestamp_seconds 0",
        "r3panel_users_total 2",
        "r3panel_users{state=\"stopped\"} 2",
        "r3panel_users{state=\"suspended\"} 0",
        "r3panel_users_root 1",
        "r3panel_domains_total 0",
        "r3panel_domains{status=\"verified\"} 0",
        "r3panel_bandwidth_used_bytes{period=",
        "r3panel_bandwidth_limited_users 0",
        "r3panel_usage_snapshots 2",
        "r3panel_usage_disk_bytes 1500",
        "r3panel_usage_database_bytes 3500",
        "r3panel_usage_database_restricted_users 1",
        "r3panel_apps_total 0",
        "r3panel_apps_enabled 0",
        "r3panel_app_deployments_active 0",
        "r3panel_account_backups_active 0",
        "r3panel_api_requests_total{method=\"GET\",route=\"/v1/metrics\",status=\"200\"} 1",
        "r3panel_api_request_failures_total{method=\"GET\",route=\"/v1/metrics\",status=\"403\"} 1",
    ] {
        assert!(prometheus.body.contains(line), "missing {line}");
    }
}

#[test]
fn ip_login_throttle_is_enforced() {
    let mut fixture = fixture("ip-throttle");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let app = &mut fixture.app;
    for _ in 0..LOGIN_IP_ATTEMPTS {
        app.store
            .login_ip_failed("203.0.113.5", now(), LOGIN_WINDOW)
            .unwrap();
    }
    let mut blocked = request(
        "POST",
        "/v1/auth/login",
        Some(r#"{"username":"admin","password":"correct horse battery"}"#),
    );
    blocked
        .headers
        .push(("x-real-ip".to_string(), "203.0.113.5".to_string()));
    assert_eq!(app.handle(blocked).status, 429);
    let mut allowed = request(
        "POST",
        "/v1/auth/login",
        Some(r#"{"username":"admin","password":"correct horse battery"}"#),
    );
    allowed
        .headers
        .push(("x-real-ip".to_string(), "203.0.113.6".to_string()));
    assert_eq!(app.handle(allowed).status, 200);
}

#[test]
fn login_rejects_oversized_or_control_usernames_without_storing_throttle() {
    let mut fixture = fixture("login-username-bound");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let app = &mut fixture.app;
    let huge = "a".repeat(4096);
    let body = json!({ "username": huge, "password": "wrong" }).to_string();
    let response = app.handle(request("POST", "/v1/auth/login", Some(&body)));
    assert_eq!(response.status, 400);
    let body = serde_json::json!({ "username": "bad\nuser", "password": "wrong" }).to_string();
    let response = app.handle(request("POST", "/v1/auth/login", Some(&body)));
    assert_eq!(response.status, 400);
    let snapshot = crate::system::throttle_snapshot(&app.store, now()).unwrap();
    assert_eq!(snapshot.users.tracked, 0);
    assert_eq!(snapshot.ips.tracked, 0);
    login(app, "admin", "correct horse battery");
}

#[test]
fn login_throttle_returns_429_and_is_cleared_by_success() {
    let mut fixture = fixture("throttle");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let app = &mut fixture.app;
    for _ in 0..LOGIN_ATTEMPTS {
        app.store
            .login_failed("admin", now(), LOGIN_WINDOW)
            .unwrap();
    }
    let blocked = app.handle(request(
        "POST",
        "/v1/auth/login",
        Some(r#"{"username":"admin","password":"correct horse battery"}"#),
    ));
    assert_eq!(blocked.status, 429);
    app.store
        .prune_login_throttle(now() + LOGIN_WINDOW + 1)
        .unwrap();
    login(app, "admin", "correct horse battery");
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn database_password_users_secrets_rotation_and_backup_metadata() {
    let mut fixture = fixture("db-password");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let bob = add_user(&mut fixture.app, "bob", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");
    let (bob_cookie, _bob_csrf) = login(app, "bob", "correct horse battery");

    let created = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/databases", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"name":"shopdb","password_user":true}"#),
    ));
    assert_eq!(created.status, 201, "{}", created.body);
    let database = value(&created);
    let database_id = database["id"].as_i64().unwrap();
    assert_eq!(database["name"], json!("alice_shopdb"));
    assert_eq!(database["password_user"], json!(true));
    assert_eq!(database["password_version"], json!(1));
    assert!(database.get("password").is_none());

    let revealed = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/databases/{database_id}/password", alice.id),
        &alice_cookie,
        "",
        None,
    ));
    assert_eq!(revealed.status, 200, "{}", revealed.body);
    let credentials = value(&revealed);
    assert_eq!(credentials["username"], json!("r3panel_db_alice_shopdb"));
    let first_password = credentials["password"].as_str().unwrap().to_string();
    assert_eq!(first_password.len(), 64);
    assert_eq!(credentials["version"], json!(1));
    let stored = app.store.database_secret(database_id).unwrap().unwrap();
    assert_ne!(stored.sealed.ciphertext, first_password);
    assert!(!stored.sealed.ciphertext.contains(&first_password));

    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{}/databases/{database_id}/password", alice.id),
            &bob_cookie,
            "",
            None,
        ))
        .status,
        403
    );

    let rotated = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/databases/{database_id}/rotate", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some("{}"),
    ));
    assert_eq!(rotated.status, 200, "{}", rotated.body);
    let rotated_value = value(&rotated);
    assert_eq!(rotated_value["version"], json!(2));
    let second_password = rotated_value["password"].as_str().unwrap().to_string();
    assert_ne!(first_password, second_password);
    let revealed = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/databases/{database_id}/password", alice.id),
        &alice_cookie,
        "",
        None,
    ));
    assert_eq!(value(&revealed)["password"], json!(second_password));

    let listed = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/databases", alice.id),
        &alice_cookie,
        "",
        None,
    ));
    let listed = value(&listed);
    assert_eq!(listed[0]["password_version"], json!(2));
    assert!(listed[0].get("password").is_none());

    let disabled = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{}/databases/{database_id}", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"password_user":false}"#),
    ));
    assert_eq!(disabled.status, 200, "{}", disabled.body);
    assert_eq!(value(&disabled)["password_user"], json!(false));
    assert_eq!(value(&disabled)["password_version"], json!(0));
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{}/databases/{database_id}/password", alice.id),
            &alice_cookie,
            "",
            None,
        ))
        .status,
        409
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/databases/{database_id}/rotate", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some("{}"),
        ))
        .status,
        409
    );

    let enabled = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{}/databases/{database_id}", alice.id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"password_user":true}"#),
    ));
    assert_eq!(enabled.status, 200, "{}", enabled.body);
    assert_eq!(value(&enabled)["password_version"], json!(1));

    let checksum = "A".repeat(64);
    let added = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/databases/{database_id}/backups", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(
            &json!({
                "label": "nightly",
                "size_bytes": 4096,
                "checksum_sha256": checksum,
                "status": "verified"
            })
            .to_string(),
        ),
    ));
    assert_eq!(added.status, 201, "{}", added.body);
    let backup = value(&added);
    let backup_id = backup["id"].as_i64().unwrap();
    assert_eq!(backup["user_id"], json!(alice.id));
    assert_eq!(backup["database_id"], json!(database_id));
    assert_eq!(backup["size_bytes"], json!(4096));
    assert_eq!(backup["checksum_sha256"], json!("a".repeat(64)));
    assert_eq!(backup["status"], json!("verified"));

    for (body, status) in [
        (r#"{"label":""}"#, 400),
        (r#"{"label":"x","checksum_sha256":"abc"}"#, 400),
        (r#"{"label":"x","status":"running"}"#, 400),
        (r#"{"label":"x","size_bytes":-1}"#, 400),
    ] {
        assert_eq!(
            app.handle(authed(
                "POST",
                &format!("/v1/users/{}/databases/{database_id}/backups", alice.id),
                &alice_cookie,
                &alice_csrf,
                Some(body),
            ))
            .status,
            status,
            "{body}"
        );
    }
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{}/databases/{database_id}/backups", alice.id),
            &bob_cookie,
            "",
            None,
        ))
        .status,
        403
    );
    let listed = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/databases/{database_id}/backups", alice.id),
        &alice_cookie,
        "",
        None,
    ));
    assert_eq!(listed.status, 200);
    assert_eq!(value(&listed).as_array().unwrap().len(), 1);
    let removed = app.handle(authed(
        "DELETE",
        &format!(
            "/v1/users/{}/databases/{database_id}/backups/{backup_id}",
            alice.id
        ),
        &alice_cookie,
        &alice_csrf,
        None,
    ));
    assert_eq!(removed.status, 200);
    let listed = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/databases/{database_id}/backups", alice.id),
        &alice_cookie,
        "",
        None,
    ));
    assert!(value(&listed).as_array().unwrap().is_empty());
    assert_eq!(
        app.handle(authed(
            "DELETE",
            &format!(
                "/v1/users/{}/databases/{database_id}/backups/{backup_id}",
                alice.id
            ),
            &alice_cookie,
            &alice_csrf,
            None,
        ))
        .status,
        404
    );
    assert!(alice.id != bob.id);
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn admin_rename_is_root_only_explicit_and_queued_as_maintenance() {
    let mut fixture = fixture("rename-api");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let bob = add_user(&mut fixture.app, "bob", "correct horse battery", "user");
    let starting = add_user(
        &mut fixture.app,
        "starting",
        "correct horse battery",
        "user",
    );
    fixture
        .app
        .store
        .set_state(starting.id, hosting::State::Starting, 2)
        .unwrap();
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");

    let rename_path = format!("/v1/users/{}/rename", alice.id);
    assert_eq!(
        app.handle(authed(
            "POST",
            &rename_path,
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"new_username":"alice2","confirm":true}"#),
        ))
        .status,
        403
    );
    for (body, status) in [
        (r#"{"new_username":"alice2"}"#, 400),
        (r#"{"new_username":"alice2","confirm":false}"#, 400),
        (r#"{"new_username":"Bad Name","confirm":true}"#, 400),
        (r#"{"new_username":"root","confirm":true}"#, 400),
        (r#"{"new_username":"alice","confirm":true}"#, 400),
        (r#"{"new_username":"bob","confirm":true}"#, 409),
    ] {
        assert_eq!(
            app.handle(authed(
                "POST",
                &rename_path,
                &root_cookie,
                &root_csrf,
                Some(body),
            ))
            .status,
            status,
            "{body}"
        );
    }
    let running_rename = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/rename", starting.id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"new_username":"started2","confirm":true}"#),
    ));
    assert_eq!(running_rename.status, 409);

    let created = app.handle(authed(
        "POST",
        &rename_path,
        &root_cookie,
        &root_csrf,
        Some(r#"{"new_username":"alice2","confirm":true}"#),
    ));
    assert_eq!(created.status, 202, "{}", created.body);
    let job = value(&created);
    assert_eq!(job["old_username"], json!("alice"));
    assert_eq!(job["new_username"], json!("alice2"));
    assert_eq!(job["status"], json!("pending"));
    assert_eq!(job["stage"], json!("pending"));
    assert_eq!(job["user_id"], json!(alice.id));

    let fetched = app.handle(authed("GET", &rename_path, &root_cookie, "", None));
    assert_eq!(fetched.status, 200);
    assert_eq!(value(&fetched)["id"], job["id"]);
    assert_eq!(
        app.handle(authed("GET", &rename_path, &alice_cookie, "", None))
            .status,
        403
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &rename_path,
            &root_cookie,
            &root_csrf,
            Some(r#"{"new_username":"alice3","confirm":true}"#),
        ))
        .status,
        409
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/actions", alice.id),
            &root_cookie,
            &root_csrf,
            Some(r#"{"action":"start"}"#),
        ))
        .status,
        409
    );
    for body in [
        r#"{"role":"user"}"#,
        r#"{"disabled":true}"#,
        r#"{"display_name":"Blocked"}"#,
        r#"{"password":"alice new correct horse battery"}"#,
    ] {
        assert_eq!(
            app.handle(authed(
                "PATCH",
                &format!("/v1/users/{}", alice.id),
                &root_cookie,
                &root_csrf,
                Some(body),
            ))
            .status,
            409,
            "mutation during active rename was accepted: {body}"
        );
    }
    let user = app.store.user(alice.id).unwrap().unwrap();
    assert_eq!(user.username, "alice");
    assert!(bob.id != alice.id);
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn packages_limits_and_overrides_are_root_managed() {
    let mut fixture = fixture("packages");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");

    let empty = app.handle(authed("GET", "/v1/packages", &root_cookie, "", None));
    assert_eq!(empty.status, 200);
    assert_eq!(value(&empty), json!([]));
    assert_eq!(
        app.handle(authed("GET", "/v1/packages", &alice_cookie, "", None))
            .status,
        403
    );
    for (body, status) in [
        (r#"{"name":"starter","default_php":"9.9"}"#, 400),
        (r#"{"name":"Bad","default_php":"8.2"}"#, 400),
        (r#"{"name":"none","default_php":"8.2"}"#, 400),
    ] {
        assert_eq!(
            app.handle(authed(
                "POST",
                "/v1/packages",
                &root_cookie,
                &root_csrf,
                Some(body),
            ))
            .status,
            status,
            "{body}"
        );
    }
    let created = app.handle(authed(
        "POST",
        "/v1/packages",
        &root_cookie,
        &root_csrf,
        Some(
            r#"{"name":"starter","default_php":"8.2","quota_mb":1024,"quota_inodes":5000,"bandwidth_mb":20000,"max_domains":1,"max_databases":1,"max_ssh_keys":1,"max_cron_jobs":1}"#,
        ),
    ));
    assert_eq!(created.status, 201, "{}", created.body);
    let package = value(&created);
    let package_id = package["id"].as_i64().unwrap();
    assert_eq!(package["name"], json!("starter"));
    assert_eq!(package["quota_mb"], json!(1024));
    assert_eq!(
        app.handle(authed(
            "POST",
            "/v1/packages",
            &root_cookie,
            &root_csrf,
            Some(r#"{"name":"starter","default_php":"8.2"}"#),
        ))
        .status,
        409
    );
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/packages/{package_id}"),
            &root_cookie,
            "",
            None,
        ))
        .status,
        200
    );

    let mut create_bob = authed(
        "POST",
        "/v1/users",
        &root_cookie,
        &root_csrf,
        Some(
            &json!({
                "username": "bob",
                "password": "bob correct horse battery",
                "package_id": package_id,
            })
            .to_string(),
        ),
    );
    create_bob
        .headers
        .push(("idempotency-key".to_string(), "pkg-bob".to_string()));
    let bob = app.handle(create_bob);
    assert_eq!(bob.status, 201, "{}", bob.body);
    let bob_value = value(&bob);
    let bob_id = bob_value["id"].as_i64().unwrap();
    assert_eq!(bob_value["package_id"], json!(package_id));
    assert_eq!(bob_value["quota_mb"], json!(1024));
    assert_eq!(bob_value["quota_inodes"], json!(5000));
    assert_eq!(bob_value["php"], json!("8.2"));

    let mut create_carol = authed(
        "POST",
        "/v1/users",
        &root_cookie,
        &root_csrf,
        Some(
            &json!({
                "username": "carol",
                "password": "carol correct horse battery",
                "package_id": package_id,
                "quota_mb": 777,
                "quota_inodes": 9000,
                "max_domains": 2,
                "php": "8.3",
            })
            .to_string(),
        ),
    );
    create_carol
        .headers
        .push(("idempotency-key".to_string(), "pkg-carol".to_string()));
    let carol = app.handle(create_carol);
    assert_eq!(carol.status, 201, "{}", carol.body);
    let carol_value = value(&carol);
    let carol_id = carol_value["id"].as_i64().unwrap();
    assert_eq!(carol_value["quota_mb"], json!(777));
    assert_eq!(carol_value["php"], json!("8.3"));
    let carol_limits = app.handle(authed(
        "GET",
        &format!("/v1/users/{carol_id}/limits"),
        &root_cookie,
        "",
        None,
    ));
    assert_eq!(value(&carol_limits)["overrides"]["quota_mb"], json!(777));
    assert_eq!(
        value(&carol_limits)["overrides"]["quota_inodes"],
        json!(9000)
    );
    assert_eq!(value(&carol_limits)["overrides"]["max_domains"], json!(2));
    assert_eq!(value(&carol_limits)["effective"]["max_domains"], json!(2));
    assert_eq!(value(&carol_limits)["overrides"]["php"], json!("8.3"));

    let assigned = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/package", alice.id),
        &root_cookie,
        &root_csrf,
        Some(&json!({ "package_id": package_id }).to_string()),
    ));
    assert_eq!(assigned.status, 200, "{}", assigned.body);
    assert_eq!(value(&assigned)["package_id"], json!(package_id));
    assert_eq!(value(&assigned)["quota_mb"], json!(1024));
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/package", alice.id),
            &root_cookie,
            &root_csrf,
            Some("{}"),
        ))
        .status,
        400
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/package", alice.id),
            &root_cookie,
            &root_csrf,
            Some(r#"{"package_id":9999}"#),
        ))
        .status,
        404
    );

    let limits = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/limits", alice.id),
        &alice_cookie,
        "",
        None,
    ));
    assert_eq!(limits.status, 200, "{}", limits.body);
    assert_eq!(value(&limits)["package"], json!("starter"));
    assert_eq!(value(&limits)["effective"]["max_domains"], json!(1));
    assert_eq!(value(&limits)["overrides"]["quota_mb"], Value::Null);
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{}/limits", alice.id),
            &alice_cookie,
            "",
            None,
        ))
        .status,
        200
    );
    assert_eq!(
        app.handle(authed(
            "PATCH",
            &format!("/v1/users/{}/limits", alice.id),
            &root_cookie,
            &root_csrf,
            Some(r#"{"quota_mb":2048,"php":"8.3"}"#),
        ))
        .status,
        200
    );
    let patched = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/limits", alice.id),
        &root_cookie,
        "",
        None,
    ));
    let patched_value = value(&patched);
    assert_eq!(patched_value["overrides"]["quota_mb"], json!(2048));
    assert_eq!(patched_value["overrides"]["php"], json!("8.3"));
    assert_eq!(patched_value["effective"]["quota_mb"], json!(2048));
    assert_eq!(patched_value["effective"]["quota_inodes"], json!(5000));
    assert_eq!(patched_value["effective"]["php"], json!("8.3"));
    assert_eq!(
        app.handle(authed(
            "PATCH",
            &format!("/v1/users/{}/limits", alice.id),
            &root_cookie,
            &root_csrf,
            Some(r#"{"php":"9.9"}"#),
        ))
        .status,
        400
    );
    assert_eq!(
        app.handle(authed(
            "PATCH",
            &format!("/v1/users/{}/limits", alice.id),
            &root_cookie,
            &root_csrf,
            Some("{}"),
        ))
        .status,
        400
    );

    let updated = app.handle(authed(
        "PATCH",
        &format!("/v1/packages/{package_id}"),
        &root_cookie,
        &root_csrf,
        Some(r#"{"quota_mb":4096,"default_php":"8.4"}"#),
    ));
    assert_eq!(updated.status, 200, "{}", updated.body);
    assert_eq!(value(&updated)["quota_mb"], json!(4096));
    let bob_user = app.handle(authed(
        "GET",
        &format!("/v1/users/{bob_id}"),
        &root_cookie,
        "",
        None,
    ));
    assert_eq!(value(&bob_user)["quota_mb"], json!(4096));
    assert_eq!(value(&bob_user)["php"], json!("8.4"));
    let kept = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/limits", alice.id),
        &root_cookie,
        "",
        None,
    ));
    assert_eq!(value(&kept)["effective"]["quota_mb"], json!(2048));
    assert_eq!(value(&kept)["effective"]["php"], json!("8.3"));
    let carol_kept = app.handle(authed(
        "GET",
        &format!("/v1/users/{carol_id}/limits"),
        &root_cookie,
        "",
        None,
    ));
    assert_eq!(value(&carol_kept)["effective"]["quota_mb"], json!(777));
    assert_eq!(value(&carol_kept)["effective"]["php"], json!("8.3"));
    assert_eq!(
        app.handle(authed(
            "PATCH",
            &format!("/v1/packages/{package_id}"),
            &root_cookie,
            &root_csrf,
            Some(r#"{"default_php":"9.9"}"#),
        ))
        .status,
        400
    );

    let key_body =
        |name: &str| json!({ "name": name, "public_key": test_key_line(name) }).to_string();
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/keys", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(&key_body("first")),
        ))
        .status,
        201
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/keys", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(&key_body("second")),
        ))
        .status,
        409
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/databases", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"name":"one"}"#),
        ))
        .status,
        201
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/databases", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"name":"two"}"#),
        ))
        .status,
        409
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/cron", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"schedule":"*/5 * * * *","command":"echo one"}"#),
        ))
        .status,
        201
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/cron", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"schedule":"*/5 * * * *","command":"echo two"}"#),
        ))
        .status,
        409
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/domains", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"host":"one.example.com"}"#),
        ))
        .status,
        201
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/domains", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"host":"two.example.com"}"#),
        ))
        .status,
        409
    );

    let raised = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{}/limits", alice.id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"max_domains":2}"#),
    ));
    assert_eq!(raised.status, 200, "{}", raised.body);
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/domains", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"host":"two.example.com"}"#),
        ))
        .status,
        201
    );
    // Retrying an identical binding is idempotent even at the package limit.
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/domains", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"host":"two.example.com"}"#),
        ))
        .status,
        201
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/domains", alice.id),
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"host":"three.example.com"}"#),
        ))
        .status,
        409
    );
    let cleared_one = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{}/limits", alice.id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"quota_mb":null}"#),
    ));
    assert_eq!(value(&cleared_one)["overrides"]["quota_mb"], Value::Null);
    assert_eq!(value(&cleared_one)["effective"]["quota_mb"], json!(4096));
    let cleared = app.handle(authed(
        "PATCH",
        &format!("/v1/users/{}/limits", alice.id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"clear":true}"#),
    ));
    let cleared_value = value(&cleared);
    assert_eq!(cleared_value["overrides"]["php"], Value::Null);
    assert_eq!(cleared_value["overrides"]["max_domains"], Value::Null);
    assert_eq!(cleared_value["effective"]["php"], json!("8.4"));
    assert_eq!(cleared_value["effective"]["max_domains"], json!(1));

    assert_eq!(
        app.handle(authed(
            "DELETE",
            &format!("/v1/packages/{package_id}"),
            &root_cookie,
            &root_csrf,
            None,
        ))
        .status,
        409
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{carol_id}/package"),
            &root_cookie,
            &root_csrf,
            Some(r#"{"package_id":null}"#),
        ))
        .status,
        200
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{bob_id}/package"),
            &root_cookie,
            &root_csrf,
            Some(r#"{"package_id":null}"#),
        ))
        .status,
        200
    );
    assert_eq!(
        app.handle(authed(
            "POST",
            &format!("/v1/users/{}/package", alice.id),
            &root_cookie,
            &root_csrf,
            Some(r#"{"package_id":null}"#),
        ))
        .status,
        200
    );
    let removed = app.handle(authed(
        "DELETE",
        &format!("/v1/packages/{package_id}"),
        &root_cookie,
        &root_csrf,
        None,
    ));
    assert_eq!(removed.status, 200, "{}", removed.body);
    assert_eq!(value(&removed)["removed"], json!(true));
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/packages/{package_id}"),
            &root_cookie,
            "",
            None,
        ))
        .status,
        404
    );
    assert_eq!(
        app.handle(authed(
            "DELETE",
            &format!("/v1/packages/{package_id}"),
            &root_cookie,
            &root_csrf,
            None,
        ))
        .status,
        404
    );
}

#[test]
fn bandwidth_usage_is_reported_and_self_scoped() {
    let mut fixture = fixture("bandwidth");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let bob = add_user(&mut fixture.app, "bob", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, _) = login(app, "alice", "correct horse battery");
    let (bob_cookie, _) = login(app, "bob", "correct horse battery");

    let created = app.handle(authed(
        "POST",
        "/v1/packages",
        &root_cookie,
        &root_csrf,
        Some(r#"{"name":"small","default_php":"8.2","bandwidth_mb":1}"#),
    ));
    assert_eq!(created.status, 201, "{}", created.body);
    let package_id = value(&created)["id"].as_i64().unwrap();
    let assigned = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/package", alice.id),
        &root_cookie,
        &root_csrf,
        Some(&json!({ "package_id": package_id }).to_string()),
    ));
    assert_eq!(assigned.status, 200, "{}", assigned.body);

    let now = now();
    let period = crate::bandwidth::current_period(now);
    let cursor = store::BandwidthCursor {
        path: "/var/log/nginx/r3panel-bandwidth.log".to_string(),
        dev: 1,
        inode: 2,
        offset: 123,
    };
    app.store
        .apply_bandwidth_tally(&cursor, &[(alice.id, period.clone(), 512 * 1024)], now)
        .unwrap();

    let response = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/bandwidth", alice.id),
        &alice_cookie,
        "",
        None,
    ));
    assert_eq!(response.status, 200, "{}", response.body);
    let body = value(&response);
    assert_eq!(body["period"], json!(period));
    assert_eq!(body["used_bytes"], json!(512 * 1024));
    assert_eq!(body["limit_mb"], json!(1));
    assert_eq!(body["limit_bytes"], json!(1024 * 1024));
    assert_eq!(body["unlimited"], json!(false));
    assert_eq!(body["percent"], json!(50));
    assert_eq!(body["limited"], json!(false));
    assert_eq!(body["warned"], json!(false));
    assert_eq!(
        app.handle(authed(
            "GET",
            &format!("/v1/users/{}/bandwidth", alice.id),
            &bob_cookie,
            "",
            None,
        ))
        .status,
        403
    );
    let bob_view = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/bandwidth", bob.id),
        &root_cookie,
        "",
        None,
    ));
    assert_eq!(bob_view.status, 200);
    let bob_value = value(&bob_view);
    assert_eq!(bob_value["unlimited"], json!(true));
    assert_eq!(bob_value["limit_mb"], json!(0));
    assert_eq!(bob_value["percent"], Value::Null);

    app.store
        .set_bandwidth_state(alice.id, Some(now), Some(&period))
        .unwrap();
    let limited = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/bandwidth", alice.id),
        &root_cookie,
        "",
        None,
    ));
    assert_eq!(value(&limited)["limited"], json!(true));
    assert_eq!(value(&limited)["warned"], json!(true));
    let status = app.handle(authed("GET", "/v1/status", &root_cookie, "", None));
    let status_value = value(&status);
    assert_eq!(status_value["bandwidth_period"], json!(period));
    assert_eq!(status_value["bandwidth_used_bytes"], json!(512 * 1024));
    assert_eq!(status_value["bandwidth_limited_users"], json!(1));
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn system_status_audit_and_jobs_are_root_only() {
    let mut fixture = fixture("system");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, _) = login(app, "alice", "correct horse battery");

    assert_eq!(app.handle(request("GET", "/v1/status", None)).status, 401);
    assert_eq!(
        app.handle(authed("GET", "/v1/status", &alice_cookie, "", None))
            .status,
        403
    );
    let status = app.handle(authed("GET", "/v1/status", &root_cookie, "", None));
    assert_eq!(status.status, 200, "{}", status.body);
    let status_value = value(&status);
    assert_eq!(status_value["schema_version"], json!(28));
    assert_eq!(status_value["users_total"], json!(2));
    assert_eq!(status_value["users_stopped"], json!(2));
    assert_eq!(status_value["packages"], json!(0));
    assert_eq!(status_value["queue_pending"], json!([]));
    assert!(status_value["secrets_key_ready"].is_boolean());

    let package = app.handle(authed(
        "POST",
        "/v1/packages",
        &root_cookie,
        &root_csrf,
        Some(r#"{"name":"starter","default_php":"8.2"}"#),
    ));
    assert_eq!(package.status, 201, "{}", package.body);
    let rename = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/rename", alice.id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"new_username":"alice2","confirm":true}"#),
    ));
    assert_eq!(rename.status, 202, "{}", rename.body);
    crate::queue::enqueue(&app.config.run_dir, alice.id).unwrap();

    assert_eq!(
        app.handle(authed("GET", "/v1/jobs", &alice_cookie, "", None))
            .status,
        403
    );
    let jobs = app.handle(authed("GET", "/v1/jobs", &root_cookie, "", None));
    assert_eq!(jobs.status, 200, "{}", jobs.body);
    let jobs_value = value(&jobs);
    assert_eq!(jobs_value["queue_pending"], json!([alice.id]));
    assert_eq!(
        jobs_value["active_rename_jobs"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        jobs_value["active_rename_jobs"][0]["user_id"],
        json!(alice.id)
    );
    assert_eq!(
        jobs_value["active_rename_jobs"][0]["status"],
        json!("pending")
    );

    let status = app.handle(authed("GET", "/v1/status", &root_cookie, "", None));
    let status_value = value(&status);
    assert_eq!(status_value["packages"], json!(1));
    assert_eq!(status_value["queue_pending"], json!([alice.id]));
    assert_eq!(status_value["active_rename_jobs"], json!(1));

    assert_eq!(
        app.handle(authed("GET", "/v1/audit", &alice_cookie, "", None))
            .status,
        403
    );
    let audit = app.handle(authed("GET", "/v1/audit", &root_cookie, "", None));
    assert_eq!(audit.status, 200, "{}", audit.body);
    let entries = value(&audit);
    let actions: Vec<&str> = entries
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["action"].as_str().unwrap())
        .collect();
    assert!(actions.contains(&"package.create"), "{actions:?}");
    assert!(actions.contains(&"user.rename.request"), "{actions:?}");
    let limited = app.handle(authed("GET", "/v1/audit/1", &root_cookie, "", None));
    assert_eq!(limited.status, 200);
    assert_eq!(value(&limited).as_array().unwrap().len(), 1);
    for bad in ["/v1/audit/0", "/v1/audit/1001", "/v1/audit/nope"] {
        assert_eq!(
            app.handle(authed("GET", bad, &root_cookie, "", None))
                .status,
            400,
            "{bad}"
        );
    }
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn root_update_endpoints_queue_check_and_update_job() {
    let mut fixture = fixture("update-api");
    let admin = add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");

    assert_eq!(app.handle(request("GET", "/v1/update", None)).status, 401);
    assert_eq!(
        app.handle(authed("GET", "/v1/update", &alice_cookie, "", None))
            .status,
        403
    );
    let initial = app.handle(authed("GET", "/v1/update", &root_cookie, "", None));
    assert_eq!(initial.status, 200, "{}", initial.body);
    let initial_value = value(&initial);
    assert_eq!(
        initial_value["current_version"],
        json!(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(initial_value["latest_version"], Value::Null);
    assert_eq!(initial_value["update_available"], json!(false));
    assert_eq!(initial_value["check"]["status"], json!("idle"));
    assert_eq!(initial_value["check"]["latest_version"], Value::Null);
    assert_eq!(initial_value["latest_job"], Value::Null);
    assert_eq!(initial_value["logs"], json!([]));

    assert_eq!(
        app.handle(authed(
            "POST",
            "/v1/update/check",
            &alice_cookie,
            &alice_csrf,
            None
        ))
        .status,
        403
    );
    assert_eq!(
        app.handle(authed("POST", "/v1/update/check", &root_cookie, "", None))
            .status,
        403
    );
    let check = app.handle(authed(
        "POST",
        "/v1/update/check",
        &root_cookie,
        &root_csrf,
        None,
    ));
    assert_eq!(check.status, 202, "{}", check.body);
    assert_eq!(value(&check)["status"], json!("pending"));
    assert!(app.config.run_dir.join("queue/update-check.req").exists());
    assert!(app
        .store
        .audit_entries(100)
        .unwrap()
        .iter()
        .any(|entry| entry.action == "update.check.request" && entry.user_id == Some(admin.id)));
    let duplicate_check = app.handle(authed(
        "POST",
        "/v1/update/check",
        &root_cookie,
        &root_csrf,
        None,
    ));
    assert_eq!(duplicate_check.status, 409, "{}", duplicate_check.body);
    let update_during_check = app.handle(authed(
        "POST",
        "/v1/update",
        &root_cookie,
        &root_csrf,
        Some(r#"{"target_version":"99.0.0","confirm":true}"#),
    ));
    assert_eq!(
        update_during_check.status, 409,
        "{}",
        update_during_check.body
    );

    let now = now();
    let claimed = app.store.claim_update_check(now).unwrap().unwrap();
    assert_eq!(claimed.status, "running");
    let completed =
        crate::control::complete_update_check(&mut app.store, &app.config, "99.0.0", now + 1)
            .unwrap();
    assert_eq!(completed.status, "completed");
    assert_eq!(completed.latest_version, "99.0.0");
    assert!(!app.config.run_dir.join("queue/update-check.req").exists());
    let after_check = app.handle(authed("GET", "/v1/update", &root_cookie, "", None));
    let after_check_value = value(&after_check);
    assert_eq!(after_check_value["latest_version"], json!("99.0.0"));
    assert_eq!(after_check_value["update_available"], json!(true));
    assert_eq!(after_check_value["check"]["status"], json!("completed"));

    for invalid in [
        r#"{"target_version":"99.0.0"}"#,
        r#"{"target_version":"99.0.0","confirm":false}"#,
        r#"{"target_version":"bad","confirm":true}"#,
        r#"{"target_version":"99.0.0","confirm":true,"extra":1}"#,
    ] {
        let response = app.handle(authed(
            "POST",
            "/v1/update",
            &root_cookie,
            &root_csrf,
            Some(invalid),
        ));
        assert_eq!(response.status, 400, "{invalid}: {}", response.body);
        assert_eq!(value(&response)["code"], json!("invalid_request"));
    }
    assert_eq!(
        app.handle(authed(
            "POST",
            "/v1/update",
            &alice_cookie,
            &alice_csrf,
            Some(r#"{"target_version":"99.0.0","confirm":true}"#)
        ))
        .status,
        403
    );
    let queued = app.handle(authed(
        "POST",
        "/v1/update",
        &root_cookie,
        &root_csrf,
        Some(r#"{"target_version":"99.0.0","confirm":true}"#),
    ));
    assert_eq!(queued.status, 202, "{}", queued.body);
    let queued_job = value(&queued);
    assert_eq!(queued_job["target_version"], json!("99.0.0"));
    assert_eq!(queued_job["status"], json!("pending"));
    let job_id = queued_job["id"].as_i64().unwrap();
    assert!(app.config.run_dir.join("queue/update.req").exists());
    assert!(app
        .store
        .audit_entries(100)
        .unwrap()
        .iter()
        .any(|entry| entry.action == "update.request" && entry.user_id == Some(admin.id)));

    let duplicate_update = app.handle(authed(
        "POST",
        "/v1/update",
        &root_cookie,
        &root_csrf,
        Some(r#"{"target_version":"99.0.0","confirm":true}"#),
    ));
    assert_eq!(duplicate_update.status, 409, "{}", duplicate_update.body);
    let check_during_update = app.handle(authed(
        "POST",
        "/v1/update/check",
        &root_cookie,
        &root_csrf,
        None,
    ));
    assert_eq!(
        check_during_update.status, 409,
        "{}",
        check_during_update.body
    );

    crate::control::set_update_job_progress(
        &mut app.store,
        job_id,
        "verifying",
        Some(22),
        Some("Verifying release signature"),
        now + 3,
    )
    .unwrap();
    let progress = app.handle(authed("GET", "/v1/update", &root_cookie, "", None));
    let progress_value = value(&progress);
    assert_eq!(progress_value["latest_job"]["id"], json!(job_id));
    assert_eq!(progress_value["latest_job"]["stage"], json!("verifying"));
    assert_eq!(progress_value["latest_job"]["percent"], json!(22));
    assert_eq!(progress_value["latest_job"]["status"], json!("pending"));
    assert_eq!(progress_value["logs"][0]["stage"], json!("verifying"));
    assert_eq!(
        progress_value["logs"][0]["message"],
        json!("Verifying release signature")
    );
}

#[test]
fn openapi_is_valid_and_covers_every_route() {
    let generated = super::openapi::document();
    let spec: Value = serde_json::from_str(generated).unwrap();
    assert_eq!(spec["openapi"], json!("3.0.3"));
    assert_eq!(spec["x-r3panel-schema-version"], json!(28));
    for path in [
        "/v1/health",
        "/v1/openapi.json",
        "/v1/auth/login",
        "/v1/auth/logout",
        "/v1/auth/me",
        "/v1/auth/password",
        "/v1/auth/tokens",
        "/v1/auth/tokens/{token_id}",
        "/v1/adminer/authorize",
        "/v1/files/authorize",
        "/v1/metrics",
        "/v1/metrics/prometheus",
        "/v1/status",
        "/v1/audit",
        "/v1/audit/{limit}",
        "/v1/jobs",
        "/v1/update",
        "/v1/update/check",
        "/v1/packages",
        "/v1/packages/{package_id}",
        "/v1/users",
        "/v1/users/{user_id}/package",
        "/v1/users/{user_id}/limits",
        "/v1/users/{user_id}/bandwidth",
        "/v1/users/{user_id}",
        "/v1/users/{user_id}/actions",
        "/v1/users/{user_id}/rename",
        "/v1/users/{user_id}/keys",
        "/v1/users/{user_id}/keys/{key_id}",
        "/v1/users/{user_id}/databases",
        "/v1/users/{user_id}/databases/{database_id}",
        "/v1/users/{user_id}/databases/{database_id}/password",
        "/v1/users/{user_id}/databases/{database_id}/rotate",
        "/v1/users/{user_id}/databases/{database_id}/backups",
        "/v1/users/{user_id}/databases/{database_id}/backups/{backup_id}",
        "/v1/users/{user_id}/cron",
        "/v1/users/{user_id}/cron/{job_id}",
        "/v1/users/{user_id}/domains",
        "/v1/users/{user_id}/domains/{host}",
        "/v1/users/{user_id}/domains/{host}/verify",
    ] {
        assert!(spec["paths"].get(path).is_some(), "missing {path}");
    }
    for route in super::routes::ROUTES {
        let method = route.method.to_ascii_lowercase();
        assert!(
            spec["paths"][route.path].get(&method).is_some(),
            "missing {} {}",
            route.method,
            route.path
        );
    }
    let metrics = &spec["paths"]["/v1/metrics"]["get"];
    let metrics_security = metrics.get("security").unwrap_or(&spec["security"]);
    assert_eq!(
        metrics_security,
        &json!([{"cookieAuth": []}, {"bearerAuth": []}])
    );
    assert!(metrics["responses"].get("401").is_some());
    assert!(metrics["responses"].get("403").is_some());
    let prometheus = &spec["paths"]["/v1/metrics/prometheus"]["get"];
    assert_eq!(prometheus["security"], json!([]));

    let mut fixture = fixture("openapi");
    let response = fixture.app.handle(request("GET", "/v1/openapi.json", None));
    assert_eq!(response.status, 200);
    assert_eq!(
        value(&response)["info"]["title"],
        json!("r3panel operator API")
    );
}

#[test]
fn client_ip_groups_ipv6_by_64_and_unwraps_mapped_ipv4() {
    let mut request = request("POST", "/v1/auth/login", None);
    let mut set_ip = |value: &str| {
        request.headers.retain(|(name, _)| name != "x-real-ip");
        request
            .headers
            .push(("x-real-ip".to_string(), value.to_string()));
        client_ip(&request)
    };
    assert_eq!(set_ip("203.0.113.5"), "203.0.113.5");
    assert_eq!(set_ip("::ffff:203.0.113.5"), "203.0.113.5");
    assert_eq!(
        set_ip("2001:db8:abcd:1234:aaaa::1"),
        "2001:db8:abcd:1234::/64"
    );
    assert_eq!(
        set_ip("2001:db8:abcd:1234:bbbb::2"),
        "2001:db8:abcd:1234::/64"
    );
    assert_eq!(set_ip("2001:db8:abcd:1235::1"), "2001:db8:abcd:1235::/64");
    assert_eq!(set_ip("not-an-ip"), "local");
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn api_mutation_unknown_and_required_field_probes_from_openapi() {
    let mut fixture = fixture("drift-probes");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");

    let package = app
        .store
        .add_package(
            &crate::packages::PackageFields {
                name: "probe".to_string(),
                quota_mb: 0,
                quota_inodes: 0,
                bandwidth_mb: 0,
                cpu_quota_percent: 0,
                memory_limit_mb: 0,
                io_weight: 0,
                max_processes: 0,
                bandwidth_rate_kbps: 0,
                max_domains: 10,
                max_databases: 10,
                max_ssh_keys: 10,
                max_cron_jobs: 10,
                sftp_enabled: true,
                webdav_enabled: true,
                ssh_shell_enabled: false,
                php_enabled: true,
                php_mode: "shared".to_string(),
                max_apps: 10,
                cron_enabled: true,
                default_php: "8.2".to_string(),
            },
            now(),
        )
        .unwrap();
    let now = now();
    app.store
        .add_domain(
            "shop.example.com",
            alice.id,
            "public_html",
            "8.2",
            &"a".repeat(64),
        )
        .unwrap();
    let parsed_key = crate::keys::parse_public_key(&test_key_line("probe")).unwrap();
    let key = app
        .store
        .add_user_key(
            alice.id,
            "probe",
            &parsed_key.canonical,
            &parsed_key.fingerprint,
            now,
        )
        .unwrap();
    let database = app
        .store
        .add_user_database(alice.id, "alice_probe", now)
        .unwrap();
    let backup = app
        .store
        .add_database_backup(alice.id, database.id, "nightly", 0, "", "recorded", now)
        .unwrap()
        .unwrap();
    let job = app
        .store
        .add_cron_job(alice.id, "*/5 * * * *", "echo probe", true, 60, 128, now)
        .unwrap();
    let probe_app = app
        .store
        .add_app(
            alice.id,
            &store::AppFields {
                name: "probeapp".to_string(),
                runtime: "python".to_string(),
                working_dir: ".".to_string(),
                command: "python3 app.py".to_string(),
                env_json: "{}".to_string(),
                port: Some(3000),
                autostart: true,
                enabled: true,
            },
            now,
        )
        .unwrap();

    let document: Value = serde_json::from_str(super::openapi::document()).unwrap();
    let params = [
        ("{user_id}", alice.id.to_string()),
        ("{package_id}", package.id.to_string()),
        ("{host}", "shop.example.com".to_string()),
        ("{key_id}", key.id.to_string()),
        ("{database_id}", database.id.to_string()),
        ("{backup_id}", backup.id.to_string()),
        ("{job_id}", job.id.to_string()),
        ("{app_id}", probe_app.id.to_string()),
    ];
    let mut probed = 0usize;
    for (template, item) in document["paths"].as_object().unwrap() {
        let Some(schema) = item
            .get("post")
            .or_else(|| item.get("patch"))
            .or_else(|| item.get("put"))
            .and_then(|operation| {
                operation.pointer("/requestBody/content/application~1json/schema")
            })
        else {
            continue;
        };
        let method = if item.get("post").is_some() {
            "POST"
        } else if item.get("patch").is_some() {
            "PATCH"
        } else {
            "PUT"
        };
        let operation = item.get(method.to_ascii_lowercase().as_str()).unwrap();
        let operation_id = operation["operationId"].as_str().unwrap();
        let resolved = match schema["$ref"].as_str() {
            Some(reference) => {
                let name = reference.rsplit('/').next().unwrap();
                &document["components"]["schemas"][name]
            }
            None => schema,
        };
        let mut path = template.clone();
        for (placeholder, value) in &params {
            path = path.replace(placeholder, value);
        }
        let make = |body: &str| {
            let mut request = authed(method, &path, &root_cookie, &root_csrf, Some(body));
            if operation_id == "createUser" {
                request
                    .headers
                    .push(("idempotency-key".to_string(), "probe-create".to_string()));
            }
            request
        };

        let unknown = app.handle(make(r#"{"__unknown_probe__":true}"#));
        assert_eq!(
            unknown.status, 400,
            "{operation_id} accepted unknown field: {}",
            unknown.body
        );
        assert_eq!(
            value(&unknown)["code"],
            json!("invalid_request"),
            "{operation_id} unknown-field error shape"
        );

        let required: Vec<&str> = resolved["required"]
            .as_array()
            .map(|values| values.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if !required.is_empty() {
            let missing = app.handle(make("{}"));
            assert_eq!(
                missing.status, 400,
                "{operation_id} accepted missing required fields {required:?}: {}",
                missing.body
            );
            assert_eq!(
                value(&missing)["code"],
                json!("invalid_request"),
                "{operation_id} missing-required error shape"
            );
        }
        probed += 1;
    }
    assert_eq!(probed, 33, "unexpected mutation request-body count");
}

#[allow(clippy::too_many_arguments)]
fn optional_probe_accepted(
    app: &mut App,
    cookie: &str,
    csrf: &str,
    operation: &str,
    method: &str,
    path: &str,
    body: &Value,
    idempotency: &str,
) -> Value {
    let text = body.to_string();
    let mut request = authed(method, path, cookie, csrf, Some(&text));
    if operation == "createUser" {
        request
            .headers
            .push(("idempotency-key".to_string(), idempotency.to_string()));
    }
    if operation == "restoreUserBackup" {
        let _ = app.store.conn.execute(
            "DELETE FROM account_backups WHERE status IN ('pending', 'running')",
            [],
        );
    }
    let response = app.handle(request);
    assert!(
        (200..300).contains(&response.status),
        "{operation} {method} {path} rejected documented field probe {body}: {} {}",
        response.status,
        response.body
    );
    value(&response)
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn api_documented_optional_fields_are_accepted_from_openapi() {
    use serde_json::Map;

    let mut fixture = fixture("optional-probes");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");

    let package = app
        .store
        .add_package(
            &crate::packages::PackageFields {
                name: "basepkg".to_string(),
                quota_mb: 0,
                quota_inodes: 0,
                bandwidth_mb: 0,
                cpu_quota_percent: 0,
                memory_limit_mb: 0,
                io_weight: 0,
                max_processes: 0,
                bandwidth_rate_kbps: 0,
                max_domains: 10,
                max_databases: 10,
                max_ssh_keys: 10,
                max_cron_jobs: 10,
                sftp_enabled: true,
                webdav_enabled: true,
                ssh_shell_enabled: false,
                php_enabled: true,
                php_mode: "shared".to_string(),
                max_apps: 10,
                cron_enabled: true,
                default_php: "8.2".to_string(),
            },
            now(),
        )
        .unwrap();
    grant_overrides(
        app,
        &alice,
        crate::packages::UserOverrides {
            max_domains: Some(100),
            max_databases: Some(100),
            max_ssh_keys: Some(100),
            max_cron_jobs: Some(100),
            max_apps: Some(100),
            ..Default::default()
        },
    );
    let editable_package = app
        .store
        .add_package(
            &crate::packages::PackageFields {
                name: "optedit".to_string(),
                quota_mb: 512,
                quota_inodes: 1000,
                bandwidth_mb: 1000,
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
            now(),
        )
        .unwrap();
    let now = now();
    app.store
        .add_domain(
            "shop.example.com",
            alice.id,
            "public_html",
            "8.2",
            &"a".repeat(64),
        )
        .unwrap();
    let app_fixture = app
        .store
        .add_app(
            alice.id,
            &store::AppFields {
                name: "probeapp".to_string(),
                runtime: "python".to_string(),
                working_dir: ".".to_string(),
                command: "python3 app.py".to_string(),
                env_json: "{}".to_string(),
                port: Some(3000),
                autostart: true,
                enabled: true,
            },
            now,
        )
        .unwrap();
    let database = app
        .store
        .add_user_database(alice.id, "alice_probe", now)
        .unwrap();
    let job = app
        .store
        .add_cron_job(alice.id, "*/5 * * * *", "echo base", true, 60, 128, now)
        .unwrap();
    let backup = app
        .store
        .create_account_backup(alice.id, "backup", "", now)
        .unwrap();
    app.store
        .complete_account_backup(backup.id, "backups/opt.tar.gz", "", 1, "", now)
        .unwrap();
    let backup_job = app.store.account_backup(backup.id).unwrap().unwrap();

    let document: Value = serde_json::from_str(super::openapi::document()).unwrap();
    let params = [
        ("{user_id}", alice.id.to_string()),
        ("{package_id}", editable_package.id.to_string()),
        ("{host}", "shop.example.com".to_string()),
        ("{database_id}", database.id.to_string()),
        ("{job_id}", job.id.to_string()),
        ("{app_id}", app_fixture.id.to_string()),
    ];

    let mut operations = Vec::new();
    let mut nullable_fields =
        std::collections::BTreeMap::<String, std::collections::BTreeSet<String>>::new();
    for (template, item) in document["paths"].as_object().unwrap() {
        for method in ["post", "patch", "put"] {
            let Some(operation) = item.get(method) else {
                continue;
            };
            let Some(schema) = operation.pointer("/requestBody/content/application~1json/schema")
            else {
                continue;
            };
            let resolved = match schema["$ref"].as_str() {
                Some(reference) => {
                    let name = reference.rsplit('/').next().unwrap();
                    &document["components"]["schemas"][name]
                }
                None => schema,
            };
            let operation_id = operation["operationId"].as_str().unwrap().to_string();
            let required: std::collections::BTreeSet<&str> = resolved["required"]
                .as_array()
                .map(|values| values.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let mut optional = std::collections::BTreeSet::new();
            if let Some(properties) = resolved["properties"].as_object() {
                for (field, shape) in properties {
                    if !required.contains(field.as_str()) {
                        optional.insert(field.clone());
                    }
                    if shape["nullable"].as_bool() == Some(true) {
                        nullable_fields
                            .entry(operation_id.clone())
                            .or_default()
                            .insert(field.clone());
                    }
                }
            }
            if optional.is_empty() {
                continue;
            }
            let mut path = template.clone();
            for (placeholder, value) in &params {
                path = path.replace(placeholder, value);
            }
            operations.push((operation_id, method.to_ascii_uppercase(), path, optional));
        }
    }
    operations.sort_by(|left, right| left.0.cmp(&right.0));

    let mut tested =
        std::collections::BTreeMap::<String, std::collections::BTreeSet<String>>::new();
    for (operation, method, path, optional) in &operations {
        for (index, field) in optional.iter().enumerate() {
            let mut body = Map::new();
            let value = match (operation.as_str(), field.as_str()) {
                ("login", "totp_code") => {
                    body.insert("username".into(), json!("alice"));
                    body.insert("password".into(), json!("correct horse battery"));
                    json!("123456")
                }
                ("markNotificationsRead", _) => match field.as_str() {
                    "id" => json!(1),
                    "all" => json!(true),
                    other => panic!("no optional probe value for markNotificationsRead.{other}"),
                },
                ("createApiToken", _) => {
                    body.insert("name".into(), json!(format!("opt{index}")));
                    body.insert("scopes".into(), json!(["files:read"]));
                    match field.as_str() {
                        "expires_at" => json!(now + 3600),
                        other => panic!("no optional probe value for createApiToken.{other}"),
                    }
                }
                ("createUser", _) => {
                    body.insert("username".into(), json!(format!("opt{index}u")));
                    body.insert("password".into(), json!("opt correct horse battery"));
                    match field.as_str() {
                        "role" => json!("user"),
                        "php" => json!("8.3"),
                        "quota_mb" => json!(128),
                        "display_name" => json!("Option User"),
                        "email" => json!("option@example.com"),
                        "package_id" => json!(package.id),
                        "quota_inodes" => json!(256),
                        "bandwidth_mb" => json!(512),
                        "max_domains" | "max_databases" | "max_ssh_keys" | "max_cron_jobs" => {
                            json!(2)
                        }
                        "allow_weak_password" => json!(true),
                        other => panic!("no optional probe value for createUser.{other}"),
                    }
                }
                ("updateUser", _) => {
                    body.insert("__placeholder".into(), Value::Null);
                    body.remove("__placeholder");
                    match field.as_str() {
                        "password" => json!("alice new correct horse battery"),
                        "role" => json!("user"),
                        "disabled" => json!(false),
                        "display_name" => json!("Alice Probe"),
                        "email" => json!("alice.probe@example.com"),
                        other => panic!("no optional probe value for updateUser.{other}"),
                    }
                }
                ("userAction", _) => {
                    body.insert("action".into(), json!("start"));
                    match field.as_str() {
                        "confirm" => json!(true),
                        "reason" => json!("maintenance"),
                        other => panic!("no optional probe value for userAction.{other}"),
                    }
                }
                ("addUserDatabase", _) => {
                    body.insert("name".into(), json!(format!("opt{index}db")));
                    match field.as_str() {
                        "password_user" => json!(true),
                        other => panic!("no optional probe value for addUserDatabase.{other}"),
                    }
                }
                ("addDatabaseBackup", _) => {
                    body.insert("label".into(), json!(format!("opt{index}")));
                    match field.as_str() {
                        "size_bytes" => json!(1024),
                        "checksum_sha256" => json!("a".repeat(64)),
                        "status" => json!("verified"),
                        other => panic!("no optional probe value for addDatabaseBackup.{other}"),
                    }
                }
                ("addCronJob", _) => {
                    body.insert("schedule".into(), json!("*/5 * * * *"));
                    body.insert("command".into(), json!(format!("echo opt{index}")));
                    match field.as_str() {
                        "enabled" => json!(false),
                        "timeout_seconds" => json!(120),
                        "memory_mb" => json!(64),
                        other => panic!("no optional probe value for addCronJob.{other}"),
                    }
                }
                ("updateCronJob", _) => match field.as_str() {
                    "schedule" => json!("*/10 * * * *"),
                    "command" => json!("echo updated"),
                    "enabled" => json!(false),
                    "timeout_seconds" => json!(120),
                    "memory_mb" => json!(64),
                    other => panic!("no optional probe value for updateCronJob.{other}"),
                },
                ("createUserDomain", _) => {
                    body.insert("host".into(), json!(format!("opt{index}.example.com")));
                    match field.as_str() {
                        "target_kind" => json!("static"),
                        "web_path" => json!("sites/opt"),
                        "php" => json!("8.3"),
                        "php_settings_json" => json!("{\"memory_limit\":\"128M\"}"),
                        "php_extensions_json" => json!("[\"gd\"]"),
                        "spa_fallback" => json!(true),
                        "app_id" => json!(app_fixture.id),
                        "target_port" => json!(3001),
                        "tls_mode" => json!("off"),
                        other => panic!("no optional probe value for createUserDomain.{other}"),
                    }
                }
                ("updateUserDomain", _) => match field.as_str() {
                    "target_kind" => json!("php"),
                    "web_path" => json!("public_html"),
                    "php" => json!("8.2"),
                    "php_settings_json" => json!("{\"max_execution_time\":\"30\"}"),
                    "php_extensions_json" => json!("[\"imagick\"]"),
                    "spa_fallback" => json!(true),
                    "app_id" => json!(app_fixture.id),
                    "target_port" => json!(3002),
                    "tls_mode" => json!("off"),
                    other => panic!("no optional probe value for updateUserDomain.{other}"),
                },
                ("restoreUserBackup", _) => {
                    body.insert("confirm".into(), json!(true));
                    match field.as_str() {
                        "backup_id" => json!(backup_job.id),
                        "archive_path" => json!("backups/import.tar.gz"),
                        other => panic!("no optional probe value for restoreUserBackup.{other}"),
                    }
                }
                ("addPackage", _) => {
                    body.insert("name".into(), json!(format!("opt{index}pkg")));
                    body.insert("default_php".into(), json!("8.2"));
                    match field.as_str() {
                        "quota_mb" => json!(1024),
                        "quota_inodes" => json!(2000),
                        "bandwidth_mb" => json!(5000),
                        "cpu_quota_percent" => json!(100),
                        "memory_limit_mb" => json!(512),
                        "io_weight" => json!(100),
                        "max_processes" => json!(64),
                        "bandwidth_rate_kbps" => json!(256),
                        "max_domains" | "max_databases" | "max_ssh_keys" | "max_cron_jobs" => {
                            json!(2)
                        }
                        "sftp_enabled" | "webdav_enabled" | "php_enabled" | "cron_enabled" => {
                            json!(true)
                        }
                        "ssh_shell_enabled" => json!(false),
                        "php_mode" => json!("isolated"),
                        "max_apps" => json!(3),
                        other => panic!("no optional probe value for addPackage.{other}"),
                    }
                }
                ("updatePackage", _) => match field.as_str() {
                    "name" => json!("optedit2"),
                    "quota_mb" => json!(2048),
                    "quota_inodes" => json!(3000),
                    "bandwidth_mb" => json!(6000),
                    "cpu_quota_percent" => json!(200),
                    "memory_limit_mb" => json!(1024),
                    "io_weight" => json!(200),
                    "max_processes" => json!(128),
                    "bandwidth_rate_kbps" => json!(512),
                    "max_domains" | "max_databases" | "max_ssh_keys" | "max_cron_jobs" => json!(3),
                    "sftp_enabled" | "webdav_enabled" | "php_enabled" | "cron_enabled" => {
                        json!(true)
                    }
                    "ssh_shell_enabled" => json!(false),
                    "php_mode" => json!("shared"),
                    "max_apps" => json!(2),
                    "default_php" => json!("8.2"),
                    other => panic!("no optional probe value for updatePackage.{other}"),
                },
                ("updateUserLimits", _) => match field.as_str() {
                    "quota_mb" => json!(256),
                    "quota_inodes" => json!(512),
                    "bandwidth_mb" => json!(1024),
                    "cpu_quota_percent" => json!(50),
                    "memory_limit_mb" => json!(256),
                    "io_weight" => json!(200),
                    "max_processes" => json!(32),
                    "bandwidth_rate_kbps" => json!(128),
                    "max_domains" | "max_databases" | "max_ssh_keys" | "max_cron_jobs"
                    | "max_apps" => json!(2),
                    "php" => json!("8.3"),
                    "sftp_enabled" | "webdav_enabled" | "php_enabled" | "cron_enabled" => {
                        json!(true)
                    }
                    "ssh_shell_enabled" => json!(false),
                    "php_mode" => json!("isolated"),
                    "clear" => json!(true),
                    other => panic!("no optional probe value for updateUserLimits.{other}"),
                },
                ("createApp", _) => {
                    body.insert("name".into(), json!(format!("optapp{index}")));
                    body.insert("runtime".into(), json!("python"));
                    body.insert("command".into(), json!("python3 app.py"));
                    match field.as_str() {
                        "working_dir" => json!("."),
                        "env_json" => json!("{\"A\":\"B\"}"),
                        "port" => json!(3003),
                        "autostart" => json!(false),
                        "enabled" => json!(false),
                        other => panic!("no optional probe value for createApp.{other}"),
                    }
                }
                ("updateApp", _) => match field.as_str() {
                    "name" => json!(format!("editapp{index}")),
                    "runtime" => json!("node"),
                    "working_dir" => json!("."),
                    "command" => json!("python3 app.py"),
                    "env_json" => json!("{}"),
                    "port" => json!(3004),
                    "autostart" => json!(true),
                    "enabled" => json!(true),
                    other => panic!("no optional probe value for updateApp.{other}"),
                },
                ("requestFileOperation", _) => {
                    body.insert("kind".into(), json!("chmod"));
                    body.insert("path".into(), json!("public_html"));
                    match field.as_str() {
                        "mode" => json!("0644"),
                        other => panic!("no optional probe value for requestFileOperation.{other}"),
                    }
                }
                ("addDomainRoute", _) => {
                    body.insert("path_prefix".into(), json!(format!("/opt{index}-{field}/")));
                    match field.as_str() {
                        "target_kind" => json!("static"),
                        "app_id" => {
                            body.insert("target_kind".into(), json!("app"));
                            json!(app_fixture.id)
                        }
                        "target_port" => {
                            body.insert("target_kind".into(), json!("app"));
                            json!(3005)
                        }
                        "web_path" => {
                            body.insert("target_kind".into(), json!("static"));
                            json!("sites/opt")
                        }
                        other => panic!("no optional probe value for addDomainRoute.{other}"),
                    }
                }
                (operation, field) => panic!("no optional probe handler for {operation}.{field}"),
            };
            body.insert(field.clone(), value);
            let body = Value::Object(body);
            optional_probe_accepted(
                app,
                &root_cookie,
                &root_csrf,
                operation,
                method,
                path,
                &body,
                &format!("opt-{operation}-{index}"),
            );
            tested
                .entry(operation.clone())
                .or_default()
                .insert(field.clone());

            // Nullable documented fields also accept an explicit JSON null.
            if nullable_fields
                .get(operation)
                .is_some_and(|fields| fields.contains(field))
            {
                let mut null_body = body.as_object().unwrap().clone();
                null_body.insert(field.clone(), Value::Null);
                if operation == "createUser" {
                    null_body.insert("username".into(), json!(format!("opt{index}un")));
                }
                if operation == "createApiToken" {
                    null_body.insert("name".into(), json!(format!("optnull{index}")));
                }
                if operation == "createApp" {
                    null_body.insert("name".into(), json!(format!("optapp{index}null")));
                }
                if operation == "createUserDomain" {
                    null_body.insert("host".into(), json!(format!("opt{index}null.example.com")));
                }
                if operation == "addDomainRoute" {
                    null_body.insert(
                        "path_prefix".into(),
                        json!(format!("/opt{index}-{field}-null/")),
                    );
                }
                if matches!(
                    operation.as_str(),
                    "createUserDomain" | "updateUserDomain" | "addDomainRoute"
                ) {
                    if field == "app_id" {
                        null_body.insert("target_port".into(), json!(3005));
                    }
                    if field == "target_port" {
                        null_body.insert("app_id".into(), json!(app_fixture.id));
                    }
                }
                optional_probe_accepted(
                    app,
                    &root_cookie,
                    &root_csrf,
                    operation,
                    method,
                    path,
                    &Value::Object(null_body),
                    &format!("opt-null-{operation}-{index}"),
                );
            }
        }
    }

    // SetUserPackage has a required, nullable package_id: null clears the package.
    optional_probe_accepted(
        app,
        &root_cookie,
        &root_csrf,
        "setUserPackage",
        "POST",
        &format!("/v1/users/{}/package", alice.id),
        &json!({ "package_id": null }),
        "opt-set-package-null",
    );

    let expected: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        operations
            .into_iter()
            .map(|(operation, _, _, optional)| (operation, optional))
            .collect();
    assert_eq!(
        tested, expected,
        "optional-field acceptance probes drifted from OpenAPI"
    );
}

#[test]
fn custom_tls_import_is_validated_sealed_and_owner_scoped() {
    let mut fixture = fixture("custom-tls");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let bob = add_user(&mut fixture.app, "bob", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (_root_cookie, _root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");
    let (bob_cookie, bob_csrf) = login(app, "bob", "correct horse battery");
    let created = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/domains", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"host":"shop.example.com"}"#),
    ));
    assert_eq!(created.status, 201, "{}", created.body);
    let cert = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----";
    let key = "-----BEGIN PRIVATE KEY-----\nBBBB\n-----END PRIVATE KEY-----";
    let body = json!({ "cert_pem": cert, "key_pem": key }).to_string();
    let path = format!("/v1/users/{}/domains/shop.example.com/tls/custom", alice.id);
    let forbidden = app.handle(authed("PUT", &path, &bob_cookie, &bob_csrf, Some(&body)));
    assert_eq!(forbidden.status, 403, "{}", forbidden.body);
    let missing = app.handle(authed("PUT", &path, &alice_cookie, &alice_csrf, Some("{}")));
    assert_eq!(missing.status, 400, "{}", missing.body);
    let partial = app.handle(authed(
        "PUT",
        &path,
        &alice_cookie,
        &alice_csrf,
        Some(&json!({ "cert_pem": cert, "key_pem": "" }).to_string()),
    ));
    assert_eq!(partial.status, 403, "{}", partial.body);
    let stored = app.handle(authed(
        "PUT",
        &path,
        &alice_cookie,
        &alice_csrf,
        Some(&body),
    ));
    assert_eq!(stored.status, 200, "{}", stored.body);
    let stored_value = value(&stored);
    assert_eq!(stored_value["tls_source"], json!("custom"));
    assert_eq!(stored_value["tls_mode"], json!("on"));
    assert_eq!(stored_value["tls_status"], json!("pending"));
    assert!(stored_value.get("cert_pem").is_none());
    assert!(stored_value.get("key_pem").is_none());
    let sealed = app
        .store
        .domain_custom_tls("shop.example.com")
        .unwrap()
        .unwrap();
    assert!(!sealed.ciphertext.contains("CERTIFICATE"));
    assert!(!sealed.ciphertext.contains("PRIVATE"));
    assert_eq!(sealed.nonce.len(), 24);
    let port = app
        .handle(authed(
            "PUT",
            &format!("/v1/users/{}/domains/shop.example.com/tls/custom", bob.id),
            &bob_cookie,
            &bob_csrf,
            Some(&body),
        ))
        .status;
    assert_eq!(port, 404);
    let clear = app.handle(authed(
        "PUT",
        &path,
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"cert_pem":"","key_pem":""}"#),
    ));
    assert_eq!(clear.status, 200, "{}", clear.body);
    assert_eq!(value(&clear)["tls_source"], json!("acme"));
    assert_eq!(value(&clear)["tls_status"], json!("pending"));
    assert!(app
        .store
        .domain_custom_tls("shop.example.com")
        .unwrap()
        .is_none());
    let audit = app.store.audit_entries(100).unwrap();
    assert!(audit
        .iter()
        .any(|entry| entry.action == "domain.tls.custom"));
    assert!(audit
        .iter()
        .any(|entry| entry.action == "domain.tls.custom.clear"));
}

#[test]
fn php_app_workers_deploy_and_diagnostics_are_account_scoped() {
    let mut fixture = fixture("php-app-worker");
    add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let bob = add_user(&mut fixture.app, "bob", "correct horse battery", "user");
    grant_overrides(
        &mut fixture.app,
        &alice,
        crate::packages::UserOverrides {
            max_apps: Some(2),
            ..Default::default()
        },
    );
    grant_overrides(
        &mut fixture.app,
        &bob,
        crate::packages::UserOverrides {
            max_apps: Some(2),
            ..Default::default()
        },
    );
    let app = &mut fixture.app;
    let (_root_cookie, _root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");
    let (bob_cookie, bob_csrf) = login(app, "bob", "correct horse battery");

    let created = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/apps", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"name":"worker","runtime":"php","working_dir":"worker","command":"php worker.php"}"#),
    ));
    assert_eq!(created.status, 201, "{}", created.body);
    let created_value = value(&created);
    let app_id = created_value["id"].as_i64().unwrap();
    assert_eq!(created_value["runtime"], json!("php"));

    let invalid = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/apps", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"name":"bad","runtime":"php","command":"python3 worker.py"}"#),
    ));
    assert_eq!(invalid.status, 400, "{}", invalid.body);

    let python_app = app
        .store
        .add_app(
            alice.id,
            &store::AppFields {
                name: "bot".to_string(),
                runtime: "python".to_string(),
                working_dir: ".".to_string(),
                command: "python3 bot.py".to_string(),
                env_json: "{}".to_string(),
                port: None,
                autostart: true,
                enabled: true,
            },
            now(),
        )
        .unwrap();

    let forbidden = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/apps/{app_id}/diagnostics", alice.id),
        &bob_cookie,
        "",
        None,
    ));
    assert_eq!(forbidden.status, 403);
    let ok = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/apps/{app_id}/diagnostics", alice.id),
        &alice_cookie,
        "",
        None,
    ));
    assert_eq!(ok.status, 200, "{}", ok.body);
    let diagnostic = value(&ok);
    assert_eq!(diagnostic["healthy"], json!(false));
    assert_eq!(diagnostic["status"]["state"], json!("unknown"));
    assert_eq!(diagnostic["restart_policy"], json!("always"));
    assert_eq!(diagnostic["restart_sec"], json!(3));
    assert_eq!(diagnostic["latest_deployment"], Value::Null);

    let deployed = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/apps/{app_id}/actions", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"action":"deploy"}"#),
    ));
    assert_eq!(deployed.status, 200, "{}", deployed.body);
    let deployment = app.store.latest_app_deployment(app_id).unwrap().unwrap();
    assert_eq!(deployment.status, "pending");
    let duplicate = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/apps/{app_id}/actions", alice.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"action":"deploy"}"#),
    ));
    assert_eq!(duplicate.status, 409, "{}", duplicate.body);
    let diagnostics = app.handle(authed(
        "GET",
        &format!("/v1/users/{}/apps/{app_id}/diagnostics", alice.id),
        &alice_cookie,
        "",
        None,
    ));
    assert_eq!(diagnostics.status, 200);
    let diagnostics = value(&diagnostics);
    assert_eq!(diagnostics["latest_deployment"]["status"], json!("pending"));
    assert!(diagnostics["log_path"]
        .as_str()
        .unwrap()
        .ends_with("worker.log"));

    let not_php = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/apps/{}/actions", alice.id, python_app.id),
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"action":"deploy"}"#),
    ));
    assert_eq!(not_php.status, 403, "{}", not_php.body);

    let forbidden_deploy = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/apps/{app_id}/actions", alice.id),
        &bob_cookie,
        &bob_csrf,
        Some(r#"{"action":"deploy"}"#),
    ));
    assert_eq!(forbidden_deploy.status, 403);
}

#[test]
fn totp_enrollment_login_recovery_and_disable_are_session_scoped() {
    let mut fixture = fixture("totp-flow");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (cookie, csrf) = login(app, "alice", "correct horse battery");

    let status = app.handle(authed("GET", "/v1/auth/totp", &cookie, "", None));
    assert_eq!(status.status, 200);
    let status = value(&status);
    assert_eq!(status["enabled"], json!(false));
    assert_eq!(status["pending"], json!(false));

    let setup = app.handle(authed(
        "POST",
        "/v1/auth/totp/setup",
        &cookie,
        &csrf,
        Some("{}"),
    ));
    assert_eq!(setup.status, 200, "{}", setup.body);
    let setup = value(&setup);
    let secret = crate::totp::decode_base32(setup["secret"].as_str().unwrap()).unwrap();
    assert!(setup["otpauth_uri"]
        .as_str()
        .unwrap()
        .starts_with("otpauth://totp/r3panel:alice?"));

    let invalid = app.handle(authed(
        "POST",
        "/v1/auth/totp/enable",
        &cookie,
        &csrf,
        Some(r#"{"code":"000000"}"#),
    ));
    assert_eq!(invalid.status, 400);

    let enable_code = crate::totp::totp_at(&secret, now() as u64, 6);
    let enabled = app.handle(authed(
        "POST",
        "/v1/auth/totp/enable",
        &cookie,
        &csrf,
        Some(&json!({ "code": enable_code }).to_string()),
    ));
    assert_eq!(enabled.status, 200, "{}", enabled.body);
    let recovery = value(&enabled)["recovery_codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert_eq!(recovery.len(), 8);

    let status = app.handle(authed("GET", "/v1/auth/totp", &cookie, "", None));
    let status = value(&status);
    assert_eq!(status["enabled"], json!(true));
    assert_eq!(status["recovery_codes_remaining"], json!(8));

    // Password alone no longer creates a session while TOTP is enabled.
    let missing = app.handle(request(
        "POST",
        "/v1/auth/login",
        Some(r#"{"username":"alice","password":"correct horse battery"}"#),
    ));
    assert_eq!(missing.status, 401);
    assert_eq!(value(&missing)["code"], json!("totp_required"));
    assert!(missing.set_cookie.is_none());

    // A future time step verifies against the stored secret directly.
    let future = now() + 30;
    let future_code = crate::totp::totp_at(&secret, future as u64, 6);
    assert!(crate::control::verify_totp(
        &mut app.store,
        &app.config,
        alice.id,
        &future_code,
        future
    )
    .unwrap());

    // Recovery codes are single-use login factors.
    let login_body = json!({
        "username": "alice",
        "password": "correct horse battery",
        "totp_code": recovery[0],
    });
    let logged_in = app.handle(request(
        "POST",
        "/v1/auth/login",
        Some(&login_body.to_string()),
    ));
    assert_eq!(logged_in.status, 200, "{}", logged_in.body);
    let reused = app.handle(request(
        "POST",
        "/v1/auth/login",
        Some(&login_body.to_string()),
    ));
    assert_eq!(reused.status, 401);

    let wrong_password = app.handle(authed(
        "POST",
        "/v1/auth/totp/disable",
        &cookie,
        &csrf,
        Some(&json!({"password": "wrong password", "code": recovery[1]}).to_string()),
    ));
    assert_eq!(wrong_password.status, 400);
    let disabled = app.handle(authed(
        "POST",
        "/v1/auth/totp/disable",
        &cookie,
        &csrf,
        Some(&json!({"password": "correct horse battery", "code": recovery[1]}).to_string()),
    ));
    assert_eq!(disabled.status, 200, "{}", disabled.body);
    let status = app.handle(authed("GET", "/v1/auth/totp", &cookie, "", None));
    assert_eq!(value(&status)["enabled"], json!(false));
    let plain = app.handle(request(
        "POST",
        "/v1/auth/login",
        Some(r#"{"username":"alice","password":"correct horse battery"}"#),
    ));
    assert_eq!(plain.status, 200);
}

#[test]
fn suspension_blocks_access_and_notifications_are_scoped_and_markable() {
    let mut fixture = fixture("suspend-notifications");
    let admin = add_user(&mut fixture.app, "admin", "correct horse battery", "root");
    let alice = add_user(&mut fixture.app, "alice", "correct horse battery", "user");
    let _bob = add_user(&mut fixture.app, "bob", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");
    let (alice_cookie, _alice_csrf) = login(app, "alice", "correct horse battery");
    let (bob_cookie, bob_csrf) = login(app, "bob", "correct horse battery");

    let forbidden = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/actions", alice.id),
        &bob_cookie,
        &bob_csrf,
        Some(r#"{"action":"suspend","reason":"no"}"#),
    ));
    assert_eq!(forbidden.status, 403);

    let suspended = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/actions", alice.id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"action":"suspend","reason":"abuse report"}"#),
    ));
    assert_eq!(suspended.status, 200, "{}", suspended.body);
    let suspended_value = value(&suspended);
    assert_eq!(suspended_value["state"], json!("suspended"));
    assert_eq!(suspended_value["suspended_reason"], json!("abuse report"));
    assert!(suspended_value["suspended_at"].as_i64().unwrap() > 0);
    for action in ["start", "stop"] {
        let bypass = app.handle(authed(
            "POST",
            &format!("/v1/users/{}/actions", alice.id),
            &root_cookie,
            &root_csrf,
            Some(&json!({ "action": action }).to_string()),
        ));
        assert_eq!(bypass.status, 403, "{}", bypass.body);
        assert_eq!(value(&bypass)["code"], json!("forbidden"));
    }

    // Existing sessions and fresh logins fail closed while suspended.
    let me = app.handle(authed("GET", "/v1/auth/me", &alice_cookie, "", None));
    assert_eq!(me.status, 401);
    let login_attempt = app.handle(request(
        "POST",
        "/v1/auth/login",
        Some(r#"{"username":"alice","password":"correct horse battery"}"#),
    ));
    assert_eq!(login_attempt.status, 401);

    let resumed = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/actions", alice.id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"action":"resume"}"#),
    ));
    assert_eq!(resumed.status, 200, "{}", resumed.body);
    let resumed_value = value(&resumed);
    assert_eq!(resumed_value["state"], json!("stopped"));
    assert_eq!(resumed_value["suspended_at"], Value::Null);
    assert_eq!(resumed_value["suspended_reason"], json!(""));

    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");
    let notifications = app.handle(authed(
        "GET",
        "/v1/auth/notifications",
        &alice_cookie,
        "",
        None,
    ));
    assert_eq!(notifications.status, 200);
    let items = value(&notifications);
    let items = items.as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert!(items
        .iter()
        .any(|item| item["message"].as_str().unwrap().contains("suspended")));
    let first_id = items[0]["id"].as_i64().unwrap();

    let forbidden_read = app.handle(authed(
        "POST",
        "/v1/auth/notifications/read",
        &bob_cookie,
        &bob_csrf,
        Some(&json!({"id": first_id}).to_string()),
    ));
    assert_eq!(forbidden_read.status, 200);
    assert_eq!(value(&forbidden_read)["updated"], json!(0));

    let empty = app.handle(authed(
        "POST",
        "/v1/auth/notifications/read",
        &alice_cookie,
        &alice_csrf,
        Some("{}"),
    ));
    assert_eq!(empty.status, 400);

    let read_one = app.handle(authed(
        "POST",
        "/v1/auth/notifications/read",
        &alice_cookie,
        &alice_csrf,
        Some(&json!({"id": first_id}).to_string()),
    ));
    assert_eq!(read_one.status, 200);
    assert_eq!(value(&read_one)["updated"], json!(1));
    let read_all = app.handle(authed(
        "POST",
        "/v1/auth/notifications/read",
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"all":true}"#),
    ));
    assert_eq!(read_all.status, 200);
    assert_eq!(value(&read_all)["updated"], json!(1));
    let after = app.handle(authed(
        "GET",
        "/v1/auth/notifications",
        &alice_cookie,
        "",
        None,
    ));
    assert!(value(&after)
        .as_array()
        .unwrap()
        .iter()
        .all(|item| !item["read_at"].is_null()));

    // The last active root cannot be suspended.
    let last_root = app.handle(authed(
        "POST",
        &format!("/v1/users/{}/actions", admin.id),
        &root_cookie,
        &root_csrf,
        Some(r#"{"action":"suspend","reason":"lockout"}"#),
    ));
    assert_eq!(last_root.status, 403, "{}", last_root.body);
}
