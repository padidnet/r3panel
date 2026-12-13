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
    let config = config::Config {
        state_dir: root.join("state"),
        run_dir: root.join("run"),
        tenant_root: root.join("tenants"),
        php_pool_dir: root.join("pools").display().to_string(),
        nginx_map: root.join("nginx/tenants.map"),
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
}
