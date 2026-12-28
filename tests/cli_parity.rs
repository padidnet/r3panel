//! Real CLI parser/output checks against temp panel state.
//!
//! Exercises every command family through the actual `r3panel` binary,
//! including the newer `user role` and `cron update` commands, validates
//! documented flags/positionals and checks unknown option rejection.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use rusqlite::Connection;
use serde_json::{json, Value};

const KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMQGMOBDD8CX7sPw+jpllYLxVjEUUYDt6JElenNBXORX laptop";
const CHECKSUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

struct Fixture {
    root: PathBuf,
    config: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("r3panel-cli-parity-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("state")).unwrap();
        fs::create_dir_all(root.join("homes")).unwrap();
        fs::create_dir_all(root.join("run")).unwrap();
        let config = root.join("r3panel.conf");
        fs::write(
            &config,
            format!(
                "state_dir = {}\nuser_root = {}\nrun_dir = {}\nnginx_map = {}\nphp_versions = 8.2,8.3\nquota_backend = none\nssh_password_auth = false\n",
                root.join("state").display(),
                root.join("homes").display(),
                root.join("run").display(),
                root.join("map").display()
            ),
        )
        .unwrap();
        let mut store = r3panel::store::Store::open(&root.join("state/state.db")).unwrap();
        store.migrate().unwrap();
        let hash = r3panel::auth::hash_password("admin correct horse battery").unwrap();
        store
            .add_user(
                &r3panel::store::NewUser {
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
                &root.join("homes"),
            )
            .unwrap();
        Self { root, config }
    }

    fn run(&self, args: &[&str], stdin: Option<&str>) -> (bool, String, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_r3panel"));
        command
            .arg("--config")
            .arg(&self.config)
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
        (
            output.status.success(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    }

    fn json(&self, args: &[&str], stdin: Option<&str>) -> Value {
        let (ok, stdout, stderr) = self.run(args, stdin);
        assert!(ok, "CLI {args:?} failed: {stderr}");
        serde_json::from_str(stdout.trim())
            .unwrap_or_else(|error| panic!("CLI {args:?} not JSON ({error}): {stdout:?}"))
    }

    fn ok(&self, args: &[&str], stdin: Option<&str>) -> String {
        let (ok, stdout, stderr) = self.run(args, stdin);
        assert!(ok, "CLI {args:?} failed: {stderr}");
        stdout
    }

    fn rejects(&self, args: &[&str], stdin: Option<&str>) {
        let (ok, _stdout, stderr) = self.run(args, stdin);
        assert!(!ok, "CLI {args:?} unexpectedly succeeded");
        assert!(
            !stderr.trim().is_empty(),
            "CLI {args:?} failed without an error message"
        );
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn cli_commands_accept_documented_flags_and_reject_unknown_options() {
    let fixture = Fixture::new("surface");

    let package = fixture.json(
        &[
            "package",
            "add",
            "starter",
            "--quota-mb",
            "2048",
            "--quota-inodes",
            "5000",
            "--bandwidth-mb",
            "20000",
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
    assert_eq!(package["name"], json!("starter"));
    assert_eq!(package["quota_mb"], json!(2048));
    let package_id = package["id"].as_i64().unwrap();
    let listing = fixture.json(&["package", "list", "--json"], None);
    assert_eq!(listing.as_array().unwrap().len(), 1);
    fixture.json(
        &[
            "package",
            "update",
            "starter",
            "--quota-mb",
            "3072",
            "--default-php",
            "8.3",
            "--json",
        ],
        None,
    );
    let temp = fixture.json(
        &["package", "add", "temp", "--default-php", "8.2", "--json"],
        None,
    );
    let temp_id = temp["id"].as_i64().unwrap();
    fixture.json(&["package", "remove", &temp_id.to_string(), "--json"], None);

    let user = fixture.json(
        &[
            "user",
            "add",
            "carol",
            "--role",
            "user",
            "--php",
            "8.2",
            "--quota-mb",
            "1024",
            "--quota-inodes",
            "2000",
            "--bandwidth-mb",
            "500",
            "--max-domains",
            "3",
            "--max-databases",
            "3",
            "--max-ssh-keys",
            "3",
            "--max-cron-jobs",
            "3",
            "--package",
            "starter",
            "--display-name",
            "Carol",
            "--email",
            "Carol@Example.COM",
            "--json",
        ],
        Some("carol correct horse battery\n"),
    );
    assert_eq!(user["username"], json!("carol"));
    assert_eq!(user["display_name"], json!("Carol"));
    assert_eq!(user["email"], json!("carol@example.com"));
    assert_eq!(user["package_id"], json!(package_id));
    let user_id = user["id"].as_i64().unwrap();

    fixture.json(
        &["user", "password", "carol", "--json"],
        Some("carol new correct horse battery\n"),
    );
    fixture.json(&["user", "role", "carol", "root", "--json"], None);
    assert_eq!(
        fixture.json(&["user", "role", "carol", "user", "--json"], None)["role"],
        json!("user")
    );
    assert_eq!(
        fixture.json(&["user", "disable", "carol", "--json"], None)["disabled"],
        json!(true)
    );
    assert_eq!(
        fixture.json(&["user", "enable", "carol", "--json"], None)["disabled"],
        json!(false)
    );
    assert_eq!(
        fixture.json(
            &["user", "display-name", "carol", "Carol Team", "--json"],
            None
        )["display_name"],
        json!("Carol Team")
    );
    assert_eq!(
        fixture.json(
            &["user", "email", "carol", "Carol.Team@Example.ORG", "--json"],
            None
        )["email"],
        json!("carol.team@example.org")
    );
    fixture.rejects(&["user", "email", "carol", "not-an-email", "--json"], None);
    assert_eq!(
        fixture.json(&["user", "start", "carol", "--json"], None)["state"],
        json!("starting")
    );
    assert_eq!(
        fixture.json(&["user", "stop", "carol", "--json"], None)["state"],
        json!("stopping")
    );
    assert_eq!(
        fixture
            .json(&["user", "list", "--json"], None)
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let weak = fixture.json(
        &["user", "add", "weak", "--allow-weak-password", "--json"],
        Some("short\n"),
    );
    assert_eq!(weak["username"], json!("weak"));
    fixture.rejects(&["user", "add", "weaker", "--json"], Some("short\n"));
    let (reserved_ok, _stdout, reserved_stderr) = fixture.run(
        &["user", "add", "root", "--role", "root", "--json"],
        Some("short\n"),
    );
    assert!(!reserved_ok, "reserved username was accepted");
    assert!(reserved_stderr.contains("is reserved"), "{reserved_stderr}");
    assert!(
        !reserved_stderr.contains("password must be"),
        "reserved username must fail before password validation: {reserved_stderr}"
    );
    fixture.json(&["user", "package", "carol", "none", "--json"], None);
    fixture.json(&["user", "package", "carol", "starter", "--json"], None);
    let overrides = fixture.json(
        &[
            "user",
            "override",
            "carol",
            "--quota-mb",
            "512",
            "--quota-inodes",
            "1000",
            "--bandwidth-mb",
            "250",
            "--max-domains",
            "2",
            "--max-databases",
            "2",
            "--max-ssh-keys",
            "2",
            "--max-cron-jobs",
            "2",
            "--php",
            "8.3",
            "--json",
        ],
        None,
    );
    assert_eq!(overrides["overrides"]["quota_mb"], json!(512));
    assert_eq!(overrides["overrides"]["php"], json!("8.3"));
    let partial_clear = fixture.json(
        &[
            "user",
            "override",
            "carol",
            "--clear-quota-mb",
            "--clear-php",
            "--json",
        ],
        None,
    );
    assert_eq!(partial_clear["overrides"]["quota_mb"], Value::Null);
    assert_eq!(partial_clear["overrides"]["php"], Value::Null);
    fixture.json(&["user", "override", "carol", "--clear", "--json"], None);
    let bandwidth = fixture.json(&["user", "bandwidth", "carol", "--json"], None);
    assert_eq!(bandwidth["limit_mb"], json!(20000));
    let overrides_view = fixture.json(&["user", "overrides", "carol", "--json"], None);
    assert_eq!(overrides_view["package"], json!("starter"));

    // Rename and soft-delete maintenance commands on throwaway users.
    fixture.json(
        &["user", "add", "renameuser", "--json"],
        Some("rename user correct horse battery\n"),
    );
    let connection = Connection::open(fixture.root.join("state/state.db")).unwrap();
    connection
        .execute(
            "UPDATE users SET state = 'stopped' WHERE username = 'renameuser'",
            [],
        )
        .unwrap();
    drop(connection);
    let rename = fixture.json(
        &[
            "user",
            "rename",
            "renameuser",
            "renamed",
            "--confirm",
            "--json",
        ],
        None,
    );
    assert_eq!(rename["new_username"], json!("renamed"));
    let status = fixture.json(&["user", "rename-status", "renameuser", "--json"], None);
    assert_eq!(status["old_username"], json!("renameuser"));
    fixture.json(
        &["user", "add", "tempuser", "--json"],
        Some("temp user correct horse battery\n"),
    );
    assert_eq!(
        fixture.json(&["user", "delete", "tempuser", "--yes", "--json"], None)["state"],
        json!("deleting")
    );

    let domain = fixture.json(
        &[
            "domain",
            "add",
            "carol",
            "shop.test",
            "--web-path",
            "sites/shop",
            "--php",
            "8.3",
            "--json",
        ],
        None,
    );
    assert_eq!(domain["host"], json!("shop.test"));
    fixture.json(
        &[
            "domain",
            "update",
            "carol",
            "shop.test",
            "--web-path",
            "public_html",
            "--php",
            "8.2",
            "--json",
        ],
        None,
    );
    assert_eq!(
        fixture.json(&["domain", "verify", "shop.test", "--json"], None)["queued"],
        json!(true)
    );
    assert_eq!(
        fixture
            .json(&["domain", "list", "--json"], None)
            .as_array()
            .unwrap()
            .len(),
        1
    );
    fixture.json(&["domain", "remove", "shop.test", "--json"], None);

    let key = fixture.json(&["key", "add", "carol", "laptop", KEY, "--json"], None);
    let key_id = key["id"].as_i64().unwrap();
    assert_eq!(
        fixture
            .json(&["key", "list", "carol", "--json"], None)
            .as_array()
            .unwrap()
            .len(),
        1
    );
    fixture.json(
        &["key", "remove", "carol", &key_id.to_string(), "--json"],
        None,
    );

    let database = fixture.json(
        &[
            "database",
            "add",
            "carol",
            "shopdb",
            "--password-user",
            "--json",
        ],
        None,
    );
    let database_id = database["id"].as_i64().unwrap().to_string();
    assert_eq!(database["password_user"], json!(true));
    fixture.json(&["database", "list", "carol", "--json"], None);
    fixture.json(
        &[
            "database",
            "disable-password",
            "carol",
            &database_id,
            "--json",
        ],
        None,
    );
    fixture.json(
        &[
            "database",
            "enable-password",
            "carol",
            &database_id,
            "--json",
        ],
        None,
    );
    assert_eq!(
        fixture.json(
            &["database", "rotate", "carol", &database_id, "--json"],
            None
        )["version"],
        json!(2)
    );
    assert_eq!(
        fixture.json(
            &["database", "password", "carol", &database_id, "--json"],
            None
        )["version"],
        json!(2)
    );
    let backup = fixture.json(
        &[
            "database",
            "backup-add",
            "carol",
            &database_id,
            "nightly",
            "--size-bytes",
            "1234",
            "--sha256",
            CHECKSUM,
            "--status",
            "verified",
            "--json",
        ],
        None,
    );
    let backup_id = backup["id"].as_i64().unwrap().to_string();
    let backup2 = fixture.json(
        &[
            "database",
            "backup-add",
            "carol",
            &database_id,
            "weekly",
            "--checksum-sha256",
            CHECKSUM,
            "--status",
            "recorded",
            "--json",
        ],
        None,
    );
    let backup2_id = backup2["id"].as_i64().unwrap().to_string();
    assert_eq!(
        fixture
            .json(
                &["database", "backups", "carol", &database_id, "--json"],
                None
            )
            .as_array()
            .unwrap()
            .len(),
        2
    );
    fixture.json(
        &[
            "database",
            "backup-remove",
            "carol",
            &database_id,
            &backup2_id,
            "--json",
        ],
        None,
    );
    fixture.json(
        &["database", "remove", "carol", &database_id, "--json"],
        None,
    );

    let cron = fixture.json(
        &[
            "cron",
            "add",
            "carol",
            "--timeout",
            "120",
            "--memory-mb",
            "128",
            "--disabled",
            "*/15 * * * *",
            "echo hi",
            "--json",
        ],
        None,
    );
    let job_id = cron["id"].as_i64().unwrap().to_string();
    assert_eq!(cron["enabled"], json!(false));
    fixture.json(&["cron", "list", "carol", "--json"], None);
    let updated = fixture.json(
        &[
            "cron",
            "update",
            "carol",
            &job_id,
            "--schedule",
            "*/30 * * * *",
            "--command",
            "echo updated",
            "--enabled",
            "true",
            "--timeout",
            "60",
            "--memory-mb",
            "256",
            "--json",
        ],
        None,
    );
    assert_eq!(updated["schedule"], json!("*/30 * * * *"));
    assert_eq!(updated["command"], json!("echo updated"));
    assert_eq!(updated["enabled"], json!(true));
    assert_eq!(updated["timeout_seconds"], json!(60));
    assert_eq!(updated["memory_mb"], json!(256));
    fixture.json(&["cron", "disable", "carol", &job_id, "--json"], None);
    fixture.json(&["cron", "enable", "carol", &job_id, "--json"], None);
    fixture.json(
        &["cron", "update", "carol", &job_id, "--disable", "--json"],
        None,
    );
    fixture.json(
        &["cron", "update", "carol", &job_id, "--enable", "--json"],
        None,
    );
    fixture.json(&["cron", "remove", "carol", &job_id, "--json"], None);

    // PHP worker apps, Composer deploy queue and diagnostics.
    fixture.json(
        &["user", "override", "carol", "--max-apps", "2", "--json"],
        None,
    );
    let worker = fixture.json(
        &[
            "app",
            "add",
            "carol",
            "worker",
            "--runtime",
            "php",
            "--working-dir",
            "worker",
            "--command",
            "php worker.php",
            "--env-json",
            r#"{"MODE":"worker"}"#,
            "--no-port",
            "--json",
        ],
        None,
    );
    assert_eq!(worker["runtime"], json!("php"));
    let worker_id = worker["id"].as_i64().unwrap();
    fixture.json(&["app", "list", "carol", "--json"], None);
    let diagnostics = fixture.json(&["app", "diagnostics", "carol", "worker", "--json"], None);
    assert_eq!(diagnostics["healthy"], json!(false));
    assert_eq!(diagnostics["restart_policy"], json!("always"));
    assert_eq!(diagnostics["restart_sec"], json!(3));
    assert_eq!(diagnostics["latest_deployment"], Value::Null);
    let deployed = fixture.json(&["app", "deploy", "carol", "worker", "--json"], None);
    assert_eq!(deployed["id"], json!(worker_id));
    let diagnostics = fixture.json(&["app", "diagnostics", "carol", "worker", "--json"], None);
    assert_eq!(diagnostics["latest_deployment"]["status"], json!("pending"));
    fixture.rejects(
        &[
            "app",
            "add",
            "carol",
            "badphp",
            "--runtime",
            "php",
            "--command",
            "python3 x.py",
            "--json",
        ],
        None,
    );
    fixture.rejects(&["app", "diagnostics", "carol", "worker", "extra"], None);
    fixture.json(&["app", "delete", "carol", "worker", "--json"], None);

    // Account suspension, TOTP status and the notification inbox.
    let suspended = fixture.json(
        &[
            "user",
            "suspend",
            "carol",
            "--reason",
            "cli probe",
            "--json",
        ],
        None,
    );
    assert_eq!(suspended["state"], json!("suspended"));
    assert_eq!(suspended["suspended_reason"], json!("cli probe"));
    let totp = fixture.json(&["user", "totp-status", "carol", "--json"], None);
    assert_eq!(totp["enabled"], json!(false));
    assert_eq!(totp["pending"], json!(false));
    let resumed = fixture.json(&["user", "resume", "carol", "--json"], None);
    assert_eq!(resumed["state"], json!("stopped"));
    let notifications = fixture.json(&["notification", "list", "carol", "--json"], None);
    let notifications = notifications.as_array().unwrap();
    assert!(notifications.len() >= 2);
    let notification_id = notifications[0]["id"].as_i64().unwrap().to_string();
    let read = fixture.json(
        &["notification", "read", "carol", &notification_id, "--json"],
        None,
    );
    assert_eq!(read["updated"], json!(1));
    let read_all = fixture.json(&["notification", "read", "carol", "--all", "--json"], None);
    assert!(read_all["updated"].as_u64().unwrap() >= 1);
    fixture.rejects(&["notification", "read", "carol", "--json"], None);

    // Read-oriented system commands and OpenAPI export.
    let status = fixture.json(&["status", "--json"], None);
    assert_eq!(status["schema_version"], json!(27));
    fixture.json(&["audit", "5", "--json"], None);
    fixture.json(&["metrics", "--json"], None);
    assert!(fixture
        .ok(&["metrics"], None)
        .contains("r3panel_login_throttle_window_seconds 900"));
    fixture.json(&["jobs", "--json"], None);
    let openapi: Value = serde_json::from_str(&fixture.ok(&["openapi"], None)).unwrap();
    assert_eq!(openapi["openapi"], json!("3.0.3"));

    // Unprivileged update jobs are queued for the root helper.
    let update = fixture.json(&["update", "0.9.0", "--json"], None);
    assert_eq!(update["target_version"], json!("0.9.0"));
    assert_eq!(update["status"], json!("pending"));
    let update_id = update["id"].as_i64().unwrap().to_string();
    assert!(fixture.root.join("run/queue/update.req").exists());
    fixture.rejects(&["update", "0.9.1", "--json"], None);
    let update_status = fixture.json(&["update", "status", "--json"], None);
    assert_eq!(
        update_status["id"],
        json!(update_id.parse::<i64>().unwrap())
    );
    let failed = fixture.json(
        &[
            "update",
            "record",
            &update_id,
            "failed",
            "--stage",
            "rolled_back",
            "--backup-dir",
            "/var/backups/r3panel/updates/test",
            "--error",
            "activation failed",
            "--json",
        ],
        None,
    );
    assert_eq!(failed["status"], json!("failed"));
    assert_eq!(failed["stage"], json!("rolled_back"));
    assert_eq!(failed["error"], json!("activation failed"));
    assert!(!fixture.root.join("run/queue/update.req").exists());
    let next_update = fixture.json(&["update", "0.9.1", "--json"], None);
    let next_id = next_update["id"].as_i64().unwrap().to_string();
    let progress = fixture.json(
        &[
            "update",
            "progress",
            &next_id,
            "verifying",
            "--percent",
            "22",
            "--message",
            "Verifying release signature",
            "--json",
        ],
        None,
    );
    assert_eq!(progress["stage"], json!("verifying"));
    assert_eq!(progress["percent"], json!(22));
    assert_eq!(progress["status"], json!("pending"));
    let completed = fixture.json(
        &[
            "update",
            "record",
            &next_id,
            "completed",
            "--stage",
            "completed",
            "--backup-dir",
            "/var/backups/r3panel/updates/ok",
            "--json",
        ],
        None,
    );
    assert_eq!(completed["status"], json!("completed"));
    assert_eq!(completed["percent"], json!(100));
    fixture.json(&["update", "status", "--json"], None);

    // Latest-version check is queued for the helper and visible via update info.
    let info = fixture.json(&["update", "info", "--json"], None);
    assert_eq!(info["current_version"], json!(env!("CARGO_PKG_VERSION")));
    assert_eq!(info["latest_version"], Value::Null);
    assert_eq!(info["check"]["status"], json!("idle"));
    assert_eq!(info["latest_job"]["status"], json!("completed"));
    assert_eq!(info["latest_job"]["percent"], json!(100));
    assert_eq!(
        info["logs"][0]["message"],
        json!("Verifying release signature")
    );
    let check = fixture.json(&["update", "check", "--json"], None);
    assert_eq!(check["status"], json!("pending"));
    assert!(fixture.root.join("run/queue/update-check.req").exists());
    fixture.rejects(&["update", "0.9.2", "--json"], None);
    let pending_info = fixture.json(&["update", "info", "--json"], None);
    assert_eq!(pending_info["check"]["status"], json!("pending"));

    // Unknown options must be rejected by option-parsing surfaces.
    for args in [
        vec!["user", "add", "bad", "--unknown-option"],
        vec!["user", "override", "carol", "--unknown-option"],
        vec!["package", "add", "bad", "--unknown-option", "x"],
        vec!["package", "update", "starter", "--unknown-option", "x"],
        vec![
            "domain",
            "add",
            "carol",
            "bad.test",
            "--unknown-option",
            "x",
        ],
        vec![
            "domain",
            "update",
            "carol",
            "bad.test",
            "--unknown-option",
            "x",
        ],
        vec!["key", "add", "carol", "bad", "--unknown-option"],
        vec![
            "database",
            "backup-add",
            "carol",
            "1",
            "nightly",
            "--unknown-option",
            "x",
        ],
        vec!["cron", "add", "carol", "--unknown-option", "x", "echo"],
        vec!["cron", "update", "carol", "1", "--unknown-option", "x"],
        vec!["status", "--unknown-option"],
        vec!["audit", "not-a-limit"],
        vec!["metrics", "--unknown-option"],
        vec!["jobs", "--unknown-option"],
        vec!["update", "v0.9.1", "--json"],
        vec!["update", "0.9.1", "extra"],
        vec!["update", "0.9.1", "--unknown-option"],
        vec!["update", "status", "extra"],
        vec!["update", "status", "--unknown-option"],
        vec!["update", "check", "extra"],
        vec!["update", "check", "--unknown-option"],
        vec!["update", "info", "extra"],
        vec!["update", "info", "--unknown-option"],
        vec!["update", "progress", "abc", "verifying"],
        vec!["update", "progress", "1"],
        vec!["update", "progress", "1", ""],
        vec!["update", "progress", "1", "verifying", "extra"],
        vec!["update", "progress", "1", "verifying", "--percent", "101"],
        vec!["update", "progress", "1", "verifying", "--percent", "abc"],
        vec!["update", "progress", "1", "verifying", "--message"],
        vec!["update", "record", "abc", "completed"],
        vec!["update", "record", "1", "pending"],
        vec![
            "update",
            "record",
            "1",
            "completed",
            "--backup-dir",
            "relative",
        ],
        vec!["update", "record", "1", "completed", "--unknown-option"],
        vec![
            "update",
            "record",
            "1",
            "completed",
            "--stage",
            "x",
            "extra",
        ],
        // Read/list commands reject unexpected suffixes and options.
        vec!["user", "list", "extra"],
        vec!["user", "list", "--unknown-option"],
        vec!["user", "start", "carol", "extra"],
        vec!["user", "stop", "carol", "--extra"],
        vec!["user", "delete", "carol", "--yes", "extra"],
        vec!["user", "disable", "carol", "extra"],
        vec!["user", "enable", "carol", "extra"],
        vec!["user", "rename-status", "carol", "extra"],
        vec!["user", "bandwidth", "carol", "extra"],
        vec!["user", "overrides", "carol", "extra"],
        vec!["user", "package", "carol", "none", "extra"],
        vec!["user", "display-name", "carol", "Name", "extra"],
        vec!["user", "role", "carol", "user", "extra"],
        vec!["user", "rename", "carol", "carol2", "--confirm", "extra"],
        vec!["package", "list", "extra"],
        vec!["package", "remove", "starter", "extra"],
        vec!["domain", "list", "extra"],
        vec!["domain", "verify", "shop.test", "extra"],
        vec!["domain", "remove", "shop.test", "extra"],
        vec!["key", "list", "carol", "extra"],
        vec!["key", "remove", "carol", "1", "extra"],
        vec!["database", "list", "carol", "extra"],
        vec!["database", "remove", "carol", "1", "extra"],
        vec!["database", "enable-password", "carol", "1", "extra"],
        vec!["database", "disable-password", "carol", "1", "extra"],
        vec!["database", "rotate", "carol", "1", "extra"],
        vec!["database", "password", "carol", "1", "extra"],
        vec!["database", "backups", "carol", "1", "extra"],
        vec!["database", "backup-remove", "carol", "1", "1", "extra"],
        vec!["cron", "list", "carol", "extra"],
        vec!["cron", "remove", "carol", "1", "extra"],
        vec!["cron", "enable", "carol", "1", "extra"],
        vec!["cron", "disable", "carol", "1", "extra"],
        vec!["status", "extra"],
        vec!["audit", "5", "extra"],
        vec!["metrics", "extra"],
        vec!["jobs", "extra"],
        vec!["version", "extra"],
        vec!["openapi", "extra"],
        vec!["init", "--unknown-option"],
        vec!["doctor", "--unknown-option"],
        vec!["tui", "extra"],
        vec!["token", "list", "carol", "extra"],
        vec!["token", "add", "carol", "--unknown-option", "x"],
        vec!["token", "revoke", "carol", "1", "extra"],
    ] {
        fixture.rejects(&args, None);
    }
    fixture.rejects(
        &["user", "password", "carol", "extra"],
        Some("carol new correct horse battery\n"),
    );

    // Scoped API token lifecycle via the root CLI (secret shown once).
    let token = fixture.json(
        &[
            "token",
            "add",
            "carol",
            "--name",
            "ci",
            "--scope",
            "files:read,files:write",
            "--expires-at",
            "4102444800",
            "--json",
        ],
        None,
    );
    let token_id = token["id"].as_i64().unwrap();
    let secret = token["token"].as_str().unwrap();
    assert!(secret.starts_with("r3t_"));
    assert_eq!(secret.len(), 68);
    assert_eq!(token["name"], json!("ci"));
    assert_eq!(token["scopes"], json!(["files:read", "files:write"]));
    assert_eq!(token["expires_at"], json!(4_102_444_800i64));
    let tokens = fixture.json(&["token", "list", "carol", "--json"], None);
    assert_eq!(tokens.as_array().unwrap().len(), 1);
    assert!(tokens[0].get("token").is_none());
    fixture.json(
        &["token", "revoke", "carol", &token_id.to_string(), "--json"],
        None,
    );
    assert!(fixture
        .json(&["token", "list", "carol", "--json"], None)
        .as_array()
        .unwrap()
        .is_empty());
    fixture.rejects(
        &["token", "add", "carol", "--name", "bad", "--scope", "root"],
        None,
    );
    fixture.rejects(&["token", "add", "carol", "--name", "bad"], None);

    // Final cleanup of the main user/package keeps the fixture predictable.
    fixture.json(&["user", "package", "carol", "none", "--json"], None);
    fixture.json(&["package", "remove", "starter", "--json"], None);
    let _ = (user_id, backup_id);
}
