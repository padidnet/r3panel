use super::*;

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("r3panel-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("state.db")
}

fn open(name: &str) -> Store {
    let path = temp_db(name);
    let mut store = Store::open(&path).unwrap();
    store.migrate().unwrap();
    store
}

fn new_tenant(name: &str) -> NewTenant {
    NewTenant {
        username: name.to_string(),
        php: "8.2".to_string(),
        quota_mb: 512,
    }
}

#[test]
fn schema_is_applied_once() {
    let mut store = open("schema");
    assert_eq!(store.schema_version().unwrap(), 8);
    assert_eq!(store.migrate().unwrap(), 8);
}

#[test]
fn v1_database_migrates_to_current() {
    let path = temp_db("migrate-v1");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection.execute_batch(SCHEMA_V1).unwrap();
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.migrate().unwrap(), 8);
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    store
        .add_domain("shop.example.com", tenant.id, &"a".repeat(64))
        .unwrap();
}

#[test]
fn v6_throttles_and_sessions_migrate_to_current() {
    let path = temp_db("migrate-v6");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for schema in [
            SCHEMA_V1, SCHEMA_V2, SCHEMA_V3, SCHEMA_V4, SCHEMA_V5, SCHEMA_V6,
        ] {
            connection.execute_batch(schema).unwrap();
        }
        connection
            .execute(
                "INSERT INTO users (id, username, password_hash, role, created_at)
                 VALUES (1, 'admin', 'x', 'root', 1)",
                [],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO sessions
                     (token_hash, user_id, csrf, created_at, expires_at, last_seen_at,
                      absolute_expires_at)
                 VALUES (?1, 1, ?2, 1, 1000, 1, 2000)",
                params![vec![1u8; 32], vec![2u8; 32]],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO login_throttle (username, failures, window_start)
                 VALUES ('admin', 10, 10)",
                [],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO login_throttle_ip (ip, failures, window_start)
                 VALUES ('203.0.113.5', 30, 10)",
                [],
            )
            .unwrap();
    }

    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.migrate().unwrap(), 8);
    assert!(store.login_blocked("admin", 10, 900, 10).unwrap());
    assert!(store.login_ip_blocked("203.0.113.5", 10, 900, 30).unwrap());
    assert_eq!(store.session(&[1; 32]).unwrap().unwrap().csrf, vec![2; 32]);
    let last_seen: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('sessions') WHERE name = 'last_seen_at'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(last_seen, 0);
}

#[test]
fn add_and_read_tenant() {
    let mut store = open("add");
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    assert_eq!(tenant.id, 30_000);
    assert_eq!(tenant.username, "shop");
    assert_eq!(tenant.state, "stopped");
    assert_eq!(tenant.quota_mb, 512);
    assert_eq!(store.tenants().unwrap().len(), 1);
}

#[test]
fn duplicate_username_is_rejected() {
    let mut store = open("duplicate");
    store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    let error = store
        .add_tenant(&new_tenant("shop"), 2, 30_000, Path::new("/srv/r3panel"))
        .unwrap_err();
    assert!(matches!(error, StoreError::DuplicateUsername(_)));
}

#[test]
fn invalid_usernames_are_rejected_by_the_database() {
    let mut store = open("invalid");
    for name in ["Shop", "../etc", "a", "-shop"] {
        assert!(
            store
                .add_tenant(&new_tenant(name), 1, 30_000, Path::new("/srv/r3panel"))
                .is_err(),
            "{name}"
        );
    }
}

#[test]
fn rename_changes_only_the_label() {
    let mut store = open("rename");
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    store.rename(tenant.id, "store", 2).unwrap();
    let renamed = store.tenant(tenant.id).unwrap().unwrap();
    assert_eq!(renamed.id, tenant.id);
    assert_eq!(renamed.username, "store");
    assert_eq!(renamed.root, tenant.root);
}

#[test]
fn rename_rejects_duplicate_usernames() {
    let mut store = open("rename-duplicate");
    let first = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    let second = store
        .add_tenant(&new_tenant("blog"), 2, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    assert!(matches!(
        store.rename(second.id, "shop", 3),
        Err(StoreError::DuplicateUsername(_))
    ));
    assert_eq!(store.tenant(first.id).unwrap().unwrap().username, "shop");
}

#[test]
fn state_changes_are_persisted() {
    let mut store = open("state");
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    store
        .set_state(tenant.id, tenants::State::Running, 2)
        .unwrap();
    assert_eq!(store.tenant(tenant.id).unwrap().unwrap().state, "running");
    assert!(matches!(
        store.set_state(1, tenants::State::Running, 3),
        Err(StoreError::NotFound(_))
    ));
}

#[test]
fn deletion_stamps_and_clears_deleted_at() {
    let mut store = open("deleted-at");
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    store
        .set_state(tenant.id, tenants::State::Deleted, 10)
        .unwrap();
    let deleted = store.tenant(tenant.id).unwrap().unwrap();
    assert_eq!(deleted.state, "deleted");
    assert_eq!(deleted.deleted_at, Some(10));
    store
        .set_state(tenant.id, tenants::State::Running, 11)
        .unwrap();
    assert_eq!(store.tenant(tenant.id).unwrap().unwrap().deleted_at, None);
}

#[test]
fn expired_selects_only_past_retention() {
    let mut store = open("expired");
    let old = store
        .add_tenant(&new_tenant("old"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    let fresh = store
        .add_tenant(&new_tenant("fresh"), 1, 30_001, Path::new("/srv/r3panel"))
        .unwrap();
    store
        .set_state(old.id, tenants::State::Deleted, 1_000)
        .unwrap();
    store
        .set_state(fresh.id, tenants::State::Deleted, 2_000_000)
        .unwrap();
    let expired = store.expired(2_000_000, 7).unwrap();
    assert_eq!(expired.len(), 1);
    assert_eq!(expired[0].id, old.id);
}

#[test]
fn removed_rows_are_gone() {
    let mut store = open("remove");
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    assert!(store.remove(tenant.id).unwrap());
    assert!(store.tenant(tenant.id).unwrap().is_none());
    assert!(!store.remove(tenant.id).unwrap());
}

#[test]
fn domains_bind_and_unbind() {
    let mut store = open("domains");
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    store
        .add_domain("shop.example.com", tenant.id, &"a".repeat(64))
        .unwrap();
    store
        .add_domain("www.shop.example.com", tenant.id, &"b".repeat(64))
        .unwrap();
    let domains = store.domains().unwrap();
    assert_eq!(domains.len(), 2);
    assert_eq!(domains[0].host, "shop.example.com");
    assert_eq!(domains[0].tenant_id, tenant.id);
    assert_eq!(domains[0].status, "pending");
    assert_eq!(
        store.remove_domain("shop.example.com").unwrap(),
        Some(tenant.id)
    );
    assert_eq!(store.domains().unwrap().len(), 1);
    assert_eq!(store.remove_domain("shop.example.com").unwrap(), None);
}

#[test]
fn domains_reject_duplicates_and_unknown_tenants() {
    let mut store = open("domains-errors");
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    store
        .add_domain("shop.example.com", tenant.id, &"a".repeat(64))
        .unwrap();
    assert!(matches!(
        store.add_domain("shop.example.com", tenant.id, &"a".repeat(64)),
        Err(StoreError::DuplicateDomain(_))
    ));
    assert!(matches!(
        store.add_domain("other.example.com", 99999, &"c".repeat(64)),
        Err(StoreError::NotFound(_))
    ));
}

#[test]
fn removing_a_tenant_removes_its_domains() {
    let mut store = open("domains-cascade");
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    store
        .add_domain("shop.example.com", tenant.id, &"a".repeat(64))
        .unwrap();
    store
        .add_domain("www.shop.example.com", tenant.id, &"b".repeat(64))
        .unwrap();
    assert_eq!(store.remove_domains_for(tenant.id).unwrap(), 2);
    assert!(store.domains().unwrap().is_empty());
}

#[test]
fn failing_state_is_recorded_and_cleared() {
    let mut store = open("failing-state");
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    store
        .add_domain("shop.example.com", tenant.id, &"a".repeat(64))
        .unwrap();
    store.mark_verified("shop.example.com", 10).unwrap();
    store.mark_failing("shop.example.com", 20).unwrap();
    let domain = store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.status, "failing");
    assert_eq!(domain.verified_at, Some(10));
    assert_eq!(domain.failed_at, Some(20));
    store.mark_verified("shop.example.com", 30).unwrap();
    let domain = store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.status, "verified");
    assert_eq!(domain.failed_at, None);
}

#[test]
fn verification_state_is_recorded() {
    let mut store = open("verify-state");
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    store
        .add_domain("shop.example.com", tenant.id, &"a".repeat(64))
        .unwrap();
    store.mark_verified("shop.example.com", 10).unwrap();
    let domain = store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.status, "verified");
    assert_eq!(domain.verified_at, Some(10));
    assert_eq!(domain.checked_at, Some(10));

    store.mark_checked("shop.example.com", 20).unwrap();
    let domain = store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.status, "pending");
    assert_eq!(domain.verified_at, None);
    assert_eq!(domain.checked_at, Some(20));
}

#[test]
fn tokens_must_be_64_hex_characters() {
    let mut store = open("verify-token");
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    assert!(store.add_domain("short.example", tenant.id, "abc").is_err());
    assert!(store
        .add_domain("upper.example", tenant.id, &"A".repeat(64))
        .is_err());
    assert!(store
        .add_domain("ok.example", tenant.id, &"a".repeat(64))
        .is_ok());
}

#[test]
fn id_floor_is_honoured() {
    let mut store = open("id-floor");
    let tenant = store
        .add_tenant(&new_tenant("shop"), 1, 42_000, Path::new("/srv/r3panel"))
        .unwrap();
    assert_eq!(tenant.id, 42_000);
}

#[test]
fn tenant_keys_are_scoped_and_duplicate_safe() {
    let mut store = open("keys");
    let first = store
        .add_tenant(&new_tenant("shop"), 1, 30_000, Path::new("/srv/r3panel"))
        .unwrap();
    let second = store
        .add_tenant(&new_tenant("blog"), 1, 30_001, Path::new("/srv/r3panel"))
        .unwrap();
    let first_fp = format!("SHA256:{}", "a".repeat(43));
    let second_fp = format!("SHA256:{}", "b".repeat(43));
    let key = store
        .add_tenant_key(first.id, "laptop", "ssh-ed25519 AAAA", &first_fp, 10)
        .unwrap();
    assert_eq!(store.tenant_keys(first.id).unwrap(), vec![key.clone()]);
    assert!(matches!(
        store.add_tenant_key(first.id, "laptop", "ssh-ed25519 BBBB", &second_fp, 11),
        Err(StoreError::DuplicateKeyName(_))
    ));
    assert!(matches!(
        store.add_tenant_key(first.id, "other", "ssh-ed25519 AAAA", &first_fp, 11),
        Err(StoreError::DuplicateKey(_))
    ));
    store
        .add_tenant_key(second.id, "laptop", "ssh-ed25519 AAAA", &first_fp, 12)
        .unwrap();
    assert!(store.remove_tenant_key(first.id, key.id).unwrap());
    assert!(!store.remove_tenant_key(first.id, key.id).unwrap());
    assert!(store.tenant_keys(first.id).unwrap().is_empty());
    assert_eq!(store.tenant_keys(second.id).unwrap().len(), 1);
}
