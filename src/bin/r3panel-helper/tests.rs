use super::*;

struct Fixture {
    root: PathBuf,
    config: config::Config,
    store: store::Store,
}

fn fixture(name: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!("r3panel-helper-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("state")).unwrap();
    fs::create_dir_all(root.join("run")).unwrap();
    fs::create_dir_all(root.join("homes")).unwrap();
    fs::create_dir_all(root.join("pools/8.2")).unwrap();
    fs::create_dir_all(root.join("pools/8.5")).unwrap();
    fs::create_dir_all(root.join("nginx")).unwrap();
    fs::create_dir_all(root.join("keys")).unwrap();
    fs::create_dir_all(root.join("systemd")).unwrap();
    fs::create_dir_all(root.join("cron.d")).unwrap();
    let config = config::Config {
        state_dir: root.join("state"),
        run_dir: root.join("run"),
        user_root: root.join("homes"),
        php_pool_dir: root.join("pools/{version}").display().to_string(),
        nginx_map: root.join("nginx/tenants.map"),
        systemd_unit_dir: root.join("systemd"),
        cron_include: root.join("cron.d/r3panel"),
        authorized_keys_dir: root.join("keys"),
        sshd_config: root.join("nginx/sshd.conf"),
        verified_db: root.join("verified/verified.db"),
        nginx_bandwidth_log: root.join("nginx/bandwidth.log"),
        backup_work_dir: root.join("backup-work"),
        app_log_dir: root.join("app-logs"),
        tls_domains_dir: root.join("tls/domains"),
        nginx_tls_conf: root.join("nginx/tls.conf"),
        acme_state_dir: root.join("acme"),
        acme_www_dir: root.join("acme-www"),
        quota_backend: "none".to_string(),
        ..config::Config::default()
    };
    fs::create_dir_all(root.join("tls/domains")).unwrap();
    fs::create_dir_all(root.join("app-logs")).unwrap();
    fs::create_dir_all(root.join("acme-www")).unwrap();
    fs::write(
        root.join("nginx/tls.conf"),
        plan::render_tls_conf(&[], &config).unwrap(),
    )
    .unwrap();
    secrets::SecretKey::ensure(&config.state_dir).unwrap();
    let mut store = store::Store::open(&config.state_dir.join("state.db")).unwrap();
    store.migrate().unwrap();
    Fixture {
        root,
        config,
        store,
    }
}

fn audit_actions(fixture: &Fixture) -> Vec<(String, Option<i64>)> {
    let connection = rusqlite::Connection::open(fixture.config.state_dir.join("state.db")).unwrap();
    let mut statement = connection
        .prepare("SELECT action, user_id FROM audit ORDER BY id")
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(|row| row.unwrap())
        .collect()
}

fn add(fixture: &mut Fixture, state: hosting::State) -> store::User {
    let user = fixture
        .store
        .add_user(
            &store::NewUser {
                username: "shop".to_string(),
                display_name: String::new(),
                email: String::new(),
                role: "user".to_string(),
                php: "8.2".to_string(),
                quota_mb: 0,
            },
            "hash",
            1,
            30_000,
            &fixture.config.user_root,
        )
        .unwrap();
    fixture.store.set_state(user.id, state, 2).unwrap();
    fixture.store.user(user.id).unwrap().unwrap()
}

fn valid_key() -> (String, String) {
    let line =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMQGMOBDD8CX7sPw+jpllYLxVjEUUYDt6JElenNBXORX laptop";
    let parsed = keys::parse_public_key(line).unwrap();
    (parsed.canonical, parsed.fingerprint)
}

#[test]
fn starting_user_is_provisioned_and_marked_running() {
    let mut fixture = fixture("provision");
    let user = add(&mut fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    fixture
        .store
        .add_domain(
            "shop.example.com",
            user.id,
            "public_html",
            "8.2",
            &"a".repeat(64),
        )
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let stored = fixture.store.user(user.id).unwrap().unwrap();
    assert_eq!(stored.state, "running");
    assert!(runner.log.iter().any(|line| line.contains("useradd")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("usermod --password *")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("CREATE USER IF NOT EXISTS")));
    assert!(!runner
        .log
        .iter()
        .any(|line| line.contains("GRANT ALL PRIVILEGES")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("crontab -u shop -")));
    assert!(!runner.log.iter().any(|line| line.contains("r3panel-cron@")));
    assert!(queue::pending(&fixture.config.run_dir).unwrap().is_empty());
    assert!(fixture.root.join("pools/8.2/shop.conf").exists());
    assert!(names::ready(&fixture.config.run_dir, &user.username).exists());
    assert!(names::home(&fixture.config.user_root, &user.username)
        .join("public_html")
        .is_dir());
    assert!(names::files_backend_dir(&fixture.config.run_dir, &user.username).is_dir());
    assert!(
        names::authorized_keys_file(&fixture.config.authorized_keys_dir, &user.username).exists()
    );
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("enable --now r3panel-dufs@shop.service")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("enable --now r3panel-files@shop.socket")));
    let sshd = fs::read_to_string(&fixture.config.sshd_config).unwrap();
    assert!(sshd.contains("AuthorizedKeysFile"));
    assert!(sshd.contains("Match Group r3panel-sftp"));
    assert!(sshd.contains("Match Group r3panel-ssh"));
    assert!(!sshd.contains("Match User shop"));
    assert!(!sshd.contains("Subsystem "));
    // The default gates add the user to the SFTP-only group and use nologin.
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("gpasswd -a shop r3panel-sftp")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("usermod --shell /usr/sbin/nologin shop")));
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, user)| action == "helper.provision" && user.is_none()));
}

#[test]
fn running_user_without_domains_keeps_default_php_pool_for_adminer() {
    let mut fixture = fixture("adminer-default-pool");
    let user = add(&mut fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let pool = fixture.root.join("pools/8.2/shop.conf");
    assert!(pool.exists());
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(map.contains("map $r3panel_adminer_user $r3panel_adminer_socket"));
    assert!(map.contains("shop unix:/run/php/php8.2-fpm-shop.sock;"));

    fixture
        .store
        .set_user_limits(
            user.id,
            user.package_id,
            user.quota_mb,
            user.quota_inodes,
            &user.php,
            &r3panel::packages::UserOverrides {
                php_enabled: Some(false),
                ..Default::default()
            },
            3,
        )
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert!(!pool.exists());
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(!map.contains("shop unix:/run/php/php8.2-fpm-shop.sock;"));
}

#[test]
fn isolated_php_mode_creates_private_fpm_unit_and_cleanup() {
    let mut fixture = fixture("isolated-php");
    let user = add(&mut fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    fixture
        .store
        .set_user_limits(
            user.id,
            user.package_id,
            user.quota_mb,
            user.quota_inodes,
            &user.php,
            &r3panel::packages::UserOverrides {
                php_mode: Some("isolated".to_string()),
                ..Default::default()
            },
            2,
        )
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    assert_eq!(
        fixture.store.user(user.id).unwrap().unwrap().state,
        "running"
    );
    assert!(!fixture.root.join("pools/8.2/shop.conf").exists());
    let unit = fixture.root.join("systemd/r3panel-php-shop-8.2.service");
    assert!(unit.exists());
    let unit_text = fs::read_to_string(&unit).unwrap();
    assert!(unit_text.contains("NetworkNamespacePath=/run/netns/r3panel-shop"));
    assert!(unit_text.contains("Environment=PHP_INI_SCAN_DIR=/etc/r3panel/php/shop-8.2/conf.d"));
    let config_dir = fixture.root.join("state/etc-php/shop-8.2");
    assert!(config_dir.join("php-fpm.conf").exists());
    assert!(config_dir.join("conf.d/90-extensions.ini").exists());
    let reload = runner
        .log
        .iter()
        .position(|line| line == "systemctl reload php8.2-fpm")
        .expect("shared FPM reload missing");
    let start = runner
        .log
        .iter()
        .position(|line| line == "systemctl restart r3panel-php-shop-8.2.service")
        .expect("isolated PHP restart missing");
    assert!(
        reload < start,
        "shared FPM reload must release the socket first: {:?}",
        runner.log
    );
    assert!(runner
        .log
        .iter()
        .any(|line| line == "systemctl enable r3panel-php-shop-8.2.service"));
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(map.contains("shop unix:/run/php/php8.2-fpm-shop.sock;"));

    fixture
        .store
        .set_user_limits(
            user.id,
            user.package_id,
            user.quota_mb,
            user.quota_inodes,
            &user.php,
            &r3panel::packages::UserOverrides::default(),
            3,
        )
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert!(!unit.exists());
    assert!(!config_dir.exists());
    assert!(fixture.root.join("pools/8.2/shop.conf").exists());
}

#[test]
fn app_sync_reloads_systemd_before_enabling_unit() {
    let mut fixture = fixture("app-sync");
    let user = add(&mut fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    fixture
        .store
        .set_user_limits(
            user.id,
            user.package_id,
            user.quota_mb,
            user.quota_inodes,
            &user.php,
            &r3panel::packages::UserOverrides {
                max_apps: Some(1),
                ..Default::default()
            },
            2,
        )
        .unwrap();
    fixture
        .store
        .add_app(
            user.id,
            &store::AppFields {
                name: "bot".to_string(),
                runtime: "python".to_string(),
                working_dir: ".".to_string(),
                command: "/usr/bin/python3 app.py".to_string(),
                env_json: r#"{"MODE":"live"}"#.to_string(),
                port: Some(3000),
                autostart: true,
                enabled: true,
            },
            3,
        )
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    assert_eq!(
        fixture.store.user(user.id).unwrap().unwrap().state,
        "running"
    );
    let unit = fixture.root.join("systemd/r3panel-app-shop-bot.service");
    assert!(unit.exists());
    let unit_text = fs::read_to_string(&unit).unwrap();
    assert!(unit_text.contains("NetworkNamespacePath=/run/netns/r3panel-shop"));
    assert!(unit_text.contains("Slice=user-30000.slice"));
    assert!(!unit_text.contains("MODE=live"));
    let env_file = fixture.root.join("run/shop/env/bot.env");
    assert!(fs::read_to_string(&env_file)
        .unwrap()
        .contains("MODE=\"live\""));
    assert_eq!(
        fs::metadata(&env_file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let log_path = fixture.root.join("app-logs/shop/bot.log");
    assert!(log_path.exists());
    assert_eq!(
        fs::metadata(&log_path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!runner.log.iter().any(|line| line.starts_with("setfacl")));
    let reload = runner
        .log
        .iter()
        .position(|line| line.contains("systemctl daemon-reload"))
        .expect("daemon-reload missing");
    let enable = runner
        .log
        .iter()
        .position(|line| line.contains("enable --now r3panel-app-shop-bot.service"))
        .expect("app enable missing");
    assert!(
        reload < enable,
        "daemon-reload must precede app enable: {:?}",
        runner.log
    );
}

#[test]
fn app_log_and_env_symlinks_are_rejected_without_following() {
    let mut fixture = fixture("app-symlink");
    let user = add(&mut fixture, hosting::State::Starting);
    fixture
        .store
        .set_user_limits(
            user.id,
            user.package_id,
            user.quota_mb,
            user.quota_inodes,
            &user.php,
            &r3panel::packages::UserOverrides {
                max_apps: Some(1),
                ..Default::default()
            },
            2,
        )
        .unwrap();
    fixture
        .store
        .add_app(
            user.id,
            &store::AppFields {
                name: "bot".to_string(),
                runtime: "python".to_string(),
                working_dir: ".".to_string(),
                command: "/usr/bin/python3 app.py".to_string(),
                env_json: r#"{"TOKEN":"secret"}"#.to_string(),
                port: None,
                autostart: true,
                enabled: true,
            },
            3,
        )
        .unwrap();
    let target = fixture.root.join("outside");
    fs::write(&target, b"untouched").unwrap();
    fs::create_dir_all(fixture.config.app_log_dir.join("shop")).unwrap();
    std::os::unix::fs::symlink(&target, fixture.config.app_log_dir.join("shop/bot.log")).unwrap();
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    let error = converge(
        &fixture.config,
        &mut fixture.store,
        &mut Runner::mock(),
        &user,
    )
    .unwrap_err();
    assert!(error.contains("bot.log"), "{error}");
    assert_eq!(fs::read(&target).unwrap(), b"untouched");

    fs::remove_file(fixture.config.app_log_dir.join("shop/bot.log")).unwrap();
    let env_dir = names::run_dir(&fixture.config.run_dir, &user.username).join("env");
    fs::remove_dir_all(&env_dir).unwrap();
    let env_target = fixture.root.join("env-target");
    fs::create_dir_all(&env_target).unwrap();
    std::os::unix::fs::symlink(&env_target, &env_dir).unwrap();
    let error = converge(
        &fixture.config,
        &mut fixture.store,
        &mut Runner::mock(),
        &user,
    )
    .unwrap_err();
    assert!(error.contains("env"), "{error}");
    assert!(!env_target.join("bot.env").exists());

    let tail = read_app_log_tail(&fixture.config, "shop", "bot", 100);
    assert!(tail.is_empty());
}

#[test]
fn custom_tls_sync_activates_and_reports_errors() {
    let mut fixture = fixture("custom-tls");
    let user = add(&mut fixture, hosting::State::Running);
    let token = "a".repeat(64);
    fixture
        .store
        .add_domain("shop.example.com", user.id, "public_html", "8.2", &token)
        .unwrap();
    seed_verified(&fixture, &user, "shop.example.com", &token, 1);
    let key = secrets::SecretKey::load_or_create(&fixture.config.state_dir).unwrap();
    let cert = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----";
    let private = "-----BEGIN PRIVATE KEY-----\nBBBB\n-----END PRIVATE KEY-----";
    let payload = serde_json::json!({ "cert": cert, "key": private }).to_string();
    let sealed = key
        .seal(&r3panel::tls::custom_tls_aad("shop.example.com"), &payload)
        .unwrap();
    fixture
        .store
        .set_domain_custom_tls("shop.example.com", &sealed, 2)
        .unwrap();
    let verified = verified::Verified::open(&fixture.config.verified_db).unwrap();
    let mut runner = Runner::mock();
    runner.mock_output = Some((
        "openssl".to_string(),
        "notAfter=Dec 31 23:59:59 2099 GMT".to_string(),
    ));
    let changed = sync_tls(&fixture.config, &mut fixture.store, &mut runner, &verified).unwrap();
    assert!(changed);
    let domain = fixture.store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.tls_source, "custom");
    assert_eq!(domain.tls_status, "active");
    assert!(domain.tls_expires_at.is_some());
    let dir = fixture
        .config
        .tls_domains_dir
        .join(names::tls_domain_id("shop.example.com"));
    assert!(dir.join("cert.pem").is_file());
    assert!(dir.join("key.pem").is_file());
    let tls_conf = fs::read_to_string(&fixture.config.nginx_tls_conf).unwrap();
    assert!(tls_conf.contains("server_name shop.example.com;"));
    let unchanged = sync_tls(&fixture.config, &mut fixture.store, &mut runner, &verified).unwrap();
    assert!(!unchanged);

    let bad = key
        .seal(
            &r3panel::tls::custom_tls_aad("shop.example.com"),
            &serde_json::json!({ "cert": cert, "key": "bad" }).to_string(),
        )
        .unwrap();
    fixture
        .store
        .set_domain_custom_tls("shop.example.com", &bad, 3)
        .unwrap();
    runner.mock_output = None;
    let _ = sync_tls(&fixture.config, &mut fixture.store, &mut runner, &verified).unwrap();
    let domain = fixture.store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.tls_status, "error");
    assert!(!domain.tls_error.is_empty());
}

#[test]
fn offsite_backup_copy_verifies_and_retains_newest_copies() {
    let mut fixture = fixture("offsite-backup");
    fixture.config.backup_offsite_dir = fixture.root.join("offsite");
    fixture.config.backup_offsite_keep = 2;
    let home = fixture.root.join("homes/shop");
    let backups = home.join(".r3panel/backups");
    fs::create_dir_all(&backups).unwrap();
    for id in 1..=3 {
        let name = format!("r3panel-backup-{id}-{}.tar.gz", 100 + id);
        let bytes = format!("archive-{id}").repeat(id as usize);
        fs::write(backups.join(&name), bytes.as_bytes()).unwrap();
        let checksum = sha256_file(&backups.join(&name)).unwrap();
        let offsite = copy_backup_offsite(
            &fixture.config,
            "shop",
            &home,
            &format!(".r3panel/backups/{name}"),
            bytes.len() as u64,
            &checksum,
        )
        .unwrap();
        assert_eq!(fs::read(&offsite).unwrap(), bytes.as_bytes().to_vec());
        assert_eq!(
            fs::metadata(&offsite).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let dir = fixture.config.backup_offsite_dir.join("shop");
    let names: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 2);
    assert!(names
        .iter()
        .any(|name| name.starts_with("r3panel-backup-2-")));
    assert!(names
        .iter()
        .any(|name| name.starts_with("r3panel-backup-3-")));
    assert!(!names
        .iter()
        .any(|name| name.starts_with("r3panel-backup-1-")));
    let error = copy_backup_offsite(
        &fixture.config,
        "shop",
        &home,
        ".r3panel/backups/r3panel-backup-3-103.tar.gz",
        1,
        "wrong",
    )
    .unwrap_err();
    assert!(error.contains("size mismatch"), "{error}");
}

#[test]
fn htaccess_front_controller_and_error_document_update_rewrite_map() {
    let mut fixture = fixture("rewrites");
    let user = add(&mut fixture, hosting::State::Starting);
    let token = "d".repeat(64);
    fixture
        .store
        .add_domain("shop.example.com", user.id, "public_html", "8.2", &token)
        .unwrap();
    let home = names::home(&fixture.config.user_root, &user.username);
    fs::create_dir_all(home.join("public_html")).unwrap();
    fs::write(home.join("public_html/404.html"), b"missing").unwrap();
    fs::write(
        home.join("public_html/.htaccess"),
        b"RewriteEngine On\nRewriteCond %{REQUEST_FILENAME} !-f\nRewriteCond %{REQUEST_FILENAME} !-d\nRewriteRule ^(.*)$ install.php [L,QSA]\nErrorDocument 404 /404.html\nHeader set X-Bad 1\n",
    )
    .unwrap();
    seed_verified(&fixture, &user, "shop.example.com", &token, 1);
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    runner.mock_output = Some(("dig".to_string(), format!("\"r3panel-verify={token}\"")));
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    let rewrites = fs::read_to_string(fixture.root.join("nginx/rewrites.map")).unwrap();
    assert!(
        rewrites.contains("shop.example.com \"/install.php\";"),
        "{rewrites}"
    );
    assert!(
        rewrites.contains("shop.example.com \"/404.html\";"),
        "{rewrites}"
    );
    let scaffold = fs::read_to_string("scripts/install.sh").unwrap();
    assert!(scaffold
        .contains("if ($r3panel_front != \"\") { rewrite ^ $r3panel_front?$query_string last; }"));
    assert!(scaffold.contains("if ($r3panel_error_404 != \"\")"));
}

#[test]
fn cron_wrapper_spool_replaces_jobs_and_publishes_current() {
    let mut fixture = fixture("cron-wrapper");
    let user = add(&mut fixture, hosting::State::Running);
    let submit_dir = fixture.config.run_dir.join("cron-submit");
    fs::create_dir_all(&submit_dir).unwrap();
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    fs::create_dir_all(names::home(&fixture.config.user_root, &user.username)).unwrap();
    let request = submit_dir.join(format!("{}.crontab", user.username));
    fs::write(&request, b"MAILTO=\"\"\n*/5 * * * * echo wrapper-one\n").unwrap();
    sync_cron_requests(&fixture.config, &mut fixture.store).unwrap();
    let jobs = fixture.store.cron_jobs(user.id).unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].schedule, "*/5 * * * *");
    assert_eq!(jobs[0].command, "echo wrapper-one");
    assert!(!request.exists());
    let result = names::run_dir(&fixture.config.run_dir, &user.username).join("cron/result");
    assert_eq!(fs::read_to_string(&result).unwrap(), "ok 1");
    sync_cron_schedule(&fixture.config, &fixture.store, &mut Runner::mock()).unwrap();
    let current = names::run_dir(&fixture.config.run_dir, &user.username).join("cron/current");
    assert!(fs::read_to_string(&current)
        .unwrap()
        .contains("*/5 * * * * echo wrapper-one"));
    fs::write(&request, b"").unwrap();
    sync_cron_requests(&fixture.config, &mut fixture.store).unwrap();
    assert!(fixture.store.cron_jobs(user.id).unwrap().is_empty());
    assert_eq!(fs::read_to_string(&result).unwrap(), "ok 0");
    fs::write(&request, b"@reboot echo nope\n").unwrap();
    sync_cron_requests(&fixture.config, &mut fixture.store).unwrap();
    assert!(fs::read_to_string(&result).unwrap().starts_with("error:"));
    assert!(!request.exists());
}

#[test]
fn php_reload_marker_tests_and_reloads_configured_services() {
    let fixture = fixture("php-reload");
    let mut runner = Runner::mock();
    queue::request_php_reload(&fixture.config.run_dir).unwrap();
    process_php_reload(&fixture.config, &mut runner).unwrap();
    let result = queue::take_php_reload_result(&fixture.config.run_dir)
        .unwrap()
        .expect("reload result");
    assert!(result.starts_with("ok:"), "{result}");
    assert!(result.contains("reloaded"));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("php-fpm8.2") && line.ends_with("-t")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("systemctl reload php8.2-fpm")));
    assert!(!queue::php_reload_requested(&fixture.config.run_dir).unwrap());
}

#[test]
fn provision_syncs_keys_databases_and_crontab() {
    let mut fixture = fixture("provision-extras");
    let user = add(&mut fixture, hosting::State::Starting);
    let (public_key, fingerprint) = valid_key();
    fixture
        .store
        .add_user_key(user.id, "laptop", &public_key, &fingerprint, 1)
        .unwrap();
    fixture
        .store
        .add_user_database(user.id, "shop_db", 1)
        .unwrap();
    fixture
        .store
        .add_cron_job(user.id, "*/5 * * * *", "php cron.php", true, 60, 128, 1)
        .unwrap();
    // A disabled job must not be written into the crontab.
    fixture
        .store
        .add_cron_job(user.id, "0 3 * * *", "php nightly.php", false, 60, 128, 1)
        .unwrap();
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let key_file = names::authorized_keys_file(&fixture.config.authorized_keys_dir, &user.username);
    assert_eq!(
        fs::read_to_string(&key_file).unwrap(),
        format!("{public_key}\n")
    );
    assert_eq!(
        fs::metadata(&key_file).unwrap().permissions().mode() & 0o777,
        0o644
    );
    assert!(runner.log.iter().any(|line| {
        line.contains("CREATE DATABASE IF NOT EXISTS `shop_db`")
            && line.contains("GRANT SELECT, INSERT, UPDATE, DELETE, CREATE")
            && line.contains("ON `shop_db`.* TO 'shop'@'localhost'")
    }));
    // Disabled jobs are skipped; the helper also clears any legacy user
    // crontabs when migrating to the root dispatcher include.
    assert!(runner
        .log
        .iter()
        .any(|line| line.starts_with("crontab -u shop -r")));
    let wrapper = names::run_dir(&fixture.config.run_dir, &user.username).join("cron/1");
    let schedule = fs::read_to_string(&fixture.config.cron_include).unwrap();
    assert!(schedule.starts_with("# generated by r3panel-helper; do not edit\n"));
    assert!(schedule.contains("*/5 * * * * root '/usr/bin/systemd-run'"));
    assert!(schedule.contains("--unit=r3panel-cron-30000-1"));
    assert!(schedule.contains("--slice=user-30000.slice"));
    assert!(schedule.contains("--uid=shop --gid=shop"));
    assert!(schedule.contains(&format!(
        "'WorkingDirectory={}'",
        names::home(&fixture.config.user_root, &user.username).display()
    )));
    assert!(schedule.contains(&wrapper.display().to_string()));
    assert!(!schedule.contains("nightly.php"));
    assert!(!schedule.contains("cron/2"));
    let script = fs::read_to_string(&wrapper).unwrap();
    assert!(script.contains("ulimit -v 131072"));
    assert!(script.contains("timeout"));
    assert!(script.contains("php cron.php"));
    assert!(script.contains(&format!(
        "{}/logs/cron/1.log",
        names::home(&fixture.config.user_root, &user.username).display()
    )));
    assert!(names::home(&fixture.config.user_root, &user.username)
        .join("logs/cron")
        .is_dir());
}

#[test]
fn invalid_stored_cron_job_fails_provisioning() {
    let mut fixture = fixture("bad-cron");
    let user = add(&mut fixture, hosting::State::Starting);
    fixture
        .store
        .add_cron_job(user.id, "bogus schedule", "echo x", true, 60, 128, 1)
        .unwrap();
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert_eq!(fixture.store.user(user.id).unwrap().unwrap().state, "error");
}

#[test]
fn database_delete_is_dropped_and_revoked_by_helper() {
    let mut fixture = fixture("db-delete");
    let user = add(&mut fixture, hosting::State::Stopped);
    let database = fixture
        .store
        .add_user_database(user.id, "shop_db", 1)
        .unwrap();
    assert!(fixture
        .store
        .mark_database_deleting(user.id, database.id)
        .unwrap());
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("DROP DATABASE IF EXISTS `shop_db`")));
    assert!(runner.log.iter().any(|line| {
        line.contains("REVOKE ALL PRIVILEGES, GRANT OPTION FROM 'shop'@'localhost'")
    }));
    assert!(fixture.store.user_databases(user.id).unwrap().is_empty());
    // A stopped user still keeps file access services; only slice drop-in
    // migration may try-restart them, never enable/disable/start/stop them.
    assert!(runner
        .log
        .iter()
        .filter(|line| line.contains("r3panel-dufs@") || line.contains("r3panel-files@"))
        .all(|line| line.starts_with("systemctl try-restart ")));
    assert!(!runner.log.iter().any(|line| {
        (line.contains("r3panel-dufs@") || line.contains("r3panel-files@"))
            && (line.contains("disable") || line.contains("stop"))
    }));
}

#[test]
fn stopped_user_keeps_file_services_and_clears_crontab() {
    let mut fixture = fixture("stop-keeps-files");
    let user = add(&mut fixture, hosting::State::Stopped);
    let (public_key, fingerprint) = valid_key();
    fixture
        .store
        .add_user_key(user.id, "laptop", &public_key, &fingerprint, 1)
        .unwrap();
    fixture
        .store
        .add_cron_job(user.id, "* * * * *", "echo x", true, 60, 128, 1)
        .unwrap();
    let key_file = names::authorized_keys_file(&fixture.config.authorized_keys_dir, &user.username);
    fs::write(&key_file, format!("{public_key}\n")).unwrap();
    let old_unit = fixture.root.join("systemd/r3panel-app-shop-worker.service");
    fs::write(&old_unit, "old unit").unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    assert_eq!(
        fs::read_to_string(&key_file).unwrap(),
        format!("{public_key}\n")
    );
    assert!(runner
        .log
        .iter()
        .filter(|line| line.contains("r3panel-dufs@") || line.contains("r3panel-files@"))
        .all(|line| line.starts_with("systemctl try-restart ")));
    let schedule = fs::read_to_string(&fixture.config.cron_include).unwrap();
    assert!(!schedule.contains("/cron/1"));
    assert!(!names::run_dir(&fixture.config.run_dir, &user.username)
        .join("cron/1")
        .exists());
}

#[test]
fn delete_stops_file_services_drops_databases_and_removes_keys() {
    let mut fixture = fixture("delete-files");
    let user = add(&mut fixture, hosting::State::Deleting);
    fs::create_dir_all(&user.root).unwrap();
    fs::create_dir_all(names::files_backend_dir(
        &fixture.config.run_dir,
        &user.username,
    ))
    .unwrap();
    let key_file = names::authorized_keys_file(&fixture.config.authorized_keys_dir, &user.username);
    fs::write(&key_file, b"ssh-ed25519 AAAA\n").unwrap();
    fixture
        .store
        .add_user_database(user.id, "shop_db", 1)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    assert!(!key_file.exists());
    assert!(!names::run_dir(&fixture.config.run_dir, &user.username).exists());
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("crontab -u shop -r")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("DROP DATABASE IF EXISTS `shop_db`")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("DROP USER IF EXISTS 'shop'@'localhost'")));
    for expected in [
        "disable --now r3panel-files@shop.socket",
        "stop r3panel-files@shop.service",
        "disable --now r3panel-dufs@shop.service",
    ] {
        assert!(
            runner.log.iter().any(|line| line.contains(expected)),
            "missing {expected}"
        );
    }
    let sshd = fs::read_to_string(&fixture.config.sshd_config).unwrap();
    assert!(!sshd.contains("Match User shop"));
    assert!(sshd.contains("Match Group r3panel-sftp"));
    assert!(sshd.contains("Match all"));
}

#[test]
fn deleting_moves_the_tree_and_marks_deleted() {
    let mut fixture = fixture("delete");
    let user = add(&mut fixture, hosting::State::Deleting);
    fs::create_dir_all(&user.root).unwrap();
    fs::write(Path::new(&user.root).join("index.php"), b"<?php").unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let stored = fixture.store.user(user.id).unwrap().unwrap();
    assert_eq!(stored.state, "deleted");
    assert!(stored.deleted_at.is_some());
    assert!(!Path::new(&user.root).exists());
    assert!(fixture
        .config
        .user_root
        .join(".trash")
        .join(&user.username)
        .exists());
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "helper.delete"));
}

#[test]
fn dns_verification_routes_a_host_to_its_web_path() {
    let mut fixture = fixture("verify-ok");
    let user = add(&mut fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    let token = "a".repeat(64);
    fixture
        .store
        .add_domain("shop.example.com", user.id, "sites/shop", "8.2", &token)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    runner.mock_output = Some(("dig".to_string(), format!("\"r3panel-verify={token}\"")));
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let domain = fixture.store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.status, "verified");
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(map.contains("shop.example.com"));
    let expected_root = names::home(&fixture.config.user_root, &user.username).join("sites/shop");
    assert!(map.contains(&format!("shop.example.com {};", expected_root.display())));
}

#[test]
fn verified_domain_path_routes_render_targets_in_map() {
    let mut fixture = fixture("routes-map");
    let user = add(&mut fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    fixture
        .store
        .set_user_limits(
            user.id,
            user.package_id,
            user.quota_mb,
            user.quota_inodes,
            &user.php,
            &r3panel::packages::UserOverrides {
                max_apps: Some(1),
                ..Default::default()
            },
            2,
        )
        .unwrap();
    let token = "b".repeat(64);
    fixture
        .store
        .add_domain("shop.example.com", user.id, "public_html", "8.2", &token)
        .unwrap();
    let app = fixture
        .store
        .add_app(
            user.id,
            &store::AppFields {
                name: "bot".to_string(),
                runtime: "python".to_string(),
                working_dir: ".".to_string(),
                command: "python3 app.py".to_string(),
                env_json: "{}".to_string(),
                port: Some(3000),
                autostart: true,
                enabled: true,
            },
            3,
        )
        .unwrap();
    let app_route = fixture
        .store
        .add_domain_path_route(
            "shop.example.com",
            "/api/",
            "app",
            Some(app.id),
            None,
            "",
            3,
        )
        .unwrap();
    let static_route = fixture
        .store
        .add_domain_path_route(
            "shop.example.com",
            "/assets/",
            "static",
            None,
            None,
            "sites/assets",
            3,
        )
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    runner.mock_output = Some(("dig".to_string(), format!("\"r3panel-verify={token}\"")));
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(map.contains("map \"$host:$uri\" $r3panel_route"));
    assert!(map.contains(&format!(
        "~^shop\\.example\\.com:/api/(.*)$ r{};",
        app_route.id
    )));
    assert!(map.contains(&format!(
        "~^shop\\.example\\.com:/assets/(.*)$ r{};",
        static_route.id
    )));
    let proxy = format!("http://{}:3000", names::veth_subnet(30_000).user_ip);
    assert!(map.contains(&format!("r{} app;", app_route.id)));
    assert!(map.contains(&format!("r{} {proxy};", app_route.id)));
    assert!(map.contains(&format!("r{} static;", static_route.id)));
    let root = names::home(&fixture.config.user_root, &user.username).join("sites/assets");
    assert!(map.contains(&format!("r{} {};", static_route.id, root.display())));
    assert!(map.contains("map $r3panel_route $r3panel_route_proxy"));
    assert!(map.contains("map $r3panel_route $r3panel_route_root"));
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn per_user_slice_and_rate_map_apply_package_limits_and_cleanup() {
    let mut fixture = fixture("resource-limits");
    let user = add(&mut fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    let token = "c".repeat(64);
    fixture
        .store
        .add_domain("shop.example.com", user.id, "public_html", "8.2", &token)
        .unwrap();
    let fields = r3panel::packages::PackageFields {
        name: "limited".to_string(),
        quota_mb: 0,
        quota_inodes: 0,
        bandwidth_mb: 0,
        cpu_quota_percent: 75,
        memory_limit_mb: 512,
        io_weight: 200,
        max_processes: 64,
        bandwidth_rate_kbps: 128,
        max_domains: 1,
        max_databases: 1,
        max_ssh_keys: 0,
        max_cron_jobs: 0,
        sftp_enabled: true,
        webdav_enabled: true,
        ssh_shell_enabled: false,
        php_enabled: true,
        php_mode: "shared".to_string(),
        max_apps: 0,
        cron_enabled: true,
        default_php: "8.2".to_string(),
    };
    let package = fixture.store.add_package(&fields, 1).unwrap();
    fixture
        .store
        .set_user_limits(
            user.id,
            Some(package.id),
            0,
            0,
            "8.2",
            &r3panel::packages::UserOverrides::default(),
            2,
        )
        .unwrap();
    let slice = plan::slice_dropin_path(&fixture.config, 30_000);
    let dufs_dropin = plan::unit_dropin_path(&fixture.config, &names::dufs_service("shop"));
    let files_dropin = plan::unit_dropin_path(&fixture.config, &names::files_proxy_service("shop"));
    let operator_dropin = fixture
        .config
        .systemd_unit_dir
        .join(plan::slice_dropin_dir(30_000))
        .join("10-operator.conf");
    fs::create_dir_all(operator_dropin.parent().unwrap()).unwrap();
    fs::write(&operator_dropin, "operator policy\n").unwrap();
    let legacy = fixture
        .config
        .systemd_unit_dir
        .join("r3panel-user-shop.slice");
    fs::write(&legacy, "legacy slice\n").unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    runner.mock_output = Some(("dig".to_string(), format!("\"r3panel-verify={token}\"")));
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let content = fs::read_to_string(&slice).unwrap();
    assert!(content.contains("CPUQuota=75%"));
    assert!(content.contains("MemoryMax=512M"));
    assert!(content.contains("MemorySwapMax=0"));
    assert!(content.contains("IOWeight=200"));
    assert!(content.contains("TasksMax=64"));
    assert_eq!(
        fs::read_to_string(&dufs_dropin).unwrap(),
        "# generated by r3panel-helper; do not edit\n[Service]\nSlice=user-30000.slice\n"
    );
    assert_eq!(
        fs::read_to_string(&files_dropin).unwrap(),
        "# generated by r3panel-helper; do not edit\n[Service]\nSlice=user-30000.slice\n"
    );
    assert!(!legacy.exists(), "legacy custom slice was not cleaned up");
    assert!(runner.log.iter().any(|line| line.contains("daemon-reload")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("try-restart r3panel-dufs@shop.service")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("try-restart r3panel-files@shop.service")));
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(
        map.contains("shop.example.com 131072;"),
        "rate map missing shaped rate: {map}"
    );

    // Updating limits for a running user rewrites the slice drop-in; systemd
    // picks up slice property changes on daemon-reload without restarting the
    // per-user file units because their Slice= assignment did not change.
    let mut updated = fields.clone();
    updated.cpu_quota_percent = 25;
    updated.memory_limit_mb = 128;
    updated.max_processes = 16;
    updated.bandwidth_rate_kbps = 64;
    fixture
        .store
        .update_package(package.id, &updated, 3)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    let content = fs::read_to_string(&slice).unwrap();
    assert!(content.contains("CPUQuota=25%"));
    assert!(content.contains("MemoryMax=128M"));
    assert!(content.contains("TasksMax=16"));
    assert!(runner.log.iter().any(|line| line.contains("daemon-reload")));
    assert!(!runner
        .log
        .iter()
        .any(|line| line.contains("try-restart r3panel-dufs@shop.service")));
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(map.contains("shop.example.com 65536;"));

    // Clearing every slice limit removes the slice drop-in while keeping the
    // per-user unit Slice= drop-ins in place.
    let mut cleared = updated.clone();
    cleared.cpu_quota_percent = 0;
    cleared.memory_limit_mb = 0;
    cleared.io_weight = 0;
    cleared.max_processes = 0;
    cleared.bandwidth_rate_kbps = 0;
    fixture
        .store
        .update_package(package.id, &cleared, 4)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert!(!slice.exists());
    assert!(operator_dropin.exists());
    assert!(dufs_dropin.exists());
    assert!(files_dropin.exists());

    // Deleting the user removes its unit drop-ins at the end of reconcile.
    fixture
        .store
        .set_state(user.id, hosting::State::Deleting, 5)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert!(!slice.exists());
    assert!(operator_dropin.exists());
    assert!(!dufs_dropin.exists());
    assert!(!files_dropin.exists());
    assert_eq!(
        fixture.store.user(user.id).unwrap().unwrap().state,
        "deleted"
    );
}

#[test]
fn unverified_or_forged_domains_are_not_routed() {
    let mut fixture = fixture("verify-no");
    let user = add(&mut fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    fixture
        .store
        .add_domain(
            "fake.example.com",
            user.id,
            "public_html",
            "8.2",
            &"b".repeat(64),
        )
        .unwrap();
    fixture.store.mark_verified("fake.example.com", 1).unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let domain = fixture.store.domain("fake.example.com").unwrap().unwrap();
    assert_eq!(domain.status, "pending");
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(!map.contains("fake.example.com"));
}

#[test]
fn purge_removes_expired_rows_and_trash() {
    let mut fixture = fixture("purge");
    let user = add(&mut fixture, hosting::State::Deleted);
    let trash = fixture.config.user_root.join(".trash").join(&user.username);
    fs::create_dir_all(&trash).unwrap();
    let key_file = names::authorized_keys_file(&fixture.config.authorized_keys_dir, &user.username);
    fs::write(&key_file, b"x").unwrap();
    let old = now() - 8 * 86_400;
    fixture
        .store
        .set_state(user.id, hosting::State::Deleted, old)
        .unwrap();
    let mut runner = Runner::mock();
    purge(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert!(fixture.store.user(user.id).unwrap().is_none());
    assert!(!trash.exists());
    assert!(!key_file.exists());
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("crontab -u shop -r")));
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "helper.purge"));
}

#[test]
fn stopping_removes_the_pool_ready_and_crontab() {
    let mut fixture = fixture("stop");
    let user = add(&mut fixture, hosting::State::Stopping);
    let pool = plan::pool_path(&fixture.config, &user.php, &user.username);
    fs::write(&pool, b"[x]\n").unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert_eq!(
        fixture.store.user(user.id).unwrap().unwrap().state,
        "stopped"
    );
    assert!(!pool.exists());
    assert!(!names::ready(&fixture.config.run_dir, &user.username).exists());
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("crontab -u shop -")));
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "helper.stop"));
}

fn seed_verified(fixture: &Fixture, user: &store::User, host: &str, token: &str, at: i64) {
    let mut verified = verified::Verified::open(&fixture.config.verified_db).unwrap();
    verified.upsert_success(host, user.id, token, at).unwrap();
}

#[test]
fn stale_verification_is_refreshed() {
    let mut fixture = fixture("reverify-ok");
    let user = add(&mut fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    let token = "c".repeat(64);
    fixture
        .store
        .add_domain("shop.example.com", user.id, "public_html", "8.2", &token)
        .unwrap();
    fixture.store.mark_verified("shop.example.com", 0).unwrap();
    seed_verified(&fixture, &user, "shop.example.com", &token, 0);
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    runner.mock_output = Some(("dig".to_string(), format!("\"r3panel-verify={token}\"")));
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    let verified_store = verified::Verified::open(&fixture.config.verified_db).unwrap();
    assert!(
        verified_store
            .get("shop.example.com")
            .unwrap()
            .unwrap()
            .verified_at
            > 0
    );
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(map.contains("shop.example.com"));
}

#[test]
fn failed_revalidation_keeps_routing_within_grace() {
    let mut fixture = fixture("reverify-grace");
    let user = add(&mut fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    let token = "d".repeat(64);
    fixture
        .store
        .add_domain("shop.example.com", user.id, "public_html", "8.2", &token)
        .unwrap();
    fixture.store.mark_verified("shop.example.com", 0).unwrap();
    seed_verified(&fixture, &user, "shop.example.com", &token, 0);
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    let verified_store = verified::Verified::open(&fixture.config.verified_db).unwrap();
    assert!(verified_store
        .get("shop.example.com")
        .unwrap()
        .unwrap()
        .failed_at
        .is_some());
    assert_eq!(
        fixture
            .store
            .domain("shop.example.com")
            .unwrap()
            .unwrap()
            .status,
        "failing"
    );
    assert!(fs::read_to_string(&fixture.config.nginx_map)
        .unwrap()
        .contains("shop.example.com"));
}

#[test]
fn failed_revalidation_revokes_after_grace() {
    let mut fixture = fixture("reverify-revoke");
    let user = add(&mut fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    let token = "e".repeat(64);
    fixture
        .store
        .add_domain("shop.example.com", user.id, "public_html", "8.2", &token)
        .unwrap();
    fixture.store.mark_verified("shop.example.com", 0).unwrap();
    seed_verified(&fixture, &user, "shop.example.com", &token, 0);
    let mut verified_store = verified::Verified::open(&fixture.config.verified_db).unwrap();
    verified_store.mark_failure("shop.example.com", 1).unwrap();
    drop(verified_store);
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    let verified_store = verified::Verified::open(&fixture.config.verified_db).unwrap();
    assert!(verified_store.get("shop.example.com").unwrap().is_none());
    assert!(!fs::read_to_string(&fixture.config.nginx_map)
        .unwrap()
        .contains("shop.example.com"));
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "domain.revoked"));
}

#[test]
fn tampered_user_root_is_rejected_without_touching_it() {
    let mut fixture = fixture("tampered-root");
    let user = add(&mut fixture, hosting::State::Starting);
    let evil = fixture.root.join("evil");
    fs::create_dir_all(&evil).unwrap();
    fs::write(evil.join("keep"), b"untouched").unwrap();
    {
        let connection =
            rusqlite::Connection::open(fixture.config.state_dir.join("state.db")).unwrap();
        connection
            .execute(
                "UPDATE users SET root = ?1 WHERE id = ?2",
                rusqlite::params![evil.display().to_string(), user.id],
            )
            .unwrap();
    }
    let tampered = fixture.store.user(user.id).unwrap().unwrap();
    let error = converge(
        &fixture.config,
        &mut fixture.store,
        &mut Runner::mock(),
        &tampered,
    )
    .unwrap_err();
    assert!(error.contains("does not match derived"));
    assert_eq!(fs::read(evil.join("keep")).unwrap(), b"untouched");
}

#[test]
fn symlinked_run_directory_is_rejected() {
    let mut fixture = fixture("symlink-run");
    let user = add(&mut fixture, hosting::State::Starting);
    let target = fixture.root.join("target");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("keep"), b"untouched").unwrap();
    std::os::unix::fs::symlink(
        &target,
        names::run_dir(&fixture.config.run_dir, &user.username),
    )
    .unwrap();
    assert!(converge(
        &fixture.config,
        &mut fixture.store,
        &mut Runner::mock(),
        &user
    )
    .is_err());
    assert_eq!(fs::read(target.join("keep")).unwrap(), b"untouched");
}

#[test]
fn ready_and_dufs_backend_symlinks_are_rejected() {
    let mut fixture = fixture("symlink-files");
    let user = add(&mut fixture, hosting::State::Starting);
    let run = names::run_dir(&fixture.config.run_dir, &user.username);
    fs::create_dir_all(&run).unwrap();
    let target = fixture.root.join("target");
    fs::write(&target, b"untouched").unwrap();
    std::os::unix::fs::symlink(&target, run.join("ready")).unwrap();
    assert!(write_ready(&fixture.config, &user).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"untouched");
    remove_ready(&fixture.config, &user).unwrap();
    assert!(!run.join("ready").exists());

    std::os::unix::fs::symlink(&target, run.join("dufs")).unwrap();
    assert!(ensure_run_dir(&fixture.config, &user, None).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"untouched");
}

#[test]
fn symlinked_public_html_and_tmp_are_rejected() {
    let mut fixture = fixture("symlink-home");
    let user = add(&mut fixture, hosting::State::Starting);
    let home = names::home(&fixture.config.user_root, &user.username);
    fs::create_dir_all(&home).unwrap();
    let target = fixture.root.join("target");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("keep"), b"untouched").unwrap();
    std::os::unix::fs::symlink(&target, home.join("tmp")).unwrap();
    assert!(ensure_tree(&fixture.config, &user, None, false).is_err());
    std::fs::remove_file(home.join("tmp")).unwrap();
    std::os::unix::fs::symlink(&target, home.join("public_html")).unwrap();
    assert!(ensure_tree(&fixture.config, &user, None, false).is_err());
    assert_eq!(fs::read(target.join("keep")).unwrap(), b"untouched");
}

#[test]
fn authorized_keys_symlink_is_rejected() {
    let mut fixture = fixture("keys-symlink");
    let user = add(&mut fixture, hosting::State::Starting);
    let target = fixture.root.join("target");
    fs::write(&target, b"untouched").unwrap();
    std::os::unix::fs::symlink(&target, fixture.root.join("keys/shop")).unwrap();
    assert!(
        write_authorized_keys(&fixture.config, &Runner::mock(), &fixture.store, &user,).is_err()
    );
    assert_eq!(fs::read(&target).unwrap(), b"untouched");
}

#[test]
fn existing_user_must_match_the_hosting_identity() {
    let mut fixture = fixture("identity");
    let user = add(&mut fixture, hosting::State::Starting);
    let root = names::home(&fixture.config.user_root, &user.username);
    let mut runner = Runner::mock();
    runner.mock_output = Some((
        "getent".to_string(),
        "r3panel_30000:x:1234:1234::/:/bin/false".to_string(),
    ));
    assert!(ensure_user(&mut runner, &user, &root, false).is_err());
    runner.mock_output = Some((
        "getent".to_string(),
        "r3panel_30000:x:30000:30000::/:/bin/false".to_string(),
    ));
    ensure_user(&mut runner, &user, &root, false).unwrap();
}

#[test]
fn runtime_slice_properties_set_and_reset_kernel_controls() {
    let limits = packages::EffectiveLimits {
        quota_mb: 0,
        quota_inodes: 0,
        bandwidth_mb: 0,
        cpu_quota_percent: 25,
        memory_limit_mb: 128,
        io_weight: 200,
        max_processes: 16,
        bandwidth_rate_kbps: 0,
        max_domains: 0,
        max_databases: 0,
        max_ssh_keys: 0,
        max_cron_jobs: 0,
        php: "8.2".to_string(),
        sftp_enabled: true,
        webdav_enabled: true,
        ssh_shell_enabled: false,
        php_enabled: true,
        php_mode: "shared".to_string(),
        max_apps: 0,
        cron_enabled: true,
    };
    assert_eq!(
        runtime_slice_properties(Some(&limits)),
        vec![
            "CPUQuota=25%",
            "MemoryMax=128M",
            "MemorySwapMax=0",
            "IOWeight=200",
            "TasksMax=16",
        ]
    );
    assert_eq!(
        runtime_slice_properties(None),
        vec![
            "CPUQuota=",
            "MemoryMax=infinity",
            "MemorySwapMax=infinity",
            "IOWeight=",
            "TasksMax=infinity",
        ]
    );
}

#[test]
fn directory_must_be_root_owned_and_not_group_writable() {
    assert!(trusted_directory(Path::new("/"), true).is_ok());
    assert!(trusted_directory(Path::new("/tmp"), true).is_err());
}

#[test]
fn boot_recreates_runtime_dirs_and_ready_without_full_provision() {
    let mut fx = fixture("boot");
    let user = add(&mut fx, hosting::State::Running);
    fs::create_dir_all(names::home(&fx.config.user_root, &user.username)).unwrap();
    let mut runner = Runner::mock();
    boot(&fx.config, &fx.store, &mut runner).unwrap();
    assert!(names::run_dir(&fx.config.run_dir, &user.username).is_dir());
    assert!(names::files_backend_dir(&fx.config.run_dir, &user.username).is_dir());
    assert!(names::ready(&fx.config.run_dir, &user.username).exists());
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("crontab -u shop -")));
}

#[test]
fn boot_skips_stopped_users() {
    let mut fx = fixture("boot-stopped");
    let stopped = add(&mut fx, hosting::State::Stopped);
    fs::create_dir_all(names::run_dir(&fx.config.run_dir, &stopped.username)).unwrap();
    let mut runner = Runner::mock();
    boot(&fx.config, &fx.store, &mut runner).unwrap();
    assert!(!names::ready(&fx.config.run_dir, &stopped.username).exists());
}

#[test]
fn custom_web_path_directories_are_created_and_symlinks_rejected() {
    let mut fixture = fixture("web-paths");
    let user = add(&mut fixture, hosting::State::Starting);
    fixture
        .store
        .add_domain(
            "shop.example.com",
            user.id,
            "sites/blog/public",
            "8.2",
            &"a".repeat(64),
        )
        .unwrap();
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    let home = names::home(&fixture.config.user_root, &user.username);
    assert!(home.join("sites/blog/public").is_dir());
    assert!(home.join("logs/cron").is_dir());

    // A symlinked path component is refused rather than followed.
    let target = fixture.root.join("outside");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("keep"), b"untouched").unwrap();
    std::os::unix::fs::symlink(&target, home.join("evil")).unwrap();
    fixture
        .store
        .add_domain(
            "evil.example.com",
            user.id,
            "evil/sub",
            "8.2",
            &"b".repeat(64),
        )
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert_eq!(fixture.store.user(user.id).unwrap().unwrap().state, "error");
    assert!(!target.join("sub").exists());
    assert_eq!(fs::read(target.join("keep")).unwrap(), b"untouched");
}

#[test]
fn per_domain_php_versions_get_separate_pools_and_map_sockets() {
    let mut fixture = fixture("domain-php");
    let user = add(&mut fixture, hosting::State::Starting);
    let token = "f".repeat(64);
    fixture
        .store
        .add_domain("a.example.com", user.id, "public_html", "8.2", &token)
        .unwrap();
    fixture
        .store
        .add_domain("b.example.com", user.id, "php85", "8.5", &token)
        .unwrap();
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    runner.mock_output = Some(("dig".to_string(), format!("\"r3panel-verify={token}\"")));
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    assert!(fixture.root.join("pools/8.2/shop.conf").exists());
    assert!(fixture.root.join("pools/8.5/shop.conf").exists());
    let pool85 = fs::read_to_string(fixture.root.join("pools/8.5/shop.conf")).unwrap();
    assert!(pool85.contains("listen = /run/php/php8.5-fpm-shop.sock"));
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(map.contains("a.example.com unix:/run/php/php8.2-fpm-shop.sock;"));
    assert!(map.contains("b.example.com unix:/run/php/php8.5-fpm-shop.sock;"));
}

#[test]
fn password_database_user_is_converged_rotated_disabled_and_redacted() {
    let mut fixture = fixture("database-password");
    let user = add(&mut fixture, hosting::State::Starting);
    let key = secrets::SecretKey::load_or_create(&fixture.config.state_dir).unwrap();
    let first_password = "a".repeat(64);
    let first_sealed = key.seal("shop_db", &first_password).unwrap();
    let database = fixture
        .store
        .add_user_database_with_secret(user.id, "shop_db", Some(&first_sealed), 1)
        .unwrap();
    assert!(database.password_user);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert!(runner.log.iter().any(|line| {
        line.contains("CREATE USER IF NOT EXISTS 'r3panel_db_shop_db'@'localhost'")
            && line.contains("IDENTIFIED BY '<redacted>'")
    }));
    assert!(runner.log.iter().any(|line| {
        line.contains("GRANT SELECT, INSERT, UPDATE, DELETE, CREATE")
            && line.contains("ON `shop_db`.* TO 'r3panel_db_shop_db'@'localhost'")
    }));
    assert!(!runner.log.iter().any(|line| line.contains(&first_password)));

    let second_password = "b".repeat(64);
    let second_sealed = key.seal("shop_db", &second_password).unwrap();
    let rotated = fixture
        .store
        .rotate_database_password(user.id, database.id, &second_sealed, 2)
        .unwrap()
        .unwrap();
    assert_eq!(rotated.password_version, 2);
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert!(runner.log.iter().any(|line| {
        line.contains("ALTER USER 'r3panel_db_shop_db'@'localhost'")
            && line.contains("IDENTIFIED BY '<redacted>'")
    }));
    assert!(!runner
        .log
        .iter()
        .any(|line| line.contains(&second_password)));

    fixture
        .store
        .disable_database_password(user.id, database.id)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("DROP USER IF EXISTS 'r3panel_db_shop_db'@'localhost'")));
    assert!(!runner
        .log
        .iter()
        .any(|line| line.contains("DROP USER IF EXISTS 'shop'@'localhost'")));
}

fn started_stopped_user_with_password_database(
    fixture: &mut Fixture,
) -> (store::User, store::UserDatabase) {
    let user = add(fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    let key = secrets::SecretKey::load_or_create(&fixture.config.state_dir).unwrap();
    let sealed = key.seal("shop_shopdb", "d".repeat(64).as_str()).unwrap();
    let database = fixture
        .store
        .add_user_database_with_secret(user.id, "shop_shopdb", Some(&sealed), 10)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    fixture
        .store
        .set_state(user.id, hosting::State::Stopped, 11)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    let user = fixture.store.user(user.id).unwrap().unwrap();
    let database = fixture.store.user_database(database.id).unwrap().unwrap();
    (user, database)
}

#[test]
fn admin_rename_moves_home_databases_secrets_and_keeps_backup() {
    let mut fixture = fixture("rename");
    let (user, database) = started_stopped_user_with_password_database(&mut fixture);
    let old_home = names::home(&fixture.config.user_root, &user.username);
    let new_home = names::home(&fixture.config.user_root, "store");
    assert!(old_home.is_dir());
    let job = fixture
        .store
        .add_rename_job(user.id, "shop", "store", 20)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let job = fixture.store.rename_job(job.id).unwrap().unwrap();
    assert_eq!(job.status, "completed");
    assert_eq!(job.stage, "completed");
    assert!(!job.backup_dir.is_empty());
    let backup = PathBuf::from(&job.backup_dir);
    assert!(backup.join("manifest.json").is_file());
    assert!(backup.join("state.db").is_file());
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(backup.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["old_username"], json!("shop"));
    assert_eq!(manifest["new_username"], json!("store"));

    let renamed = fixture.store.user(user.id).unwrap().unwrap();
    assert_eq!(renamed.username, "store");
    assert_eq!(renamed.root, new_home.to_string_lossy().into_owned());
    assert!(!old_home.exists());
    assert!(new_home.is_dir());
    let database = fixture.store.user_database(database.id).unwrap().unwrap();
    assert_eq!(database.name, "store_shopdb");
    assert!(database.password_user);
    let key = secrets::SecretKey::load(&fixture.config.state_dir).unwrap();
    let secret = fixture.store.database_secret(database.id).unwrap().unwrap();
    assert_eq!(
        key.open("store_shopdb", &secret.sealed).unwrap(),
        "d".repeat(64)
    );
    assert!(key.open("shop_shopdb", &secret.sealed).is_err());

    assert!(names::authorized_keys_file(&fixture.config.authorized_keys_dir, "store").exists());
    assert!(!names::authorized_keys_file(&fixture.config.authorized_keys_dir, "shop").exists());
    assert!(runner.log.iter().any(|line| {
        line.contains("groupmod -n store shop") || line.contains("usermod -l store -d")
    }));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("CREATE DATABASE `store_shopdb`")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("DROP DATABASE IF EXISTS `shop_shopdb`")));
    assert!(runner.log.iter().any(|line| {
        line.contains("IDENTIFIED BY '<redacted>'") && !line.contains(&"d".repeat(64))
    }));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("enable --now r3panel-dufs@store.service")));
}

#[test]
fn failed_rename_rolls_back_os_home_databases_and_services() {
    let mut fixture = fixture("rename-rollback");
    let (user, database) = started_stopped_user_with_password_database(&mut fixture);
    let old_home = names::home(&fixture.config.user_root, &user.username);
    let new_home = names::home(&fixture.config.user_root, "store");
    let job = fixture
        .store
        .add_rename_job(user.id, "shop", "store", 20)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    runner.fail_on = Some("CREATE DATABASE `store_shopdb`".to_string());
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let job = fixture.store.rename_job(job.id).unwrap().unwrap();
    assert_eq!(job.status, "failed");
    assert_eq!(job.stage, "rolled_back");
    assert!(
        job.error.contains("rename failed and rolled back"),
        "{}",
        job.error
    );
    let restored = fixture.store.user(user.id).unwrap().unwrap();
    assert_eq!(restored.username, "shop");
    assert_eq!(restored.root, old_home.to_string_lossy().into_owned());
    assert!(old_home.is_dir());
    assert!(!new_home.exists());
    let database = fixture.store.user_database(database.id).unwrap().unwrap();
    assert_eq!(database.name, "shop_shopdb");
    let key = secrets::SecretKey::load(&fixture.config.state_dir).unwrap();
    assert_eq!(
        key.open("shop_shopdb", &database_secret(&fixture, database.id))
            .unwrap(),
        "d".repeat(64)
    );
    assert!(
        runner
            .log
            .iter()
            .any(|line| line.contains("groupmod -n shop store")
                || line.contains("usermod -l shop -d"))
    );
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("DROP DATABASE IF EXISTS `store_shopdb`")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("enable --now r3panel-dufs@shop.service")));
}

#[test]
fn rename_cleanup_failure_after_commit_is_retried_not_overwritten() {
    let mut fixture = fixture("rename-cleanup-retry");
    let (user, database) = started_stopped_user_with_password_database(&mut fixture);
    let job = fixture
        .store
        .add_rename_job(user.id, "shop", "store", 20)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    runner.fail_on = Some("enable --now r3panel-dufs@store.service".to_string());
    assert!(reconcile(&fixture.config, &mut fixture.store, &mut runner).is_err());

    let pending = fixture.store.rename_job(job.id).unwrap().unwrap();
    assert_eq!(pending.status, "running");
    assert_eq!(pending.stage, "state_committed");
    assert!(!pending.backup_dir.is_empty());
    assert!(pending.error.contains("cleanup"));
    let renamed = fixture.store.user(user.id).unwrap().unwrap();
    assert_eq!(renamed.username, "store");
    let database = fixture.store.user_database(database.id).unwrap().unwrap();
    assert_eq!(database.name, "store_shopdb");

    let mut retry = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut retry).unwrap();
    let done = fixture.store.rename_job(job.id).unwrap().unwrap();
    assert_eq!(done.status, "completed");
    assert_eq!(done.stage, "completed");
    assert!(done.error.is_empty());
    assert!(retry
        .log
        .iter()
        .any(|line| line.contains("enable --now r3panel-files@store.socket")));
}

fn database_secret(fixture: &Fixture, database_id: i64) -> secrets::SealedSecret {
    fixture
        .store
        .database_secret(database_id)
        .unwrap()
        .unwrap()
        .sealed
}

#[test]
fn os_password_files_reconcile_once_via_chpasswd_and_redact() {
    let mut fixture = fixture("os-password");
    let user = add(&mut fixture, hosting::State::Running);
    let secret = "os password secret 123";
    os_password::stage(&fixture.config.run_dir, user.id, secret).unwrap();
    let staged = os_password::dir(&fixture.config.run_dir).join(user.id.to_string());
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("chpasswd << shop:<redacted>")));
    assert!(!runner.log.iter().any(|line| line.contains(secret)));
    assert!(!staged.exists());

    // With password SSH disabled no secret is consumed or passed to chpasswd.
    os_password::stage(&fixture.config.run_dir, user.id, secret).unwrap();
    fixture.config.ssh_password_auth = false;
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert!(!runner.log.iter().any(|line| line.contains("chpasswd <<")));
    assert!(!staged.exists());
}

#[test]
fn existing_account_keeps_synced_password_on_reprovision() {
    let mut fixture = fixture("existing-password");
    let user = add(&mut fixture, hosting::State::Starting);
    let root = names::home(&fixture.config.user_root, &user.username);
    let mut runner = Runner::mock();
    runner.mock_output = Some((
        "getent".to_string(),
        "shop:x:30000:30000::/home/shop:/usr/sbin/nologin".to_string(),
    ));
    ensure_user(&mut runner, &user, &root, true).unwrap();
    assert!(!runner.log.iter().any(|line| line.contains("usermod")));
    runner.log.clear();
    ensure_user(&mut runner, &user, &root, false).unwrap();
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("usermod --password *")));
}

fn bandwidth_package(fixture: &mut Fixture, bandwidth_mb: u64) -> r3panel::packages::Package {
    let fields = r3panel::packages::PackageFields {
        name: "small".to_string(),
        quota_mb: 0,
        quota_inodes: 0,
        bandwidth_mb,
        cpu_quota_percent: 0,
        memory_limit_mb: 0,
        io_weight: 0,
        max_processes: 0,
        bandwidth_rate_kbps: 0,
        max_domains: 1,
        max_databases: 1,
        max_ssh_keys: 0,
        max_cron_jobs: 0,
        sftp_enabled: true,
        webdav_enabled: true,
        ssh_shell_enabled: false,
        php_enabled: true,
        php_mode: "shared".to_string(),
        max_apps: 0,
        cron_enabled: true,
        default_php: "8.2".to_string(),
    };
    fixture.store.add_package(&fields, 1).unwrap()
}

fn bandwidth_setup(fixture: &mut Fixture, policy: &str, bandwidth_mb: u64) -> store::User {
    let user = add(fixture, hosting::State::Running);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    fixture
        .store
        .add_domain(
            "shop.example.com",
            user.id,
            "public_html",
            "8.2",
            &"a".repeat(64),
        )
        .unwrap();
    let package = bandwidth_package(fixture, bandwidth_mb);
    fixture
        .store
        .set_user_limits(
            user.id,
            Some(package.id),
            0,
            0,
            "8.2",
            &r3panel::packages::UserOverrides::default(),
            2,
        )
        .unwrap();
    fixture.config.bandwidth_policy = policy.to_string();
    user
}

fn log_line(timestamp: i64, host: &str, uri: &str, bytes: u64) -> String {
    format!(r#"{{"ts":{timestamp},"host":"{host}","uri":"{uri}","status":200,"bytes":{bytes}}}"#)
}

#[test]
#[allow(clippy::cognitive_complexity)]
fn bandwidth_tally_accounts_logs_and_enforces_http_limit() {
    use std::io::Write as _;

    let mut fixture = fixture("bandwidth-http");
    let user = bandwidth_setup(&mut fixture, "http_limit", 1);
    let now = 1_767_225_600i64;
    let period = r3panel::bandwidth::current_period(now);
    let log = fixture.config.nginx_bandwidth_log.clone();
    fs::write(
        &log,
        format!(
            "{}\n{}\n",
            log_line(now, "shop.example.com", "/", 600 * 1024),
            log_line(now, "panel.example.com", "/files/shop/a", 500 * 1024),
        ),
    )
    .unwrap();
    bandwidth_tally::sync(&fixture.config, &mut fixture.store, now).unwrap();
    let record = fixture
        .store
        .bandwidth_record(user.id, &period)
        .unwrap()
        .unwrap();
    assert_eq!(record.bytes, 1_100 * 1024);
    assert!(record.limited_at.is_some());
    assert_eq!(record.warned_period.as_deref(), Some(period.as_str()));
    assert!(names::bandwidth_limited(&fixture.config.run_dir, &user.username).exists());
    fs::remove_file(names::bandwidth_limited(
        &fixture.config.run_dir,
        &user.username,
    ))
    .unwrap();
    bandwidth_tally::sync_marker_for_user(&fixture.config, &fixture.store, &user, now).unwrap();
    assert!(names::bandwidth_limited(&fixture.config.run_dir, &user.username).exists());
    let actions = audit_actions(&fixture);
    assert!(actions
        .iter()
        .any(|(action, actor)| action == "bandwidth.warning" && actor.is_none()));
    assert!(actions
        .iter()
        .any(|(action, actor)| action == "bandwidth.limit" && actor.is_none()));
    let cursor = fixture.store.bandwidth_cursor().unwrap().unwrap();
    assert_eq!(cursor.offset as u64, fs::metadata(&log).unwrap().len());
    let audits_before = audit_actions(&fixture).len();
    bandwidth_tally::sync(&fixture.config, &mut fixture.store, now).unwrap();
    assert_eq!(
        fixture
            .store
            .bandwidth_record(user.id, &period)
            .unwrap()
            .unwrap()
            .bytes,
        1_100 * 1024
    );
    assert_eq!(audit_actions(&fixture).len(), audits_before);

    // A trailing partial line stays unprocessed until its newline arrives.
    let extra = log_line(now, "shop.example.com", "/partial", 10 * 1024);
    let split = extra.len() / 2;
    let mut file = fs::OpenOptions::new().append(true).open(&log).unwrap();
    file.write_all(&extra.as_bytes()[..split]).unwrap();
    file.flush().unwrap();
    bandwidth_tally::sync(&fixture.config, &mut fixture.store, now).unwrap();
    assert_eq!(
        fixture
            .store
            .bandwidth_record(user.id, &period)
            .unwrap()
            .unwrap()
            .bytes,
        1_100 * 1024
    );
    file.write_all(extra.as_bytes()[split..].as_ref()).unwrap();
    file.write_all(b"\n").unwrap();
    file.flush().unwrap();
    bandwidth_tally::sync(&fixture.config, &mut fixture.store, now).unwrap();
    assert_eq!(
        fixture
            .store
            .bandwidth_record(user.id, &period)
            .unwrap()
            .unwrap()
            .bytes,
        1_110 * 1024
    );

    // Replacing/truncating the log resets the cursor and counts the new file.
    fs::write(
        &log,
        format!("{}\n", log_line(now, "shop.example.com", "/new", 5 * 1024)),
    )
    .unwrap();
    bandwidth_tally::sync(&fixture.config, &mut fixture.store, now).unwrap();
    assert_eq!(
        fixture
            .store
            .bandwidth_record(user.id, &period)
            .unwrap()
            .unwrap()
            .bytes,
        1_115 * 1024
    );

    // Raising the effective limit clears the stored flag and nginx marker.
    fixture
        .store
        .set_user_limits(
            user.id,
            user.package_id,
            0,
            0,
            "8.2",
            &r3panel::packages::UserOverrides {
                bandwidth_mb: Some(2),
                ..r3panel::packages::UserOverrides::default()
            },
            now,
        )
        .unwrap();
    bandwidth_tally::sync(&fixture.config, &mut fixture.store, now).unwrap();
    assert!(fixture
        .store
        .bandwidth_record(user.id, &period)
        .unwrap()
        .unwrap()
        .limited_at
        .is_none());
    assert!(!names::bandwidth_limited(&fixture.config.run_dir, &user.username).exists());
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, actor)| action == "bandwidth.cleared" && actor.is_none()));
}

#[test]
fn bandwidth_notify_warns_without_gating_and_new_month_clears() {
    let mut fixture = fixture("bandwidth-notify");
    let user = bandwidth_setup(&mut fixture, "notify", 1);
    let now = 1_767_225_600i64;
    let period = r3panel::bandwidth::current_period(now);
    let log = fixture.config.nginx_bandwidth_log.clone();
    fs::write(
        &log,
        format!("{}\n", log_line(now, "shop.example.com", "/", 1_100 * 1024)),
    )
    .unwrap();
    bandwidth_tally::sync(&fixture.config, &mut fixture.store, now).unwrap();
    let record = fixture
        .store
        .bandwidth_record(user.id, &period)
        .unwrap()
        .unwrap();
    assert_eq!(record.bytes, 1_100 * 1024);
    assert!(record.limited_at.is_none());
    assert_eq!(record.warned_period.as_deref(), Some(period.as_str()));
    assert!(!names::bandwidth_limited(&fixture.config.run_dir, &user.username).exists());
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "bandwidth.warning"));
    assert!(!audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "bandwidth.limit"));

    fixture.config.bandwidth_policy = "http_limit".to_string();
    bandwidth_tally::sync(&fixture.config, &mut fixture.store, now).unwrap();
    assert!(fixture
        .store
        .bandwidth_record(user.id, &period)
        .unwrap()
        .unwrap()
        .limited_at
        .is_some());
    assert!(names::bandwidth_limited(&fixture.config.run_dir, &user.username).exists());

    let next_month = now + 32 * 86_400;
    bandwidth_tally::sync_marker_for_user(&fixture.config, &fixture.store, &user, next_month)
        .unwrap();
    assert!(!names::bandwidth_limited(&fixture.config.run_dir, &user.username).exists());
    bandwidth_tally::sync(&fixture.config, &mut fixture.store, next_month).unwrap();
    assert!(fixture
        .store
        .bandwidth_record(user.id, &period)
        .unwrap()
        .unwrap()
        .limited_at
        .is_none());
    assert!(!names::bandwidth_limited(&fixture.config.run_dir, &user.username).exists());
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "bandwidth.cleared"));
}

#[test]
fn bandwidth_tally_prunes_usage_older_than_retention() {
    let mut fixture = fixture("bandwidth-retention");
    let user = bandwidth_setup(&mut fixture, "none", 0);
    let now = 1_767_225_600i64; // 2026-01-01 UTC
    fixture.config.bandwidth_retention_months = 2;
    let cursor = store::BandwidthCursor {
        path: fixture.config.nginx_bandwidth_log.display().to_string(),
        dev: 1,
        inode: 2,
        offset: 0,
    };
    fixture
        .store
        .apply_bandwidth_tally(
            &cursor,
            &[
                (user.id, "2025-11".to_string(), 10),
                (user.id, "2025-12".to_string(), 20),
                (user.id, "2026-01".to_string(), 30),
            ],
            now,
        )
        .unwrap();
    bandwidth_tally::sync(&fixture.config, &mut fixture.store, now).unwrap();
    assert_eq!(
        fixture.store.bandwidth_summary("2025-11").unwrap().0,
        0,
        "oldest month should be pruned"
    );
    assert_eq!(fixture.store.bandwidth_summary("2025-12").unwrap().0, 20);
    assert_eq!(fixture.store.bandwidth_summary("2026-01").unwrap().0, 30);
}

#[test]
fn update_job_is_claimed_from_queue_marker_and_recorded_once() {
    let mut fixture = fixture("update-claim");
    let job = fixture.store.add_update_job("0.9.1", 30).unwrap();
    queue::request_update(&fixture.config.run_dir).unwrap();
    assert!(queue::update_requested(&fixture.config.run_dir).unwrap());
    let claimed = claim_update_job(&fixture.config, &mut fixture.store)
        .unwrap()
        .unwrap();
    assert_eq!(claimed.id, job.id);
    assert_eq!(claimed.status, "running");
    assert_eq!(claimed.target_version, "0.9.1");
    assert!(!queue::update_requested(&fixture.config.run_dir).unwrap());
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "update.helper.start"));

    // A stale marker for a running job is cleared without claiming it again.
    queue::request_update(&fixture.config.run_dir).unwrap();
    assert!(claim_update_job(&fixture.config, &mut fixture.store)
        .unwrap()
        .is_none());
    assert!(!queue::update_requested(&fixture.config.run_dir).unwrap());

    fixture
        .store
        .finish_update_job(job.id, "failed", "rolled_back", "", "boom", 40)
        .unwrap();
    queue::request_update(&fixture.config.run_dir).unwrap();
    assert!(claim_update_job(&fixture.config, &mut fixture.store)
        .unwrap()
        .is_none());
    assert!(!queue::update_requested(&fixture.config.run_dir).unwrap());
}

#[test]
fn update_check_is_claimed_from_queue_marker_and_recorded_once() {
    let mut fixture = fixture("update-check");
    let requested = fixture.store.begin_update_check(20).unwrap().unwrap();
    assert_eq!(requested.status, "pending");
    queue::request_update_check(&fixture.config.run_dir).unwrap();
    assert!(queue::update_check_requested(&fixture.config.run_dir).unwrap());
    let claimed = claim_update_check(&fixture.config, &mut fixture.store)
        .unwrap()
        .unwrap();
    assert_eq!(claimed.status, "running");
    assert!(claimed.started_at.is_some());
    assert!(!queue::update_check_requested(&fixture.config.run_dir).unwrap());
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "update.check.start"));
    control::complete_update_check(&mut fixture.store, &fixture.config, "0.12.0", 21).unwrap();
    let stored = fixture.store.update_check().unwrap();
    assert_eq!(stored.status, "completed");
    assert_eq!(stored.latest_version, "0.12.0");
    assert_eq!(stored.checked_at, Some(21));
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "update.check.complete"));

    queue::request_update_check(&fixture.config.run_dir).unwrap();
    assert!(claim_update_check(&fixture.config, &mut fixture.store)
        .unwrap()
        .is_none());
    assert!(!queue::update_check_requested(&fixture.config.run_dir).unwrap());

    fixture.store.begin_update_check(30).unwrap();
    assert!(fixture.store.claim_update_check(31).unwrap().is_some());
    control::recover_stale_update_check(&mut fixture.store, 32).unwrap();
    let recovered = fixture.store.update_check().unwrap();
    assert_eq!(recovered.status, "failed");
    assert_eq!(recovered.latest_version, "0.12.0");
    assert!(recovered.error.contains("interrupted"));
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "update.check.failed"));
}

#[test]
fn orphaned_update_failure_records_only_active_jobs() {
    let mut fixture = fixture("update-orphan");
    let job = fixture.store.add_update_job("0.9.2", 50).unwrap();
    assert!(fixture
        .store
        .claim_update_job(job.id, 51)
        .unwrap()
        .is_some());
    record_orphaned_update_failure(&fixture.config, &job, "worker_failed", "boom\nline").unwrap();
    let stored = fixture.store.latest_update_job().unwrap().unwrap();
    assert_eq!(stored.status, "failed");
    assert_eq!(stored.stage, "worker_failed");
    assert_eq!(stored.error, "boom line");
    assert!(stored.finished_at.is_some());
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "update.failed"));

    let next = fixture.store.add_update_job("0.9.3", 60).unwrap();
    assert!(fixture
        .store
        .finish_update_job(next.id, "completed", "completed", "/tmp/backup", "", 61)
        .unwrap()
        .is_some());
    record_orphaned_update_failure(&fixture.config, &next, "worker_failed", "late").unwrap();
    let completed = fixture.store.latest_update_job().unwrap().unwrap();
    assert_eq!(completed.status, "completed");
    assert_eq!(completed.error, "");
}

#[test]
fn php_worker_app_sync_and_composer_deploy_update_diagnostics() {
    let mut fixture = fixture("php-app-worker");
    let user = add(&mut fixture, hosting::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    fixture
        .store
        .set_user_limits(
            user.id,
            user.package_id,
            user.quota_mb,
            user.quota_inodes,
            &user.php,
            &r3panel::packages::UserOverrides {
                max_apps: Some(2),
                ..Default::default()
            },
            2,
        )
        .unwrap();
    let app = fixture
        .store
        .add_app(
            user.id,
            &store::AppFields {
                name: "worker".to_string(),
                runtime: "php".to_string(),
                working_dir: "worker".to_string(),
                command: "php worker.php".to_string(),
                env_json: r#"{"MODE":"worker"}"#.to_string(),
                port: None,
                autostart: true,
                enabled: true,
            },
            3,
        )
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let unit = fixture.root.join("systemd/r3panel-app-shop-worker.service");
    let unit_text = fs::read_to_string(&unit).unwrap();
    assert!(unit_text.contains("ExecStart=\"/usr/bin/php8.2\" \"worker.php\""));
    assert!(unit_text.contains("Restart=always"));
    assert!(unit_text.contains("RestartSec=3"));
    let status = fixture.store.app_status(app.id).unwrap().unwrap();
    assert_eq!(status.state, "active");
    assert_eq!(status.pid, 4242);

    let worker_dir = fixture.config.user_root.join(&user.username).join("worker");
    fs::create_dir_all(&worker_dir).unwrap();
    let job = fixture
        .store
        .create_app_deployment(app.id, user.id, 4)
        .unwrap();
    let deploy_before = runner.log.len();
    sync_app_deployments(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    let deploy_log = runner.log[deploy_before..].join("\n");
    assert!(deploy_log.contains("/usr/bin/systemd-run"));
    assert!(deploy_log.contains("--slice=user-30000.slice"));
    assert!(deploy_log.contains("--uid=shop"));
    assert!(deploy_log.contains("--working-directory="));
    assert!(deploy_log.contains("/usr/bin/composer install --no-dev"));
    let deployed = fixture.store.app_deployment(job.id).unwrap().unwrap();
    assert_eq!(deployed.status, "completed");
    assert_eq!(deployed.output, "mock composer deploy ok\n");
    assert!(fixture
        .store
        .latest_app_deployment(app.id)
        .unwrap()
        .is_some());
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "app.deploy.completed"));
    assert!(fixture
        .store
        .notifications(user.id, 10)
        .unwrap()
        .iter()
        .any(|item| item.category == "deploy"));

    let python_app = fixture
        .store
        .add_app(
            user.id,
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
            5,
        )
        .unwrap();
    let failed_job = fixture
        .store
        .create_app_deployment(python_app.id, user.id, 6)
        .unwrap();
    sync_app_deployments(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    let failed = fixture
        .store
        .app_deployment(failed_job.id)
        .unwrap()
        .unwrap();
    assert_eq!(failed.status, "failed");
    assert_eq!(
        failed.error,
        "deploy is only supported for php runtime apps"
    );
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "app.deploy.failed"));
    let missing = fixture.store.app_by_id(0).unwrap();
    assert!(missing.is_none());
}

#[test]
fn suspended_user_blocks_files_ssh_apps_cron_and_database_grants() {
    let mut fixture = fixture("suspend-runtime");
    let user = add(&mut fixture, hosting::State::Suspended);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, &user.username)).unwrap();
    fixture
        .store
        .set_user_limits(
            user.id,
            user.package_id,
            user.quota_mb,
            user.quota_inodes,
            &user.php,
            &r3panel::packages::UserOverrides {
                max_apps: Some(2),
                sftp_enabled: Some(true),
                webdav_enabled: Some(true),
                ..Default::default()
            },
            2,
        )
        .unwrap();
    let (public_key, fingerprint) = valid_key();
    fixture
        .store
        .add_user_key(user.id, "laptop", &public_key, &fingerprint, 3)
        .unwrap();
    fixture
        .store
        .add_user_database(user.id, "shop_db", 3)
        .unwrap();
    fixture
        .store
        .add_cron_job(user.id, "*/5 * * * *", "echo hi", true, 60, 128, 3)
        .unwrap();
    fixture
        .store
        .add_app(
            user.id,
            &store::AppFields {
                name: "worker".to_string(),
                runtime: "php".to_string(),
                working_dir: ".".to_string(),
                command: "php worker.php".to_string(),
                env_json: "{}".to_string(),
                port: None,
                autostart: true,
                enabled: true,
            },
            3,
        )
        .unwrap();
    let key_file = names::authorized_keys_file(&fixture.config.authorized_keys_dir, &user.username);
    fs::write(&key_file, format!("{public_key}\n")).unwrap();
    let old_unit = fixture.root.join("systemd/r3panel-app-shop-worker.service");
    fs::write(&old_unit, "old unit").unwrap();
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    assert!(!names::ready(&fixture.config.run_dir, &user.username).exists());
    assert!(!key_file.exists());
    assert!(!old_unit.exists());
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("disable --now r3panel-app-shop-worker.service")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("REVOKE ALL PRIVILEGES, GRANT OPTION FROM 'shop'@'localhost'")));
    assert!(!runner
        .log
        .iter()
        .any(|line| line.contains("GRANT SELECT, INSERT") && line.contains("shop_db")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("disable --now r3panel-dufs@shop.service")));
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(!map.contains("shop unix:"));
    assert!(fixture.store.user(user.id).unwrap().unwrap().state == "suspended");

    let resumed = fixture.store.resume_user(user.id, 10).unwrap().unwrap();
    assert_eq!(resumed.state, "stopped");
    queue::enqueue(&fixture.config.run_dir, user.id).unwrap();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert!(key_file.exists());
    assert!(runner.log.iter().any(|line| {
        line.contains("GRANT SELECT, INSERT, UPDATE, DELETE, CREATE")
            && line.contains("ON `shop_db`.* TO 'shop'@'localhost'")
    }));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("gpasswd -a shop r3panel-sftp")));
}
