use super::*;
use std::path::{Path, PathBuf};

fn temp_db(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("r3panel-accounts-{}-{name}", std::process::id()));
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

fn make(store: &mut Store, name: &str, role: &str) -> User {
    store
        .add_user(
            &crate::store::NewUser {
                username: name.to_string(),
                display_name: String::new(),
                email: String::new(),
                role: role.to_string(),
                php: "8.2".to_string(),
                quota_mb: 0,
            },
            "$argon2id$dummy",
            1,
            30_000,
            Path::new("/home"),
        )
        .unwrap()
}

fn root(store: &mut Store, name: &str) -> User {
    make(store, name, "root")
}

#[test]
fn users_are_created_and_looked_up() {
    let mut store = open("users");
    let user = root(&mut store, "admin");
    assert_eq!(user.username, "admin");
    assert_eq!(user.role, "root");
    assert!(!user.disabled);
    assert_eq!(store.users().unwrap().len(), 1);
    assert_eq!(store.user_by_name("admin").unwrap().unwrap().0, user);
    assert!(matches!(
        store.add_user(
            &crate::store::NewUser {
                username: "admin".to_string(),
                display_name: String::new(),
                email: String::new(),
                role: "user".to_string(),
                php: "8.2".to_string(),
                quota_mb: 0,
            },
            "x",
            2,
            30_000,
            Path::new("/home")
        ),
        Err(crate::store::StoreError::DuplicateUsername(_))
    ));
    store.set_password("admin", "$argon2id$new").unwrap();
    assert_eq!(
        store.user_by_name("admin").unwrap().unwrap().1,
        "$argon2id$new"
    );
    assert!(matches!(
        store.set_password("missing", "x"),
        Err(AccountError::UnknownUser(_))
    ));
}

#[test]
fn the_last_root_cannot_be_disabled() {
    let mut store = open("last-root");
    root(&mut store, "admin");
    assert!(matches!(
        store.set_disabled("admin", true),
        Err(AccountError::LastRoot)
    ));
    root(&mut store, "backup");
    store.set_disabled("admin", true).unwrap();
    assert!(store.user_by_name("admin").unwrap().unwrap().0.disabled);
}

#[test]
fn role_changes_respect_the_last_root() {
    let mut store = open("roles");
    root(&mut store, "admin");
    assert!(matches!(
        store.set_role("admin", "user"),
        Err(AccountError::LastRoot)
    ));
    assert!(matches!(
        store.set_role("admin", "admin"),
        Err(AccountError::InvalidRole)
    ));
    root(&mut store, "backup");
    store.set_role("admin", "user").unwrap();
    assert_eq!(store.user_by_name("admin").unwrap().unwrap().0.role, "user");
}

#[test]
fn password_change_can_keep_one_session() {
    let mut store = open("password-keep");
    let user = make(&mut store, "alice", "user");
    for token in [[1; 32], [2; 32]] {
        store
            .create_session(user.id, &token, &[9; 32], 1, 100, 1000)
            .unwrap();
    }
    let revoked = store
        .set_password_keep_session("alice", "new", &[2; 32])
        .unwrap();
    assert_eq!(revoked, 1);
    assert!(store.session(&[1; 32]).unwrap().is_none());
    assert!(store.session(&[2; 32]).unwrap().is_some());
    assert_eq!(store.user_by_name("alice").unwrap().unwrap().1, "new");
}

#[test]
fn sessions_are_capped_and_expire() {
    let mut store = open("sessions");
    let user = make(&mut store, "alice", "user");
    for index in 0..7u8 {
        let token = [index; 32];
        store
            .create_session(user.id, &token, &[index; 32], 10, 100, 1000)
            .unwrap();
    }
    let count: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 5);
    assert!(store.session(&[0; 32]).unwrap().is_none());
    let session = store.session(&[6; 32]).unwrap().unwrap();
    assert_eq!(session.user, user);
    assert_eq!(session.csrf, vec![6; 32]);

    store.touch_session(&[6; 32], 200).unwrap();
    assert_eq!(store.session(&[6; 32]).unwrap().unwrap().expires_at, 200);
    store.delete_session(&[6; 32]).unwrap();
    assert!(store.session(&[6; 32]).unwrap().is_none());

    store.prune_sessions(2000).unwrap();
    let remaining: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(remaining, 0);
}

#[test]
fn login_throttle_is_persistent_and_expires() {
    let path = temp_db("throttle");
    {
        let mut store = Store::open(&path).unwrap();
        store.migrate().unwrap();
        for _ in 0..10 {
            assert!(!store.login_blocked("admin", 10, 900, 10).unwrap());
            store.login_failed("admin", 10, 900).unwrap();
        }
        assert!(store.login_blocked("admin", 10, 900, 10).unwrap());
    }
    let mut store = Store::open(&path).unwrap();
    assert!(store.login_blocked("admin", 10, 900, 10).unwrap());
    assert!(!store.login_blocked("admin", 911, 900, 10).unwrap());
    store.login_succeeded("admin").unwrap();
    assert!(!store.login_blocked("admin", 911, 900, 10).unwrap());
    store.login_failed("other", 20, 900).unwrap();
    store.prune_login_throttle(100).unwrap();
    assert!(!store.login_blocked("other", 20, 900, 10).unwrap());
}

#[test]
fn ip_login_throttle_is_persistent_and_expires() {
    let path = temp_db("ip-throttle");
    {
        let mut store = Store::open(&path).unwrap();
        store.migrate().unwrap();
        for _ in 0..30 {
            assert!(!store.login_ip_blocked("203.0.113.5", 10, 900, 30).unwrap());
            store.login_ip_failed("203.0.113.5", 10, 900).unwrap();
        }
        assert!(store.login_ip_blocked("203.0.113.5", 10, 900, 30).unwrap());
    }
    let mut store = Store::open(&path).unwrap();
    assert!(store.login_ip_blocked("203.0.113.5", 10, 900, 30).unwrap());
    assert!(!store.login_ip_blocked("203.0.113.5", 911, 900, 30).unwrap());
    assert!(!store.login_ip_blocked("203.0.113.6", 10, 900, 30).unwrap());
    store.prune_login_throttle(100).unwrap();
    assert!(!store.login_ip_blocked("203.0.113.5", 10, 900, 30).unwrap());
}

#[test]
fn throttle_metrics_count_only_active_keys() {
    let mut store = open("throttle-metrics");
    for _ in 0..10 {
        store.login_failed("admin", 1000, 900).unwrap();
    }
    store.login_failed("other", 1000, 900).unwrap();
    for _ in 0..30 {
        store.login_ip_failed("203.0.113.5", 1000, 900).unwrap();
    }
    store
        .conn
        .execute(
            "INSERT INTO login_throttle (scope, subject, failures, window_start)
             VALUES ('username', 'expired', 1, 0)",
            [],
        )
        .unwrap();
    store
        .conn
        .execute(
            "INSERT INTO login_throttle (scope, subject, failures, window_start)
             VALUES ('ip', '2001:db8::/64', 1, 0)",
            [],
        )
        .unwrap();

    let users = store.user_throttle_metrics(100, 10).unwrap();
    assert_eq!(users.tracked, 2);
    assert_eq!(users.blocked, 1);
    assert_eq!(users.failures, 11);
    let ips = store.ip_throttle_metrics(100, 30).unwrap();
    assert_eq!(ips.tracked, 1);
    assert_eq!(ips.blocked, 1);
    assert_eq!(ips.failures, 30);
}

#[test]
fn idempotency_and_audit_are_pruned() {
    let mut store = open("idempotency");
    let user = make(&mut store, "admin", "root");
    assert!(store.idempotent(user.id, "k1").unwrap().is_none());
    store
        .remember_idempotent(user.id, "k1", 10, 201, "{\"id\":1}")
        .unwrap();
    assert_eq!(
        store.idempotent(user.id, "k1").unwrap(),
        Some((201, "{\"id\":1}".to_string()))
    );
    store.prune_idempotency(20).unwrap();
    assert!(store.idempotent(user.id, "k1").unwrap().is_none());

    store.audit(Some(user.id), None, "login", "", 10).unwrap();
    assert_eq!(
        store
            .conn
            .query_row("SELECT COUNT(*) FROM audit", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    store.prune_audit(20).unwrap();
    assert_eq!(
        store
            .conn
            .query_row("SELECT COUNT(*) FROM audit", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
}
