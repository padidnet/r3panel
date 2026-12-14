use super::*;

fn tenant() -> store::Tenant {
    store::Tenant {
        id: 30_000,
        username: "shop".to_string(),
        root: "/srv/r3panel/30000".to_string(),
        php: "8.2".to_string(),
        state: "running".to_string(),
        quota_mb: 2048,
        quota_inodes: 0,
        deleted_at: None,
    }
}

fn domain() -> store::Domain {
    store::Domain {
        host: "shop.example.com".to_string(),
        tenant_id: 30_000,
        token: "a".repeat(64),
        status: "failing".to_string(),
        verified_at: Some(10),
        checked_at: Some(20),
        failed_at: Some(20),
    }
}

#[test]
fn tenant_json_has_identity_and_paths() {
    let value = tenant_json(&tenant());
    assert_eq!(value["id"], json!(30_000));
    assert_eq!(value["username"], json!("shop"));
    assert_eq!(value["database"], json!("r3panel_30000"));
    assert_eq!(value["unix_user"], json!("r3panel_30000"));
    assert_eq!(value["cron_timer"], json!("r3panel-cron@30000.timer"));
}

#[test]
fn domain_json_has_verification_fields() {
    let value = domain_json(&domain());
    assert_eq!(value["host"], json!("shop.example.com"));
    assert_eq!(value["status"], json!("failing"));
    assert_eq!(value["txt_name"], json!("_r3panel.shop.example.com"));
    assert_eq!(
        value["txt_value"],
        json!(format!("r3panel-verify={}", "a".repeat(64)))
    );
    assert_eq!(value["failed_at"], json!(20));
}

#[test]
fn json_flag_is_detected() {
    assert!(json_flag(&["list".to_string(), "--json".to_string()]));
    assert!(!json_flag(&["list".to_string()]));
}

#[test]
fn init_json_has_paths_schema_and_directory_modes() {
    let config = config::Config::default();
    let directories = vec![
        DirectoryMode::new(
            "state_dir",
            Path::new("/var/lib/r3panel"),
            0o750,
            false,
            true,
        ),
        DirectoryMode::new("queue", Path::new("/run/r3panel/queue"), 0o700, true, true),
    ];
    let value = init_json(
        Path::new("/etc/r3panel/r3panel.conf"),
        &config,
        3,
        &directories,
    );
    assert_eq!(value["schema"], json!(3));
    assert_eq!(value["database_mode"], json!("0600"));
    assert_eq!(value["queue"], json!("/run/r3panel/queue"));
    assert_eq!(value["tenant_root"], json!("/srv/r3panel"));
    assert_eq!(value["directories"][0]["name"], json!("state_dir"));
    assert_eq!(value["directories"][0]["mode"], json!("0750"));
    assert_eq!(value["directories"][0]["created"], json!(false));
    assert_eq!(value["directories"][0]["normalized"], json!(true));
    assert_eq!(value["directories"][1]["created"], json!(true));
}

#[test]
fn normalize_directory_reports_changes() {
    let root = std::env::temp_dir().join(format!("r3panel-mode-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o777)).unwrap();

    assert!(normalize_directory(&root, 0o750).unwrap());
    assert_eq!(
        fs::metadata(&root).unwrap().permissions().mode() & 0o777,
        0o750
    );
    assert!(!normalize_directory(&root, 0o750).unwrap());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn create_directory_reports_creation_and_normalization() {
    let root = std::env::temp_dir().join(format!("r3panel-create-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    let path = root.join("state");
    let (created, _normalized) = create_directory(&path, 0o750).unwrap();
    assert!(created);
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o750
    );
    let (created, normalized) = create_directory(&path, 0o750).unwrap();
    assert!(!created);
    assert!(!normalized);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn init_sets_safe_directory_modes() {
    let root = std::env::temp_dir().join(format!("r3panel-init-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("tenants")).unwrap();
    fs::set_permissions(root.join("tenants"), fs::Permissions::from_mode(0o755)).unwrap();
    let config_path = root.join("r3panel.conf");
    fs::write(
        &config_path,
        format!(
            "state_dir = {}\ntenant_root = {}\nrun_dir = {}\nnginx_map = {}\n",
            root.join("state").display(),
            root.join("tenants").display(),
            root.join("run").display(),
            root.join("map").display()
        ),
    )
    .unwrap();
    init(&config_path, true).unwrap();

    let mode = |path: std::path::PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(root.join("state")), 0o750);
    assert_eq!(mode(root.join("run")), 0o751);
    assert_eq!(mode(root.join("run/queue")), 0o700);
    assert_eq!(mode(root.join("state/state.db")), 0o600);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn init_normalizes_database_mode() {
    let root = std::env::temp_dir().join(format!("r3panel-init-dbmode-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("tenants")).unwrap();
    fs::set_permissions(root.join("tenants"), fs::Permissions::from_mode(0o755)).unwrap();
    let config_path = root.join("r3panel.conf");
    fs::write(
        &config_path,
        format!(
            "state_dir = {}\ntenant_root = {}\nrun_dir = {}\nnginx_map = {}\n",
            root.join("state").display(),
            root.join("tenants").display(),
            root.join("run").display(),
            root.join("map").display()
        ),
    )
    .unwrap();
    init(&config_path, true).unwrap();
    let database = root.join("state/state.db");
    fs::set_permissions(&database, fs::Permissions::from_mode(0o400)).unwrap();
    init(&config_path, true).unwrap();
    assert_eq!(
        fs::metadata(&database).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn init_normalizes_existing_directory_modes() {
    let root = std::env::temp_dir().join(format!("r3panel-init-modes-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("state")).unwrap();
    fs::create_dir_all(root.join("run/queue")).unwrap();
    fs::create_dir_all(root.join("tenants")).unwrap();
    fs::set_permissions(root.join("state"), fs::Permissions::from_mode(0o777)).unwrap();
    fs::set_permissions(root.join("run"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(root.join("run/queue"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(root.join("tenants"), fs::Permissions::from_mode(0o700)).unwrap();
    let config_path = root.join("r3panel.conf");
    fs::write(
        &config_path,
        format!(
            "state_dir = {}\ntenant_root = {}\nrun_dir = {}\nnginx_map = {}\n",
            root.join("state").display(),
            root.join("tenants").display(),
            root.join("run").display(),
            root.join("map").display()
        ),
    )
    .unwrap();
    init(&config_path, true).unwrap();

    let mode = |path: std::path::PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(root.join("state")), 0o750);
    assert_eq!(mode(root.join("run")), 0o751);
    assert_eq!(mode(root.join("run/queue")), 0o700);
    assert_eq!(mode(root.join("tenants")), 0o755);
    assert_eq!(mode(root.join("state/state.db")), 0o600);
    assert!(root.join("state/state.db").is_file());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn doctor_fails_when_a_check_is_missing() {
    let root = std::env::temp_dir().join(format!("r3panel-doctor-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("state")).unwrap();
    fs::create_dir_all(root.join("run/queue")).unwrap();
    fs::create_dir_all(root.join("tenants")).unwrap();
    fs::set_permissions(root.join("state"), fs::Permissions::from_mode(0o750)).unwrap();
    fs::set_permissions(root.join("run"), fs::Permissions::from_mode(0o751)).unwrap();
    fs::set_permissions(root.join("run/queue"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(root.join("tenants"), fs::Permissions::from_mode(0o755)).unwrap();
    let config_path = root.join("r3panel.conf");
    fs::write(
        &config_path,
        format!(
            "state_dir = {}\ntenant_root = {}\nrun_dir = {}\nnginx_map = {}\n",
            root.join("state").display(),
            root.join("tenants").display(),
            root.join("run").display(),
            root.join("missing/tenants.map").display()
        ),
    )
    .unwrap();
    let error = doctor(&config_path, true, false).unwrap_err();
    assert!(error.downcast_ref::<ReportedFailure>().is_some());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn doctor_succeeds_when_all_checks_pass() {
    let root = std::env::temp_dir().join(format!("r3panel-doctor-ok-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("tenants")).unwrap();
    fs::set_permissions(root.join("tenants"), fs::Permissions::from_mode(0o755)).unwrap();
    let config_path = root.join("r3panel.conf");
    fs::write(
        &config_path,
        format!(
            "state_dir = {}\ntenant_root = {}\nrun_dir = {}\nnginx_map = {}\n",
            root.join("state").display(),
            root.join("tenants").display(),
            root.join("run").display(),
            root.join("map/tenants.map").display()
        ),
    )
    .unwrap();
    init(&config_path, true).unwrap();
    fs::create_dir_all(root.join("map")).unwrap();
    fs::write(root.join("map/tenants.map"), "").unwrap();
    doctor(&config_path, true, false).unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn doctor_fix_creates_panel_paths_and_database_but_not_the_map() {
    let root = std::env::temp_dir().join(format!("r3panel-doctor-fix-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("tenants")).unwrap();
    fs::set_permissions(root.join("tenants"), fs::Permissions::from_mode(0o755)).unwrap();
    let config_path = root.join("r3panel.conf");
    fs::write(
        &config_path,
        format!(
            "state_dir = {}\ntenant_root = {}\nrun_dir = {}\nnginx_map = {}\n",
            root.join("state").display(),
            root.join("tenants").display(),
            root.join("run").display(),
            root.join("map/tenants.map").display()
        ),
    )
    .unwrap();

    // Repairs the panel-owned paths and database, but the missing map still
    // fails the run and --fix must never create routing configuration.
    let error = doctor(&config_path, true, true).unwrap_err();
    assert!(error.downcast_ref::<ReportedFailure>().is_some());
    assert!(root.join("state").is_dir());
    assert!(root.join("run").is_dir());
    assert!(root.join("run/queue").is_dir());
    assert!(root.join("state/state.db").is_file());
    assert_eq!(
        fs::metadata(root.join("state/state.db"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert!(!root.join("map").exists());
    let mode = |path: std::path::PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(root.join("state")), 0o750);
    assert_eq!(mode(root.join("run")), 0o751);
    assert_eq!(mode(root.join("run/queue")), 0o700);

    // Once the operator installs the map, doctor is healthy.
    fs::create_dir_all(root.join("map")).unwrap();
    fs::write(root.join("map/tenants.map"), "").unwrap();
    doctor(&config_path, true, false).unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn doctor_fix_does_not_create_the_operator_tenant_root() {
    let root = std::env::temp_dir().join(format!("r3panel-doctor-root-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let config_path = root.join("r3panel.conf");
    fs::write(
        &config_path,
        format!(
            "state_dir = {}\ntenant_root = {}\nrun_dir = {}\nnginx_map = {}\n",
            root.join("state").display(),
            root.join("tenants").display(),
            root.join("run").display(),
            root.join("map/tenants.map").display()
        ),
    )
    .unwrap();
    let error = doctor(&config_path, true, true).unwrap_err();
    assert!(error.downcast_ref::<ReportedFailure>().is_some());
    assert!(!root.join("tenants").exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn doctor_fix_repairs_directory_modes() {
    let root = std::env::temp_dir().join(format!("r3panel-doctor-modes-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("state")).unwrap();
    fs::create_dir_all(root.join("run/queue")).unwrap();
    fs::create_dir_all(root.join("tenants")).unwrap();
    fs::create_dir_all(root.join("map")).unwrap();
    fs::write(root.join("map/tenants.map"), "").unwrap();
    fs::set_permissions(root.join("state"), fs::Permissions::from_mode(0o777)).unwrap();
    fs::set_permissions(root.join("run"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(root.join("run/queue"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(root.join("tenants"), fs::Permissions::from_mode(0o700)).unwrap();
    let config_path = root.join("r3panel.conf");
    fs::write(
        &config_path,
        format!(
            "state_dir = {}\ntenant_root = {}\nrun_dir = {}\nnginx_map = {}\n",
            root.join("state").display(),
            root.join("tenants").display(),
            root.join("run").display(),
            root.join("map/tenants.map").display()
        ),
    )
    .unwrap();

    let error = doctor(&config_path, true, false).unwrap_err();
    assert!(error.downcast_ref::<ReportedFailure>().is_some());

    doctor(&config_path, true, true).unwrap();
    let mode = |path: std::path::PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(root.join("state")), 0o750);
    assert_eq!(mode(root.join("run")), 0o751);
    assert_eq!(mode(root.join("run/queue")), 0o700);
    assert_eq!(mode(root.join("tenants")), 0o755);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn doctor_fix_repairs_database_mode() {
    let root = std::env::temp_dir().join(format!("r3panel-doctor-dbmode-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("tenants")).unwrap();
    fs::set_permissions(root.join("tenants"), fs::Permissions::from_mode(0o755)).unwrap();
    let config_path = root.join("r3panel.conf");
    fs::write(
        &config_path,
        format!(
            "state_dir = {}\ntenant_root = {}\nrun_dir = {}\nnginx_map = {}\n",
            root.join("state").display(),
            root.join("tenants").display(),
            root.join("run").display(),
            root.join("map/tenants.map").display()
        ),
    )
    .unwrap();
    init(&config_path, true).unwrap();
    fs::create_dir_all(root.join("map")).unwrap();
    fs::write(root.join("map/tenants.map"), "").unwrap();
    let database = root.join("state/state.db");
    fs::set_permissions(&database, fs::Permissions::from_mode(0o400)).unwrap();

    let error = doctor(&config_path, true, false).unwrap_err();
    assert!(error.downcast_ref::<ReportedFailure>().is_some());

    doctor(&config_path, true, true).unwrap();
    assert_eq!(
        fs::metadata(&database).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn doctor_json_reports_checks_and_overall_status() {
    let checks = vec![
        Check {
            name: "state_dir",
            path: "/var/lib/r3panel".to_string(),
            status: "wrong_mode",
            schema: None,
            mode: Some(0o775),
            expected_mode: Some(0o750),
            fixed: false,
            created: false,
            error: None,
        },
        Check {
            name: "database",
            path: "/var/lib/r3panel/state.db".to_string(),
            status: "ok",
            schema: Some(3),
            mode: Some(0o600),
            expected_mode: Some(0o600),
            fixed: true,
            created: true,
            error: None,
        },
        Check {
            name: "nginx_map",
            path: "/etc/nginx/r3panel/generated/tenants.map".to_string(),
            status: "missing",
            schema: None,
            mode: None,
            expected_mode: None,
            fixed: false,
            created: false,
            error: None,
        },
    ];
    let value = doctor_json(Path::new("/etc/r3panel/r3panel.conf"), &checks, true);
    assert_eq!(value["ok"], json!(false));
    assert_eq!(value["fix"], json!(true));
    assert_eq!(value["checks"][0]["mode"], json!("0775"));
    assert_eq!(value["checks"][0]["expected_mode"], json!("0750"));
    assert_eq!(value["checks"][1]["schema"], json!(3));
    assert_eq!(value["checks"][1]["mode"], json!("0600"));
    assert_eq!(value["checks"][1]["expected_mode"], json!("0600"));
    assert_eq!(value["checks"][1]["fixed"], json!(true));
    assert_eq!(value["checks"][2]["status"], json!("missing"));
}
