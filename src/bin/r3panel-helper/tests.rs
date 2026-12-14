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
    fs::create_dir_all(root.join("tenants")).unwrap();
    fs::create_dir_all(root.join("pools")).unwrap();
    fs::create_dir_all(root.join("nginx")).unwrap();
    fs::create_dir_all(root.join("keys")).unwrap();
    let config = config::Config {
        state_dir: root.join("state"),
        run_dir: root.join("run"),
        tenant_root: root.join("tenants"),
        php_pool_dir: root.join("pools").display().to_string(),
        nginx_map: root.join("nginx/tenants.map"),
        authorized_keys_dir: root.join("keys"),
        sshd_config: root.join("nginx/sshd.conf"),
        verified_db: root.join("verified/verified.db"),
        quota_backend: "none".to_string(),
        ..config::Config::default()
    };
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

fn add(fixture: &mut Fixture, state: tenants::State) -> store::Tenant {
    let tenant = fixture
        .store
        .add_tenant(
            &store::NewTenant {
                username: "shop".to_string(),
                php: "8.2".to_string(),
                quota_mb: 0,
            },
            1,
            30_000,
            &fixture.config.tenant_root,
        )
        .unwrap();
    fixture.store.set_state(tenant.id, state, 2).unwrap();
    fixture.store.tenant(tenant.id).unwrap().unwrap()
}

#[test]
fn starting_tenant_is_provisioned_and_marked_running() {
    let mut fixture = fixture("provision");
    let tenant = add(&mut fixture, tenants::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, tenant.id)).unwrap();
    queue::enqueue(&fixture.config.run_dir, tenant.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let stored = fixture.store.tenant(tenant.id).unwrap().unwrap();
    assert_eq!(stored.state, "running");
    assert!(runner.log.iter().any(|line| line.contains("useradd")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("CREATE DATABASE")));
    assert!(runner.log.iter().any(|line| line.contains("enable --now")));
    assert!(queue::pending(&fixture.config.run_dir).unwrap().is_empty());
    assert!(fixture.root.join("pools/r3panel_30000.conf").exists());
    assert!(names::ready(&fixture.config.run_dir, tenant.id).exists());
    assert!(names::run_dir(&fixture.config.run_dir, tenant.id)
        .join("cron")
        .exists());
    assert!(names::files_socket(&fixture.config.run_dir, tenant.id)
        .parent()
        .unwrap()
        .join("dufs")
        .is_dir());
    assert!(names::authorized_keys_file(&fixture.config.authorized_keys_dir, tenant.id).exists());
    let sshd = fs::read_to_string(&fixture.config.sshd_config).unwrap();
    assert!(sshd.contains("AuthorizedKeysFile"));
    assert!(sshd.contains("Match User r3panel_30000"));
    assert!(sshd.contains("ForceCommand internal-sftp -d /30000"));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("enable --now r3panel-dufs@30000.service")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("enable --now r3panel-files@30000.socket")));
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, user)| action == "helper.provision" && user.is_none()));
}

#[test]
fn deleting_moves_the_tree_and_marks_deleted() {
    let mut fixture = fixture("delete");
    let tenant = add(&mut fixture, tenants::State::Deleting);
    fs::create_dir_all(&tenant.root).unwrap();
    fs::write(Path::new(&tenant.root).join("index.php"), b"<?php").unwrap();
    queue::enqueue(&fixture.config.run_dir, tenant.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let stored = fixture.store.tenant(tenant.id).unwrap().unwrap();
    assert_eq!(stored.state, "deleted");
    assert!(stored.deleted_at.is_some());
    assert!(!Path::new(&tenant.root).exists());
    assert!(!names::ready(&fixture.config.run_dir, tenant.id).exists());
    assert!(fixture
        .config
        .tenant_root
        .join(".trash")
        .join(tenant.id.to_string())
        .exists());
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "helper.delete"));
}

#[test]
fn dns_verification_routes_a_host() {
    let mut fixture = fixture("verify-ok");
    let tenant = add(&mut fixture, tenants::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, tenant.id)).unwrap();
    let token = "a".repeat(64);
    fixture
        .store
        .add_domain("shop.example.com", tenant.id, &token)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, tenant.id).unwrap();
    let mut runner = Runner::mock();
    runner.mock_output = Some(("dig".to_string(), format!("\"r3panel-verify={token}\"")));
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let domain = fixture.store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.status, "verified");
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(map.contains("shop.example.com"));
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "domain.verified"));
}

#[test]
fn unverified_or_forged_domains_are_not_routed() {
    let mut fixture = fixture("verify-no");
    let tenant = add(&mut fixture, tenants::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, tenant.id)).unwrap();
    fixture
        .store
        .add_domain("fake.example.com", tenant.id, &"b".repeat(64))
        .unwrap();
    // The panel database can claim anything; the map must ignore it.
    fixture.store.mark_verified("fake.example.com", 1).unwrap();
    queue::enqueue(&fixture.config.run_dir, tenant.id).unwrap();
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
    let tenant = add(&mut fixture, tenants::State::Deleted);
    let trash = fixture
        .config
        .tenant_root
        .join(".trash")
        .join(tenant.id.to_string());
    fs::create_dir_all(&trash).unwrap();
    let old = now() - 8 * 86_400;
    fixture
        .store
        .set_state(tenant.id, tenants::State::Deleted, old)
        .unwrap();
    let mut runner = Runner::mock();
    purge(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert!(fixture.store.tenant(tenant.id).unwrap().is_none());
    assert!(!trash.exists());
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "helper.purge"));
}

#[test]
fn stopping_removes_the_pool_and_disables_the_timer() {
    let mut fixture = fixture("stop");
    let tenant = add(&mut fixture, tenants::State::Stopping);
    let pool = plan::pool_path(&fixture.config, &tenant.php, tenant.id);
    fs::write(
        &pool, b"[x]
",
    )
    .unwrap();
    queue::enqueue(&fixture.config.run_dir, tenant.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    assert_eq!(
        fixture.store.tenant(tenant.id).unwrap().unwrap().state,
        "stopped"
    );
    assert!(!pool.exists());
    assert!(!names::ready(&fixture.config.run_dir, tenant.id).exists());
    assert!(runner.log.iter().any(|line| line.contains("disable --now")));
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "helper.stop"));
}

fn seed_verified(fixture: &Fixture, tenant: &store::Tenant, host: &str, token: &str, at: i64) {
    let mut store = verified::Verified::open(&fixture.config.verified_db).unwrap();
    store.upsert_success(host, tenant.id, token, at).unwrap();
}

#[test]
fn stale_verification_is_refreshed() {
    let mut fixture = fixture("reverify-ok");
    let tenant = add(&mut fixture, tenants::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, tenant.id)).unwrap();
    let token = "c".repeat(64);
    fixture
        .store
        .add_domain("shop.example.com", tenant.id, &token)
        .unwrap();
    fixture.store.mark_verified("shop.example.com", 0).unwrap();
    seed_verified(&fixture, &tenant, "shop.example.com", &token, 0);
    queue::enqueue(&fixture.config.run_dir, tenant.id).unwrap();

    let mut runner = Runner::mock();
    runner.mock_output = Some(("dig".to_string(), format!("\"r3panel-verify={token}\"")));
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let verified_store = verified::Verified::open(&fixture.config.verified_db).unwrap();
    let entry = verified_store
        .get("shop.example.com")
        .unwrap()
        .expect("entry remains");
    assert!(entry.verified_at > 0);
    assert!(entry.failed_at.is_none());
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(map.contains("shop.example.com"));
}

#[test]
fn failed_revalidation_keeps_routing_within_grace() {
    let mut fixture = fixture("reverify-grace");
    let tenant = add(&mut fixture, tenants::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, tenant.id)).unwrap();
    let token = "d".repeat(64);
    fixture
        .store
        .add_domain("shop.example.com", tenant.id, &token)
        .unwrap();
    fixture.store.mark_verified("shop.example.com", 0).unwrap();
    seed_verified(&fixture, &tenant, "shop.example.com", &token, 0);
    queue::enqueue(&fixture.config.run_dir, tenant.id).unwrap();

    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let verified_store = verified::Verified::open(&fixture.config.verified_db).unwrap();
    let entry = verified_store
        .get("shop.example.com")
        .unwrap()
        .expect("entry kept during grace");
    assert!(entry.failed_at.is_some());
    let domain = fixture.store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.status, "failing");
    assert!(domain.failed_at.is_some());
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(map.contains("shop.example.com"));
}

#[test]
fn failed_revalidation_revokes_after_grace() {
    let mut fixture = fixture("reverify-revoke");
    let tenant = add(&mut fixture, tenants::State::Starting);
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, tenant.id)).unwrap();
    let token = "e".repeat(64);
    fixture
        .store
        .add_domain("shop.example.com", tenant.id, &token)
        .unwrap();
    fixture.store.mark_verified("shop.example.com", 0).unwrap();
    seed_verified(&fixture, &tenant, "shop.example.com", &token, 0);
    let mut verified_store = verified::Verified::open(&fixture.config.verified_db).unwrap();
    verified_store.mark_failure("shop.example.com", 1).unwrap();
    drop(verified_store);
    queue::enqueue(&fixture.config.run_dir, tenant.id).unwrap();

    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let verified_store = verified::Verified::open(&fixture.config.verified_db).unwrap();
    assert!(verified_store.get("shop.example.com").unwrap().is_none());
    let map = fs::read_to_string(&fixture.config.nginx_map).unwrap();
    assert!(!map.contains("shop.example.com"));
    assert_eq!(
        fixture
            .store
            .domain("shop.example.com")
            .unwrap()
            .unwrap()
            .status,
        "pending"
    );
    assert!(audit_actions(&fixture)
        .iter()
        .any(|(action, _)| action == "domain.revoked"));
}

#[test]
fn shell_quote_escapes_single_quotes_and_spaces() {
    assert_eq!(shell_quote("/srv/a b"), "'/srv/a b'");
    assert_eq!(shell_quote("a'b"), "'a'\\''b'");
}

#[test]
fn tampered_tenant_root_is_rejected_without_touching_it() {
    let mut fixture = fixture("tampered-root");
    let tenant = add(&mut fixture, tenants::State::Starting);
    let evil = fixture.root.join("evil");
    fs::create_dir_all(&evil).unwrap();
    fs::write(evil.join("keep"), b"untouched").unwrap();
    {
        let connection =
            rusqlite::Connection::open(fixture.config.state_dir.join("state.db")).unwrap();
        connection
            .execute(
                "UPDATE tenants SET root = ?1 WHERE id = ?2",
                rusqlite::params![evil.display().to_string(), tenant.id],
            )
            .unwrap();
    }
    let tampered = fixture.store.tenant(tenant.id).unwrap().unwrap();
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
    let tenant = add(&mut fixture, tenants::State::Starting);
    let target = fixture.root.join("target");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("keep"), b"untouched").unwrap();
    std::os::unix::fs::symlink(&target, names::run_dir(&fixture.config.run_dir, tenant.id))
        .unwrap();
    assert!(converge(
        &fixture.config,
        &mut fixture.store,
        &mut Runner::mock(),
        &tenant,
    )
    .is_err());
    assert_eq!(fs::read(target.join("keep")).unwrap(), b"untouched");
}

#[test]
fn ready_and_cron_symlinks_are_rejected() {
    let mut fixture = fixture("symlink-files");
    let tenant = add(&mut fixture, tenants::State::Starting);
    let run = names::run_dir(&fixture.config.run_dir, tenant.id);
    fs::create_dir_all(&run).unwrap();
    let target = fixture.root.join("target");
    fs::write(&target, b"untouched").unwrap();

    std::os::unix::fs::symlink(&target, run.join("ready")).unwrap();
    assert!(write_ready(&fixture.config, &tenant).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"untouched");
    remove_ready(&fixture.config, &tenant).unwrap();
    assert!(!run.join("ready").exists());
    assert_eq!(fs::read(&target).unwrap(), b"untouched");

    std::os::unix::fs::symlink(&target, run.join("cron")).unwrap();
    assert!(write_cron_wrapper(
        &fixture.config,
        &mut Runner::mock(),
        &tenant,
        &names::tree(&fixture.config.tenant_root, tenant.id),
    )
    .is_err());
    assert_eq!(fs::read(&target).unwrap(), b"untouched");
}

#[test]
fn symlinked_tenant_tmp_is_rejected() {
    let mut fixture = fixture("symlink-tmp");
    let tenant = add(&mut fixture, tenants::State::Starting);
    let tree = names::tree(&fixture.config.tenant_root, tenant.id);
    fs::create_dir_all(&tree).unwrap();
    let target = fixture.root.join("target");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("keep"), b"untouched").unwrap();
    std::os::unix::fs::symlink(&target, tree.join("tmp")).unwrap();
    assert!(ensure_tree(&fixture.config, &tenant, None).is_err());
    assert_eq!(fs::read(target.join("keep")).unwrap(), b"untouched");
}

#[test]
fn existing_user_must_match_the_tenant_identity() {
    let mut fixture = fixture("identity");
    let tenant = add(&mut fixture, tenants::State::Starting);
    let root = names::tree(&fixture.config.tenant_root, tenant.id);
    let mut runner = Runner::mock();
    runner.mock_output = Some((
        "getent".to_string(),
        "r3panel_30000:x:1234:1234::/:/bin/false".to_string(),
    ));
    assert!(ensure_user(&mut runner, &tenant, &root).is_err());

    runner.mock_output = Some((
        "getent".to_string(),
        "r3panel_30000:x:30000:30000::/:/bin/false".to_string(),
    ));
    ensure_user(&mut runner, &tenant, &root).unwrap();
}

#[test]
fn directory_must_be_root_owned_and_not_group_writable() {
    assert!(trusted_directory(Path::new("/"), true).is_ok());
    assert!(trusted_directory(Path::new("/tmp"), true).is_err());
}

fn valid_key() -> (String, String) {
    let line =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMQGMOBDD8CX7sPw+jpllYLxVjEUUYDt6JElenNBXORX laptop";
    let parsed = keys::parse_public_key(line).unwrap();
    (parsed.canonical, parsed.fingerprint)
}

#[test]
fn provision_writes_root_owned_authorized_keys_and_sshd_match() {
    let mut fixture = fixture("keys-provision");
    let tenant = add(&mut fixture, tenants::State::Starting);
    let (public_key, fingerprint) = valid_key();
    fixture
        .store
        .add_tenant_key(tenant.id, "laptop", &public_key, &fingerprint, 1)
        .unwrap();
    fs::create_dir_all(names::run_dir(&fixture.config.run_dir, tenant.id)).unwrap();
    queue::enqueue(&fixture.config.run_dir, tenant.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    let key_file = names::authorized_keys_file(&fixture.config.authorized_keys_dir, tenant.id);
    assert_eq!(
        fs::read_to_string(&key_file).unwrap(),
        format!("{public_key}\n")
    );
    assert_eq!(
        fs::metadata(&key_file).unwrap().permissions().mode() & 0o777,
        0o644
    );
    let sshd = fs::read_to_string(&fixture.config.sshd_config).unwrap();
    assert!(sshd.contains("AuthorizedKeysFile"));
    assert!(sshd.contains("Match User r3panel_30000"));
    assert!(sshd.contains("ForceCommand internal-sftp -d /30000"));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("systemctl reload ssh")));
}

#[test]
fn stopped_tenant_keeps_file_services_and_authorized_keys() {
    let mut fixture = fixture("stop-keeps-files");
    let tenant = add(&mut fixture, tenants::State::Stopped);
    let (public_key, fingerprint) = valid_key();
    fixture
        .store
        .add_tenant_key(tenant.id, "laptop", &public_key, &fingerprint, 1)
        .unwrap();
    let key_file = names::authorized_keys_file(&fixture.config.authorized_keys_dir, tenant.id);
    fs::write(&key_file, format!("{public_key}\n")).unwrap();
    queue::enqueue(&fixture.config.run_dir, tenant.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    assert_eq!(
        fs::read_to_string(&key_file).unwrap(),
        format!("{public_key}\n")
    );
    assert!(!runner.log.iter().any(|line| line.contains("r3panel-dufs@")));
    assert!(!runner
        .log
        .iter()
        .any(|line| line.contains("r3panel-files@")));
    assert!(runner
        .log
        .iter()
        .any(|line| line.contains("disable --now r3panel-cron@30000.timer")));
}

#[test]
fn key_changes_for_a_stopped_tenant_reach_authorized_keys() {
    let mut fixture = fixture("stopped-key-sync");
    let tenant = add(&mut fixture, tenants::State::Stopped);
    let (public_key, fingerprint) = valid_key();
    fixture
        .store
        .add_tenant_key(tenant.id, "laptop", &public_key, &fingerprint, 1)
        .unwrap();
    queue::enqueue(&fixture.config.run_dir, tenant.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();
    let key_file = names::authorized_keys_file(&fixture.config.authorized_keys_dir, tenant.id);
    assert!(fs::read_to_string(&key_file)
        .unwrap()
        .contains("ssh-ed25519"));
}

#[test]
fn delete_stops_file_services_and_removes_keys_and_sshd_match() {
    let mut fixture = fixture("delete-files");
    let tenant = add(&mut fixture, tenants::State::Deleting);
    fs::create_dir_all(&tenant.root).unwrap();
    fs::create_dir_all(names::files_backend_dir(&fixture.config.run_dir, tenant.id)).unwrap();
    let key_file = names::authorized_keys_file(&fixture.config.authorized_keys_dir, tenant.id);
    fs::write(&key_file, b"ssh-ed25519 AAAA\n").unwrap();
    queue::enqueue(&fixture.config.run_dir, tenant.id).unwrap();
    let mut runner = Runner::mock();
    reconcile(&fixture.config, &mut fixture.store, &mut runner).unwrap();

    assert!(!key_file.exists());
    assert!(!names::run_dir(&fixture.config.run_dir, tenant.id).exists());
    for expected in [
        "disable --now r3panel-files@30000.socket",
        "stop r3panel-files@30000.service",
        "disable --now r3panel-dufs@30000.service",
    ] {
        assert!(
            runner.log.iter().any(|line| line.contains(expected)),
            "missing {expected}: {:?}",
            runner.log
        );
    }
    let sshd = fs::read_to_string(&fixture.config.sshd_config).unwrap();
    assert!(!sshd.contains("Match User r3panel_30000"));
    assert!(sshd.contains("Match all"));
}

#[test]
fn authorized_keys_symlink_is_rejected() {
    let mut fixture = fixture("keys-symlink");
    let tenant = add(&mut fixture, tenants::State::Starting);
    let target = fixture.root.join("target");
    fs::write(&target, b"untouched").unwrap();
    std::os::unix::fs::symlink(&target, fixture.root.join("keys/r3panel_30000")).unwrap();
    assert!(
        write_authorized_keys(&fixture.config, &Runner::mock(), &fixture.store, &tenant,).is_err()
    );
    assert_eq!(fs::read(&target).unwrap(), b"untouched");
}
