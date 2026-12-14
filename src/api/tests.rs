use super::*;
use std::fs;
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
    fs::create_dir_all(root.join("tenants")).unwrap();
    fs::create_dir_all(root.join("run")).unwrap();
    let config = root.join("r3panel.conf");
    fs::write(
        &config,
        format!(
            "state_dir = {}\ntenant_root = {}\nrun_dir = {}\nnginx_map = {}\nquota_backend = none\n",
            root.join("state").display(),
            root.join("tenants").display(),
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

fn user(app: &mut App, name: &str, password: &str, role: &str) -> User {
    let hash = auth::hash_password(password).unwrap();
    app.store.create_user(name, &hash, role, now()).unwrap()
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

#[test]
fn login_sessions_and_csrf() {
    let mut fixture = fixture("auth");
    user(&mut fixture.app, "admin", "correct horse battery", "root");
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
        "/v1/tenants",
        &cookie,
        "",
        Some(r#"{"username":"shop"}"#),
    ));
    assert_eq!(no_csrf.status, 403);
    assert_eq!(value(&no_csrf)["code"], json!("csrf"));

    let logout = app.handle(authed("POST", "/v1/auth/logout", &cookie, &csrf, None));
    assert_eq!(logout.status, 200);
    let after = app.handle(authed("GET", "/v1/auth/me", &cookie, "", None));
    assert_eq!(after.status, 401);
}

#[test]
fn tenant_provisioning_is_idempotent_and_scoped() {
    let mut fixture = fixture("tenants");
    user(&mut fixture.app, "admin", "correct horse battery", "root");
    user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");

    let mut create = authed(
        "POST",
        "/v1/tenants",
        &root_cookie,
        &root_csrf,
        Some(r#"{"username":"shop","quota_mb":512}"#),
    );
    create
        .headers
        .push(("idempotency-key".to_string(), "k1".to_string()));
    let created = app.handle(create.clone());
    assert_eq!(created.status, 201, "{}", created.body);
    let first = value(&created);
    let replay = app.handle(create);
    assert_eq!(replay.status, 201);
    assert_eq!(value(&replay), first);

    let mut second_request = authed(
        "POST",
        "/v1/tenants",
        &root_cookie,
        &root_csrf,
        Some(r#"{"username":"blog"}"#),
    );
    second_request
        .headers
        .push(("idempotency-key".to_string(), "k2".to_string()));
    let second = app.handle(second_request);
    assert_eq!(second.status, 201);
    let second_id = value(&second)["id"].as_i64().unwrap();
    app.store
        .grant_tenant("alice", first["id"].as_i64().unwrap())
        .unwrap();

    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");
    let list = app.handle(authed("GET", "/v1/tenants", &alice_cookie, "", None));
    assert_eq!(list.status, 200);
    assert_eq!(value(&list).as_array().unwrap().len(), 1);
    assert_eq!(value(&list)[0]["id"], first["id"]);

    let forbidden = app.handle(authed(
        "GET",
        &format!("/v1/tenants/{second_id}"),
        &alice_cookie,
        "",
        None,
    ));
    assert_eq!(forbidden.status, 403);

    let cannot_create = app.handle(authed(
        "POST",
        "/v1/tenants",
        &alice_cookie,
        &alice_csrf,
        Some(r#"{"username":"nope"}"#),
    ));
    assert_eq!(cannot_create.status, 403);
}

#[test]
fn domains_follow_tenant_scope() {
    let mut fixture = fixture("domains");
    user(&mut fixture.app, "admin", "correct horse battery", "root");
    user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");

    let mut create = authed(
        "POST",
        "/v1/tenants",
        &root_cookie,
        &root_csrf,
        Some(r#"{"username":"shop"}"#),
    );
    create
        .headers
        .push(("idempotency-key".to_string(), "d1".to_string()));
    let created = app.handle(create);
    assert_eq!(created.status, 201, "{}", created.body);
    let tenant_id = value(&created)["id"].as_i64().unwrap();
    app.store.grant_tenant("alice", tenant_id).unwrap();

    let added = app.handle(authed(
        "POST",
        "/v1/domains",
        &root_cookie,
        &root_csrf,
        Some(&format!(
            r#"{{"tenant_id":{tenant_id},"host":"Shop.Example.COM"}}"#
        )),
    ));
    assert_eq!(added.status, 201, "{}", added.body);
    assert_eq!(value(&added)["host"], json!("shop.example.com"));

    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");
    let list = app.handle(authed("GET", "/v1/domains", &alice_cookie, "", None));
    assert_eq!(value(&list).as_array().unwrap().len(), 1);

    let verify = app.handle(authed(
        "POST",
        "/v1/domains/shop.example.com/verify",
        &alice_cookie,
        &alice_csrf,
        None,
    ));
    assert_eq!(verify.status, 200);
    assert_eq!(value(&verify)["queued"], json!(true));

    let removed = app.handle(authed(
        "DELETE",
        "/v1/domains/shop.example.com",
        &alice_cookie,
        &alice_csrf,
        None,
    ));
    assert_eq!(removed.status, 200);
    let list = app.handle(authed("GET", "/v1/domains", &alice_cookie, "", None));
    assert_eq!(value(&list).as_array().unwrap().len(), 0);
}

#[test]
fn password_change_keeps_current_session_and_revokes_others() {
    let mut fixture = fixture("password");
    user(&mut fixture.app, "admin", "correct horse battery", "root");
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
    assert_eq!(value(&wrong)["code"], json!("invalid_password"));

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
    assert_eq!(
        app.handle(request(
            "POST",
            "/v1/auth/login",
            Some(r#"{"username":"admin","password":"correct horse battery"}"#),
        ))
        .status,
        401
    );
    login(app, "admin", "new correct horse battery");
}

#[test]
fn root_manages_users_and_assignments() {
    let mut fixture = fixture("users");
    user(&mut fixture.app, "admin", "correct horse battery", "root");
    user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    let tenant = app
        .store
        .add_tenant(
            &store::NewTenant {
                username: "shop".to_string(),
                php: "8.2".to_string(),
                quota_mb: 0,
            },
            now(),
            30_000,
            Path::new("/srv/r3panel"),
        )
        .unwrap();
    let (root_cookie, root_csrf) = login(app, "admin", "correct horse battery");

    let created = app.handle(authed(
        "POST",
        "/v1/users",
        &root_cookie,
        &root_csrf,
        Some(r#"{"username":"bob","password":"bob correct horse battery"}"#),
    ));
    assert_eq!(created.status, 201, "{}", created.body);
    assert_eq!(value(&created)["role"], json!("user"));

    let duplicate = app.handle(authed(
        "POST",
        "/v1/users",
        &root_cookie,
        &root_csrf,
        Some(r#"{"username":"bob","password":"bob correct horse battery"}"#),
    ));
    assert_eq!(duplicate.status, 409);

    let list = app.handle(authed("GET", "/v1/users", &root_cookie, "", None));
    assert_eq!(value(&list).as_array().unwrap().len(), 3);

    let granted = app.handle(authed(
        "PUT",
        &format!("/v1/users/bob/tenants/{}", tenant.id),
        &root_cookie,
        &root_csrf,
        None,
    ));
    assert_eq!(granted.status, 200, "{}", granted.body);
    let bob = app.handle(authed("GET", "/v1/users/bob", &root_cookie, "", None));
    assert_eq!(value(&bob)["tenants"], json!([tenant.id]));

    let revoked = app.handle(authed(
        "DELETE",
        &format!("/v1/users/bob/tenants/{}", tenant.id),
        &root_cookie,
        &root_csrf,
        None,
    ));
    assert_eq!(revoked.status, 200);
    let bob = app.handle(authed("GET", "/v1/users/bob", &root_cookie, "", None));
    assert_eq!(value(&bob)["tenants"], json!([]));

    let disabled = app.handle(authed(
        "PATCH",
        "/v1/users/bob",
        &root_cookie,
        &root_csrf,
        Some(r#"{"disabled":true}"#),
    ));
    assert_eq!(disabled.status, 200);
    assert_eq!(
        app.handle(request(
            "POST",
            "/v1/auth/login",
            Some(r#"{"username":"bob","password":"bob correct horse battery"}"#),
        ))
        .status,
        401
    );

    let last_root = app.handle(authed(
        "PATCH",
        "/v1/users/admin",
        &root_cookie,
        &root_csrf,
        Some(r#"{"role":"user"}"#),
    ));
    assert_eq!(last_root.status, 409);

    let (alice_cookie, alice_csrf) = login(app, "alice", "correct horse battery");
    assert_eq!(
        app.handle(authed("GET", "/v1/users", &alice_cookie, "", None))
            .status,
        403
    );
    assert_eq!(
        app.handle(authed(
            "DELETE",
            &format!("/v1/users/bob/tenants/{}", tenant.id),
            &alice_cookie,
            &alice_csrf,
            None,
        ))
        .status,
        403
    );
}

#[test]
fn metrics_are_root_only_and_count_active_throttles() {
    let mut fixture = fixture("metrics");
    user(&mut fixture.app, "admin", "correct horse battery", "root");
    user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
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

    let response = app.handle(authed("GET", "/v1/metrics", &root_cookie, "", None));
    assert_eq!(response.status, 200, "{}", response.body);
    let body = value(&response);
    assert_eq!(body["window_seconds"], json!(LOGIN_WINDOW));
    assert_eq!(body["username"]["limit"], json!(LOGIN_ATTEMPTS));
    assert_eq!(body["username"]["tracked"], json!(2));
    assert_eq!(body["username"]["blocked"], json!(1));
    assert_eq!(body["username"]["failures"], json!(11));
    assert_eq!(body["ip"]["limit"], json!(LOGIN_IP_ATTEMPTS));
    assert_eq!(body["ip"]["tracked"], json!(1));
    assert_eq!(body["ip"]["blocked"], json!(1));
    assert_eq!(body["ip"]["failures"], json!(30));

    let (alice_cookie, _) = login(app, "alice", "correct horse battery");
    assert_eq!(
        app.handle(authed("GET", "/v1/metrics", &alice_cookie, "", None))
            .status,
        403
    );

    let prometheus = app.handle(request("GET", "/v1/metrics/prometheus", None));
    assert_eq!(prometheus.status, 200);
    assert_eq!(
        prometheus.content_type,
        Some("text/plain; version=0.0.4; charset=utf-8")
    );
    for line in [
        "r3panel_login_throttle_window_seconds 900",
        "r3panel_login_throttle_limit{scope=\"username\"} 10",
        "r3panel_login_throttle_tracked{scope=\"username\"} 2",
        "r3panel_login_throttle_blocked{scope=\"username\"} 1",
        "r3panel_login_throttle_failures{scope=\"ip\"} 30",
    ] {
        assert!(prometheus.body.contains(line), "missing {line}");
    }
}

#[test]
fn adminer_authorize_checks_session_and_tenant_assignment() {
    let mut fixture = fixture("adminer");
    user(&mut fixture.app, "admin", "correct horse battery", "root");
    user(&mut fixture.app, "alice", "correct horse battery", "user");
    let app = &mut fixture.app;
    let first = app
        .store
        .add_tenant(
            &store::NewTenant {
                username: "shop".to_string(),
                php: "8.2".to_string(),
                quota_mb: 0,
            },
            now(),
            30_000,
            Path::new("/srv/r3panel"),
        )
        .unwrap();
    let second = app
        .store
        .add_tenant(
            &store::NewTenant {
                username: "blog".to_string(),
                php: "8.2".to_string(),
                quota_mb: 0,
            },
            now(),
            30_001,
            Path::new("/srv/r3panel"),
        )
        .unwrap();
    app.store.grant_tenant("alice", first.id).unwrap();

    let with_uri = |cookie: &str, uri: &str| {
        let mut request = authed("GET", "/v1/adminer/authorize", cookie, "", None);
        request
            .headers
            .push(("x-original-uri".to_string(), uri.to_string()));
        request
    };
    let (root_cookie, _) = login(app, "admin", "correct horse battery");
    let (alice_cookie, _) = login(app, "alice", "correct horse battery");
    assert_eq!(
        app.handle(with_uri(&root_cookie, &format!("/adminer/{}/", first.id)))
            .status,
        204
    );
    assert_eq!(
        app.handle(with_uri(&alice_cookie, &format!("/adminer/{}/", first.id)))
            .status,
        204
    );
    assert_eq!(
        app.handle(with_uri(&alice_cookie, &format!("/adminer/{}/", second.id)))
            .status,
        403
    );
    assert_eq!(
        app.handle(with_uri("", &format!("/adminer/{}/", first.id)))
            .status,
        401
    );
    assert_eq!(
        app.handle(with_uri(&root_cookie, "/adminer/not-an-id/"))
            .status,
        404
    );
}

#[test]
fn openapi_is_valid_and_covers_every_route() {
    let spec: Value = serde_json::from_str(OPENAPI).unwrap();
    assert_eq!(spec["openapi"], json!("3.0.3"));
    for path in [
        "/v1/health",
        "/v1/openapi.json",
        "/v1/auth/login",
        "/v1/auth/logout",
        "/v1/auth/me",
        "/v1/auth/password",
        "/v1/adminer/authorize",
        "/v1/metrics",
        "/v1/metrics/prometheus",
        "/v1/users",
        "/v1/users/{username}",
        "/v1/users/{username}/tenants/{tenant_id}",
        "/v1/tenants",
        "/v1/tenants/{tenant_id}",
        "/v1/tenants/{tenant_id}/actions",
        "/v1/domains",
        "/v1/domains/{host}",
        "/v1/domains/{host}/verify",
    ] {
        assert!(spec["paths"].get(path).is_some(), "missing {path}");
    }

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
fn ip_login_throttle_is_enforced() {
    let mut fixture = fixture("ip-throttle");
    user(&mut fixture.app, "admin", "correct horse battery", "root");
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
    let response = app.handle(allowed);
    assert_eq!(response.status, 200, "{}", response.body);
}

#[test]
fn login_throttle_returns_429_and_is_cleared_by_success() {
    let mut fixture = fixture("throttle");
    user(&mut fixture.app, "admin", "correct horse battery", "root");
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
    assert_eq!(value(&blocked)["code"], json!("rate_limited"));

    app.store
        .prune_login_throttle(now() + LOGIN_WINDOW + 1)
        .unwrap();
    let (_, _) = login(app, "admin", "correct horse battery");
    assert!(!app
        .store
        .login_blocked("admin", now(), LOGIN_WINDOW, LOGIN_ATTEMPTS)
        .unwrap());
}
