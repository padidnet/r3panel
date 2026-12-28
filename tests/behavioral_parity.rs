//! Golden-state parity across API, CLI and TUI adapters.
//!
//! Each surface starts from an identical fresh state DB and executes the same
//! high-value mutation sequence. Normalized SQLite rows, audit records, queue
//! ids and selected presenter/read JSON must match.
//!
//! Normalization is intentionally narrow and documented in
//! `docs/deployment.md`: fixture absolute roots become `<ROOT>`; timestamps,
//! audit row id/ts/actor, random domain verification tokens/TXT values and
//! password/secret hashes are ignored; audit rows compare action, target and
//! detail because local CLI/TUI mutations have no authenticated API actor.
//! Everything else is compared verbatim.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use r3panel::api::App;
use r3panel::http::Request;
use r3panel::packages::PackageFields;
use r3panel::store::{self, NewUser};
use r3panel::tui::apply::apply_effect;
use r3panel::tui::model::{load, Effect, TuiState};
use r3panel::{auth, config};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

const KEY_LINE: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMQGMOBDD8CX7sPw+jpllYLxVjEUUYDt6JElenNBXORX laptop";
const CHECKSUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const PASSWORD: &str = "carol correct horse battery";
const NEW_PASSWORD: &str = "carol new correct horse battery";

struct Fixture {
    root: PathBuf,
    config_path: PathBuf,
    config: config::Config,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("r3panel-parity-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("state")).unwrap();
        fs::create_dir_all(root.join("homes")).unwrap();
        fs::create_dir_all(root.join("run")).unwrap();
        let config_path = root.join("r3panel.conf");
        fs::write(
            &config_path,
            format!(
                "state_dir = {}\nuser_root = {}\nrun_dir = {}\nnginx_map = {}\nphp_versions = 8.2,8.3\nquota_backend = none\nssh_password_auth = false\n",
                root.join("state").display(),
                root.join("homes").display(),
                root.join("run").display(),
                root.join("map").display()
            ),
        )
        .unwrap();
        let config = config::Config::load(&config_path).unwrap();
        let mut store = store::Store::open(&config.state_dir.join("state.db")).unwrap();
        store.migrate().unwrap();
        let hash = auth::hash_password("admin correct horse battery").unwrap();
        store
            .add_user(
                &NewUser {
                    username: "admin".to_string(),
                    display_name: String::new(),
                    email: String::new(),
                    role: "root".to_string(),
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
            .set_state(30_000, r3panel::hosting::State::Stopped, 1)
            .unwrap();
        if name == "api" {
            let token = auth::new_token().unwrap();
            let csrf = auth::new_csrf().unwrap();
            let now = r3panel::system::now();
            store
                .create_session(
                    30_000,
                    &auth::token_hash(&token),
                    &csrf,
                    now,
                    now + auth::IDLE_SECONDS,
                    now + auth::ABSOLUTE_SECONDS,
                )
                .unwrap();
            fs::write(
                root.join("api-session"),
                format!("{token}\n{}", auth::hex(&csrf)),
            )
            .unwrap();
        }
        Self {
            root,
            config_path,
            config,
        }
    }

    fn database(&self) -> PathBuf {
        self.config.state_dir.join("state.db")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn package_fields(quota_mb: u64) -> PackageFields {
    PackageFields {
        name: "starter".to_string(),
        quota_mb,
        quota_inodes: 5000,
        bandwidth_mb: 20_000,
        cpu_quota_percent: 100,
        memory_limit_mb: 512,
        io_weight: 100,
        max_processes: 64,
        bandwidth_rate_kbps: 256,
        max_domains: 4,
        max_databases: 4,
        max_ssh_keys: 4,
        max_cron_jobs: 4,
        sftp_enabled: true,
        webdav_enabled: true,
        ssh_shell_enabled: false,
        php_enabled: true,
        php_mode: "shared".to_string(),
        max_apps: 0,
        cron_enabled: true,
        default_php: "8.2".to_string(),
    }
}

fn api_request(
    app: &mut App,
    cookie: &str,
    csrf: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let body = body.map(|value| value.to_string());
    let mut headers = vec![("content-type".to_string(), "application/json".to_string())];
    if let Some(body) = &body {
        headers.push(("content-length".to_string(), body.len().to_string()));
    }
    if !cookie.is_empty() {
        headers.push(("cookie".to_string(), cookie.to_string()));
    }
    if !csrf.is_empty() {
        headers.push(("x-csrf-token".to_string(), csrf.to_string()));
    }
    if method == "POST" && path == "/v1/users" {
        headers.push(("idempotency-key".to_string(), "parity-carol".to_string()));
    }
    let response = app.handle(Request {
        method: method.to_string(),
        path: path.to_string(),
        headers,
        body: body.unwrap_or_default().into_bytes(),
    });
    let value = serde_json::from_str(&response.body).unwrap_or(Value::Null);
    (response.status, value)
}

fn expect_ok(status: u16, value: &Value, label: &str) -> Value {
    assert!(
        (200..300).contains(&status),
        "{label}: unexpected status {status}: {value}"
    );
    value.clone()
}

fn cli_json(fixture: &Fixture, args: &[&str], stdin: Option<&str>) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_r3panel"));
    command
        .arg("--config")
        .arg(&fixture.config_path)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn().unwrap();
    if let Some(input) = stdin {
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "CLI {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    serde_json::from_str(text.trim()).unwrap_or_else(|error| {
        panic!("CLI {args:?} did not emit JSON ({error}): {text:?}");
    })
}

fn tui_apply(fixture: &Fixture, store: &mut store::Store, state: &mut TuiState, effect: Effect) {
    let label = format!("{effect:?}");
    apply_effect(store, &fixture.config, state, effect);
    if let Some(message) = &state.message {
        assert!(
            !message.error,
            "TUI effect {label} failed: {}",
            message.text
        );
    }
}

struct ApiRun {
    fixture: Fixture,
    app: App,
    cookie: String,
    package_json: Value,
    user_json: Value,
    cron_json: Value,
}

fn run_api() -> ApiRun {
    let fixture = Fixture::new("api");
    let session = fs::read_to_string(fixture.root.join("api-session")).unwrap();
    let mut lines = session.lines();
    let token = lines.next().unwrap();
    let csrf = lines.next().unwrap().to_string();
    let cookie = format!("{}={token}", auth::SESSION_COOKIE);
    let mut app = App::open(&fixture.config_path).unwrap();

    let (status, package) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "POST",
        "/v1/packages",
        Some(json!({
            "name":"starter","quota_mb":1024,"quota_inodes":5000,"bandwidth_mb":20000,
            "cpu_quota_percent":100,"memory_limit_mb":512,"io_weight":100,"max_processes":64,"bandwidth_rate_kbps":256,
            "max_domains":4,"max_databases":4,"max_ssh_keys":4,"max_cron_jobs":4,"default_php":"8.2"
        })),
    );
    let package = expect_ok(status, &package, "api package add");
    let package_id = package["id"].as_i64().unwrap();

    let (status, user) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "POST",
        "/v1/users",
        Some(json!({
            "username":"carol","display_name":"Carol","password":PASSWORD,
            "role":"user","package_id":package_id
        })),
    );
    let user = expect_ok(status, &user, "api user add");
    let user_id = user["id"].as_i64().unwrap();

    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "PATCH",
        &format!("/v1/users/{user_id}"),
        Some(json!({"display_name":"Carol Team"})),
    );
    expect_ok(status, &value, "api display name");
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "PATCH",
        &format!("/v1/users/{user_id}"),
        Some(json!({"email":"carol@example.com"})),
    );
    expect_ok(status, &value, "api email");
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "PATCH",
        &format!("/v1/users/{user_id}"),
        Some(json!({"role":"root"})),
    );
    expect_ok(status, &value, "api role");
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "PATCH",
        &format!("/v1/users/{user_id}"),
        Some(json!({"disabled":true})),
    );
    expect_ok(status, &value, "api disable");
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "PATCH",
        &format!("/v1/users/{user_id}"),
        Some(json!({"disabled":false})),
    );
    expect_ok(status, &value, "api enable");
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "PATCH",
        &format!("/v1/users/{user_id}"),
        Some(json!({"password":NEW_PASSWORD})),
    );
    expect_ok(status, &value, "api password");

    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "PATCH",
        &format!("/v1/users/{user_id}/limits"),
        Some(
            json!({"quota_mb":2048,"quota_inodes":9000,"max_domains":2,"cpu_quota_percent":50,"memory_limit_mb":256,"io_weight":200,"max_processes":32,"bandwidth_rate_kbps":128}),
        ),
    );
    expect_ok(status, &value, "api overrides");
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "POST",
        &format!("/v1/users/{user_id}/package"),
        Some(json!({"package_id":null})),
    );
    expect_ok(status, &value, "api clear package");
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "POST",
        &format!("/v1/users/{user_id}/package"),
        Some(json!({"package_id":package_id})),
    );
    expect_ok(status, &value, "api assign package");
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "PATCH",
        &format!("/v1/packages/{package_id}"),
        Some(json!({"quota_mb":4096})),
    );
    expect_ok(status, &value, "api package update");

    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "POST",
        &format!("/v1/users/{user_id}/domains"),
        Some(json!({"host":"shop.example.com","web_path":"sites/shop","php":"8.2"})),
    );
    expect_ok(status, &value, "api domain add");
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "PATCH",
        &format!("/v1/users/{user_id}/domains/shop.example.com"),
        Some(json!({"web_path":"public_html","php":"8.3"})),
    );
    expect_ok(status, &value, "api domain update");
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "POST",
        &format!("/v1/users/{user_id}/domains/shop.example.com/verify"),
        None,
    );
    expect_ok(status, &value, "api domain verify");

    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "POST",
        &format!("/v1/users/{user_id}/keys"),
        Some(json!({"name":"laptop","public_key":KEY_LINE})),
    );
    expect_ok(status, &value, "api key add");

    let (status, db) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "POST",
        &format!("/v1/users/{user_id}/databases"),
        Some(json!({"name":"shopdb","password_user":false})),
    );
    let db = expect_ok(status, &db, "api database add");
    let database_id = db["id"].as_i64().unwrap();
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "POST",
        &format!("/v1/users/{user_id}/databases/{database_id}/backups"),
        Some(
            json!({"label":"nightly","size_bytes":1234,"checksum_sha256":CHECKSUM,"status":"verified"}),
        ),
    );
    let backup = expect_ok(status, &value, "api backup add");
    let backup_id = backup["id"].as_i64().unwrap();
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "DELETE",
        &format!("/v1/users/{user_id}/databases/{database_id}/backups/{backup_id}"),
        None,
    );
    expect_ok(status, &value, "api backup remove");

    let (status, cron) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "POST",
        &format!("/v1/users/{user_id}/cron"),
        Some(
            json!({"schedule":"*/15 * * * *","command":"php cron.php","enabled":true,"timeout_seconds":120,"memory_mb":128}),
        ),
    );
    let cron = expect_ok(status, &cron, "api cron add");
    let job_id = cron["id"].as_i64().unwrap();
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "PATCH",
        &format!("/v1/users/{user_id}/cron/{job_id}"),
        Some(
            json!({"schedule":"*/30 * * * *","command":"php cron2.php","enabled":false,"timeout_seconds":60,"memory_mb":256}),
        ),
    );
    expect_ok(status, &value, "api cron update");

    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "POST",
        &format!("/v1/users/{user_id}/package"),
        Some(json!({"package_id":null})),
    );
    expect_ok(status, &value, "api clear package before remove");
    let (status, value) = api_request(
        &mut app,
        &cookie,
        &csrf,
        "DELETE",
        &format!("/v1/packages/{package_id}"),
        None,
    );
    expect_ok(status, &value, "api package remove");

    ApiRun {
        fixture,
        app,
        cookie,
        package_json: package,
        user_json: user,
        cron_json: cron,
    }
}

fn run_cli() -> (Fixture, Value, Value, Value) {
    let fixture = Fixture::new("cli");
    let package = cli_json(
        &fixture,
        &[
            "package",
            "add",
            "starter",
            "--quota-mb",
            "1024",
            "--quota-inodes",
            "5000",
            "--bandwidth-mb",
            "20000",
            "--cpu-quota-percent",
            "100",
            "--memory-limit-mb",
            "512",
            "--io-weight",
            "100",
            "--max-processes",
            "64",
            "--bandwidth-rate-kbps",
            "256",
            "--max-domains",
            "4",
            "--max-databases",
            "4",
            "--max-ssh-keys",
            "4",
            "--max-cron-jobs",
            "4",
            "--default-php",
            "8.2",
            "--json",
        ],
        None,
    );
    let user = cli_json(
        &fixture,
        &[
            "user",
            "add",
            "carol",
            "--package",
            "starter",
            "--display-name",
            "Carol",
            "--json",
        ],
        Some(&format!("{PASSWORD}\n")),
    );
    cli_json(
        &fixture,
        &["user", "display-name", "carol", "Carol Team", "--json"],
        None,
    );
    cli_json(
        &fixture,
        &["user", "email", "carol", "carol@example.com", "--json"],
        None,
    );
    cli_json(&fixture, &["user", "role", "carol", "root", "--json"], None);
    cli_json(&fixture, &["user", "disable", "carol", "--json"], None);
    cli_json(&fixture, &["user", "enable", "carol", "--json"], None);
    cli_json(
        &fixture,
        &["user", "password", "carol", "--json"],
        Some(&format!("{NEW_PASSWORD}\n")),
    );
    cli_json(
        &fixture,
        &[
            "user",
            "override",
            "carol",
            "--quota-mb",
            "2048",
            "--quota-inodes",
            "9000",
            "--max-domains",
            "2",
            "--cpu-quota-percent",
            "50",
            "--memory-limit-mb",
            "256",
            "--io-weight",
            "200",
            "--max-processes",
            "32",
            "--bandwidth-rate-kbps",
            "128",
            "--json",
        ],
        None,
    );
    cli_json(
        &fixture,
        &["user", "package", "carol", "none", "--json"],
        None,
    );
    cli_json(
        &fixture,
        &["user", "package", "carol", "starter", "--json"],
        None,
    );
    cli_json(
        &fixture,
        &[
            "package",
            "update",
            "starter",
            "--quota-mb",
            "4096",
            "--json",
        ],
        None,
    );
    cli_json(
        &fixture,
        &[
            "domain",
            "add",
            "carol",
            "shop.example.com",
            "--web-path",
            "sites/shop",
            "--php",
            "8.2",
            "--json",
        ],
        None,
    );
    cli_json(
        &fixture,
        &[
            "domain",
            "update",
            "carol",
            "shop.example.com",
            "--web-path",
            "public_html",
            "--php",
            "8.3",
            "--json",
        ],
        None,
    );
    cli_json(
        &fixture,
        &["domain", "verify", "shop.example.com", "--json"],
        None,
    );
    cli_json(
        &fixture,
        &["key", "add", "carol", "laptop", KEY_LINE, "--json"],
        None,
    );
    let db = cli_json(
        &fixture,
        &["database", "add", "carol", "shopdb", "--json"],
        None,
    );
    let database_id = db["id"].as_i64().unwrap().to_string();
    let backup = cli_json(
        &fixture,
        &[
            "database",
            "backup-add",
            "carol",
            &database_id,
            "nightly",
            "--size-bytes",
            "1234",
            "--checksum-sha256",
            CHECKSUM,
            "--status",
            "verified",
            "--json",
        ],
        None,
    );
    let backup_id = backup["id"].as_i64().unwrap().to_string();
    cli_json(
        &fixture,
        &[
            "database",
            "backup-remove",
            "carol",
            &database_id,
            &backup_id,
            "--json",
        ],
        None,
    );
    let cron = cli_json(
        &fixture,
        &[
            "cron",
            "add",
            "carol",
            "--timeout",
            "120",
            "--memory-mb",
            "128",
            "*/15 * * * *",
            "php cron.php",
            "--json",
        ],
        None,
    );
    let job_id = cron["id"].as_i64().unwrap().to_string();
    cli_json(
        &fixture,
        &[
            "cron",
            "update",
            "carol",
            &job_id,
            "--schedule",
            "*/30 * * * *",
            "--command",
            "php cron2.php",
            "--timeout",
            "60",
            "--memory-mb",
            "256",
            "--disable",
            "--json",
        ],
        None,
    );
    cli_json(
        &fixture,
        &["user", "package", "carol", "none", "--json"],
        None,
    );
    cli_json(&fixture, &["package", "remove", "starter", "--json"], None);
    (fixture, package, user, cron)
}

fn run_tui() -> Fixture {
    let fixture = Fixture::new("tui");
    let mut store = store::Store::open(&fixture.database()).unwrap();
    store.migrate().unwrap();
    let data = load(&store, &fixture.config).unwrap();
    let mut state = TuiState::new(data);

    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::AddPackage {
            fields: package_fields(1024),
        },
    );
    let package_id = state.data.packages[0].id;
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::AddUser {
            username: "carol".to_string(),
            display_name: "Carol".to_string(),
            email: String::new(),
            password: PASSWORD.to_string(),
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
    let user_id = state
        .data
        .users
        .iter()
        .find(|u| u.username == "carol")
        .unwrap()
        .id;
    let username = "carol".to_string();
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::SetDisplayName {
            user_id,
            username: username.clone(),
            display_name: "Carol Team".to_string(),
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::SetEmail {
            user_id,
            username: username.clone(),
            email: "carol@example.com".to_string(),
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::SetUserRole {
            user_id,
            username: username.clone(),
            role: "root".to_string(),
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::SetUserDisabled {
            user_id,
            username: username.clone(),
            disabled: true,
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::SetUserDisabled {
            user_id,
            username: username.clone(),
            disabled: false,
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::SetUserPassword {
            user_id,
            username: username.clone(),
            password: NEW_PASSWORD.to_string(),
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::SetUserOverrides {
            user_id,
            username: username.clone(),
            patch: r3panel::control::OverridePatch {
                quota_mb: Some(Some(2048)),
                quota_inodes: Some(Some(9000)),
                max_domains: Some(Some(2)),
                cpu_quota_percent: Some(Some(50)),
                memory_limit_mb: Some(Some(256)),
                io_weight: Some(Some(200)),
                max_processes: Some(Some(32)),
                bandwidth_rate_kbps: Some(Some(128)),
                ..Default::default()
            },
            clear_all: false,
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::SetUserPackage {
            user_id,
            username: username.clone(),
            package_id: None,
            package_label: "none".to_string(),
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::SetUserPackage {
            user_id,
            username: username.clone(),
            package_id: Some(package_id),
            package_label: "starter".to_string(),
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::UpdatePackage {
            id: package_id,
            name: "starter".to_string(),
            fields: package_fields(4096),
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::AddDomain {
            user_id,
            username: username.clone(),
            host: "shop.example.com".to_string(),
            options: r3panel::control::DomainOptions {
                web_path: Some("sites/shop".to_string()),
                php: Some("8.2".to_string()),
                ..r3panel::control::DomainOptions::default()
            },
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::UpdateDomain {
            user_id,
            username: username.clone(),
            host: "shop.example.com".to_string(),
            options: r3panel::control::DomainOptions {
                web_path: Some("public_html".to_string()),
                php: Some("8.3".to_string()),
                ..r3panel::control::DomainOptions::default()
            },
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::VerifyDomain {
            user_id,
            username: username.clone(),
            host: "shop.example.com".to_string(),
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::AddKey {
            user_id,
            username: username.clone(),
            name: "laptop".to_string(),
            public_key: KEY_LINE.to_string(),
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::AddDatabase {
            user_id,
            username: username.clone(),
            name: "shopdb".to_string(),
            password_user: false,
        },
    );
    let database_id = state.data.databases[0].database.id;
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::AddBackup {
            user_id,
            username: username.clone(),
            database_id,
            label: "nightly".to_string(),
            size_bytes: 1234,
            checksum_sha256: Some(CHECKSUM.to_string()),
            status: Some("verified".to_string()),
        },
    );
    let backup_id = state.data.backups[0].backup.id;
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::RemoveBackup {
            user_id,
            username: username.clone(),
            database_id,
            database_name: "carol_shopdb".to_string(),
            backup_id,
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::AddCronJob {
            user_id,
            username: username.clone(),
            schedule: "*/15 * * * *".to_string(),
            command: "php cron.php".to_string(),
            enabled: true,
            timeout_seconds: Some(120),
            memory_mb: Some(128),
        },
    );
    let job_id = state.data.cron[0].job.id;
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::UpdateCronJob {
            user_id,
            username: username.clone(),
            job_id,
            schedule: Some("*/30 * * * *".to_string()),
            command: Some("php cron2.php".to_string()),
            enabled: Some(false),
            timeout_seconds: Some(60),
            memory_mb: Some(256),
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::SetUserPackage {
            user_id,
            username,
            package_id: None,
            package_label: "none".to_string(),
        },
    );
    tui_apply(
        &fixture,
        &mut store,
        &mut state,
        Effect::RemovePackage {
            id: package_id,
            name: "starter".to_string(),
        },
    );
    fixture
}

fn root_normalized(value: &str, fixture: &Fixture) -> String {
    value.replace(&fixture.root.display().to_string(), "<ROOT>")
}

fn normalize_presenter(mut value: Value, fixture: &Fixture) -> Value {
    if let Some(object) = value.as_object_mut() {
        for key in ["created_at", "updated_at", "password_hash"] {
            object.remove(key);
        }
        if let Some(root) = object.get("root").and_then(Value::as_str) {
            let normalized = root_normalized(root, fixture);
            object.insert("root".to_string(), Value::String(normalized));
        }
    }
    value
}

fn rows(connection: &Connection, sql: &str) -> Vec<Value> {
    let mut statement = connection.prepare(sql).unwrap();
    let columns: Vec<String> = statement.column_names().map(str::to_string).collect();
    let mut result = Vec::new();
    let mut query = statement.query([]).unwrap();
    while let Some(row) = query.next().unwrap() {
        let mut object = Map::new();
        for (index, name) in columns.iter().enumerate() {
            let value = match row.get_ref(index).unwrap() {
                rusqlite::types::ValueRef::Null => Value::Null,
                rusqlite::types::ValueRef::Integer(value) => json!(value),
                rusqlite::types::ValueRef::Real(value) => json!(value),
                rusqlite::types::ValueRef::Text(value) => {
                    Value::String(String::from_utf8_lossy(value).into_owned())
                }
                rusqlite::types::ValueRef::Blob(value) => json!(value.len()),
            };
            object.insert(name.clone(), value);
        }
        result.push(Value::Object(object));
    }
    result
}

fn snapshot(fixture: &Fixture) -> Value {
    let connection = Connection::open(fixture.database()).unwrap();
    let users = rows(
        &connection,
        "SELECT id, username, display_name, email, role, disabled, root, php, state, quota_mb, quota_inodes, deleted_at, package_id FROM users ORDER BY id",
    )
    .into_iter()
    .map(|mut row| {
        if let Some(object) = row.as_object_mut() {
            if let Some(root) = object.get("root").and_then(Value::as_str) {
                let normalized = root_normalized(root, fixture);
                object.insert("root".to_string(), Value::String(normalized));
            }
        }
        row
    })
    .collect::<Vec<_>>();
    let packages = rows(
        &connection,
        "SELECT id, name, quota_mb, quota_inodes, bandwidth_mb, cpu_quota_percent, memory_limit_mb, io_weight, max_processes, bandwidth_rate_kbps, max_domains, max_databases, max_ssh_keys, max_cron_jobs, default_php FROM packages ORDER BY id",
    );
    let overrides = rows(
        &connection,
        "SELECT user_id, quota_mb, quota_inodes, bandwidth_mb, cpu_quota_percent, memory_limit_mb, io_weight, max_processes, bandwidth_rate_kbps, max_domains, max_databases, max_ssh_keys, max_cron_jobs, php FROM user_overrides ORDER BY user_id",
    );
    let domains = rows(
        &connection,
        "SELECT host, user_id, web_path, php, verify_status FROM domains ORDER BY host",
    );
    let databases = rows(
        &connection,
        "SELECT id, user_id, name, state, password_user FROM databases ORDER BY id",
    );
    let backups = rows(
        &connection,
        "SELECT id, database_id, label, size_bytes, checksum_sha256, status FROM database_backups ORDER BY id",
    );
    let keys = rows(
        &connection,
        "SELECT id, user_id, name, public_key, fingerprint FROM user_keys ORDER BY id",
    );
    let cron = rows(
        &connection,
        "SELECT id, user_id, schedule, command, enabled, timeout_seconds, memory_mb FROM cron_jobs ORDER BY id",
    );
    let audit = rows(
        &connection,
        "SELECT action, target_user_id, detail FROM audit ORDER BY id",
    );
    let queue: Vec<i64> = r3panel::queue::pending(&fixture.config.run_dir).unwrap();
    json!({
        "users": users,
        "packages": packages,
        "overrides": overrides,
        "domains": domains,
        "databases": databases,
        "backups": backups,
        "keys": keys,
        "cron": cron,
        "audit": audit,
        "queue": queue,
    })
}

fn scrub(value: &mut Value, root: &str, remove: &[&str]) {
    match value {
        Value::Object(map) => {
            for key in remove {
                map.remove(*key);
            }
            for item in map.values_mut() {
                scrub(item, root, remove);
            }
        }
        Value::Array(items) => {
            for item in items {
                scrub(item, root, remove);
            }
        }
        Value::String(text) => {
            *text = text.replace(root, "<ROOT>");
        }
        _ => {}
    }
}

fn assert_read_parity(
    api: Value,
    cli: Value,
    label: &str,
    api_fixture: &Fixture,
    cli_fixture: &Fixture,
    remove: &[&str],
) {
    let mut api = api;
    let mut cli = cli;
    scrub(&mut api, &api_fixture.root.display().to_string(), remove);
    scrub(&mut cli, &cli_fixture.root.display().to_string(), remove);
    assert_eq!(cli, api, "{label} CLI/API JSON drift");
}

#[test]
fn api_cli_tui_golden_state_and_presenter_parity() {
    let api = run_api();
    let (cli_fixture, cli_package, cli_user, _cli_cron) = run_cli();
    let tui_fixture = run_tui();

    let api_snapshot = snapshot(&api.fixture);
    let cli_snapshot = snapshot(&cli_fixture);
    let tui_snapshot = snapshot(&tui_fixture);
    assert_eq!(cli_snapshot, api_snapshot, "CLI state differs from API");
    assert_eq!(tui_snapshot, api_snapshot, "TUI state differs from API");

    // Presenter JSON parity for create responses.
    let api_package = normalize_presenter(api.package_json.clone(), &api.fixture);
    let cli_package = normalize_presenter(cli_package, &cli_fixture);
    assert_eq!(cli_package, api_package, "package JSON presenter drift");
    let api_user = normalize_presenter(api.user_json.clone(), &api.fixture);
    let cli_user = normalize_presenter(cli_user, &cli_fixture);
    assert_eq!(cli_user, api_user, "user JSON presenter drift");
    let user_id = api.user_json["id"].as_i64().unwrap();

    let mut api = api;
    let get = |app: &mut App, cookie: &str, path: &str| {
        let (status, value) = api_request(app, cookie, "", "GET", path, None);
        expect_ok(status, &value, path)
    };
    let timestamps = [
        "created_at",
        "updated_at",
        "verified_at",
        "checked_at",
        "failed_at",
        "rotated_at",
        "password_rotated_at",
        "completed_at",
    ];
    assert_read_parity(
        get(&mut api.app, &api.cookie, "/v1/users"),
        cli_json(&cli_fixture, &["user", "list", "--json"], None),
        "user list",
        &api.fixture,
        &cli_fixture,
        &[],
    );
    assert_read_parity(
        get(&mut api.app, &api.cookie, "/v1/packages"),
        cli_json(&cli_fixture, &["package", "list", "--json"], None),
        "package list",
        &api.fixture,
        &cli_fixture,
        &timestamps,
    );
    assert_read_parity(
        get(
            &mut api.app,
            &api.cookie,
            &format!("/v1/users/{user_id}/limits"),
        ),
        cli_json(
            &cli_fixture,
            &["user", "overrides", "carol", "--json"],
            None,
        ),
        "user limits",
        &api.fixture,
        &cli_fixture,
        &[],
    );
    assert_read_parity(
        get(
            &mut api.app,
            &api.cookie,
            &format!("/v1/users/{user_id}/bandwidth"),
        ),
        cli_json(
            &cli_fixture,
            &["user", "bandwidth", "carol", "--json"],
            None,
        ),
        "user bandwidth",
        &api.fixture,
        &cli_fixture,
        &[],
    );
    assert_read_parity(
        get(
            &mut api.app,
            &api.cookie,
            &format!("/v1/users/{user_id}/domains"),
        ),
        cli_json(&cli_fixture, &["domain", "list", "--json"], None),
        "domain list",
        &api.fixture,
        &cli_fixture,
        &["verify_token", "txt_value"],
    );
    assert_read_parity(
        get(
            &mut api.app,
            &api.cookie,
            &format!("/v1/users/{user_id}/keys"),
        ),
        cli_json(&cli_fixture, &["key", "list", "carol", "--json"], None),
        "key list",
        &api.fixture,
        &cli_fixture,
        &timestamps,
    );
    assert_read_parity(
        get(
            &mut api.app,
            &api.cookie,
            &format!("/v1/users/{user_id}/databases"),
        ),
        cli_json(&cli_fixture, &["database", "list", "carol", "--json"], None),
        "database list",
        &api.fixture,
        &cli_fixture,
        &timestamps,
    );
    assert_read_parity(
        get(
            &mut api.app,
            &api.cookie,
            &format!("/v1/users/{user_id}/databases/1/backups"),
        ),
        cli_json(
            &cli_fixture,
            &["database", "backups", "carol", "1", "--json"],
            None,
        ),
        "backup list",
        &api.fixture,
        &cli_fixture,
        &timestamps,
    );
    assert_read_parity(
        get(
            &mut api.app,
            &api.cookie,
            &format!("/v1/users/{user_id}/cron"),
        ),
        cli_json(&cli_fixture, &["cron", "list", "carol", "--json"], None),
        "cron list",
        &api.fixture,
        &cli_fixture,
        &timestamps,
    );
    assert_read_parity(
        get(&mut api.app, &api.cookie, "/v1/status"),
        cli_json(&cli_fixture, &["status", "--json"], None),
        "status",
        &api.fixture,
        &cli_fixture,
        &[],
    );
    assert_read_parity(
        get(&mut api.app, &api.cookie, "/v1/audit/5"),
        cli_json(&cli_fixture, &["audit", "5", "--json"], None),
        "audit",
        &api.fixture,
        &cli_fixture,
        &["id", "ts", "user_id"],
    );
    assert_read_parity(
        get(&mut api.app, &api.cookie, "/v1/jobs"),
        cli_json(&cli_fixture, &["jobs", "--json"], None),
        "jobs",
        &api.fixture,
        &cli_fixture,
        &[],
    );
    assert_read_parity(
        get(&mut api.app, &api.cookie, "/v1/update"),
        cli_json(&cli_fixture, &["update", "info", "--json"], None),
        "update status",
        &api.fixture,
        &cli_fixture,
        &[],
    );
    // API request counters are in-process only (CLI has no served requests), so
    // compare the shared operational/capacity metrics here.
    assert_read_parity(
        get(&mut api.app, &api.cookie, "/v1/metrics"),
        cli_json(&cli_fixture, &["metrics", "--json"], None),
        "metrics",
        &api.fixture,
        &cli_fixture,
        &["api"],
    );
    let _ = &api.cron_json;
}
