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

fn new_user(name: &str) -> NewUser {
    NewUser {
        username: name.to_string(),
        display_name: String::new(),
        email: String::new(),
        role: "user".to_string(),
        php: "8.2".to_string(),
        quota_mb: 512,
    }
}

fn add(store: &mut Store, name: &str, id_floor: i64) -> User {
    store
        .add_user(&new_user(name), "hash", 1, id_floor, Path::new("/home"))
        .unwrap()
}

#[test]
fn schema_is_applied_once() {
    let mut store = open("schema");
    assert_eq!(store.schema_version().unwrap(), 28);
    assert_eq!(store.migrate().unwrap(), 28);
}

#[test]
fn v1_database_migrates_to_current_clean_model() {
    let path = temp_db("migrate-v1");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection.execute_batch(SCHEMA_V1).unwrap();
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.migrate().unwrap(), 28);
    let user = add(&mut store, "shop", 30_000);
    store
        .add_domain(
            "shop.example.com",
            user.id,
            "public_html",
            "8.2",
            &"a".repeat(64),
        )
        .unwrap();
    assert!(store.user(user.id).unwrap().is_some());
}

#[test]
fn v8_database_migrates_cleanly_to_v10() {
    let path = temp_db("migrate-v8");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for schema in [
            SCHEMA_V1, SCHEMA_V2, SCHEMA_V3, SCHEMA_V4, SCHEMA_V5, SCHEMA_V6, SCHEMA_V7, SCHEMA_V8,
        ] {
            connection.execute_batch(schema).unwrap();
        }
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.migrate().unwrap(), 28);
    assert!(store.users().unwrap().is_empty());
    let user = add(&mut store, "shop", 30_000);
    assert_eq!(user.state, "stopped");
    assert_eq!(user.root, "/home/shop");
}

#[test]
fn add_and_read_user() {
    let mut store = open("add");
    let user = add(&mut store, "shop", 30_000);
    assert_eq!(user.id, 30_000);
    assert_eq!(user.username, "shop");
    assert_eq!(user.state, "stopped");
    assert_eq!(user.quota_mb, 512);
    assert_eq!(user.created_at, 1);
    assert_eq!(store.users().unwrap().len(), 1);
    assert_eq!(store.user_by_login("shop").unwrap().unwrap(), user);
}

#[test]
fn duplicate_username_is_rejected() {
    let mut store = open("duplicate");
    add(&mut store, "shop", 30_000);
    let error = store
        .add_user(&new_user("shop"), "hash", 2, 30_000, Path::new("/home"))
        .unwrap_err();
    assert!(matches!(error, StoreError::DuplicateUsername(_)));
}

#[test]
fn invalid_usernames_are_rejected_by_the_database() {
    let mut store = open("invalid");
    for name in ["Shop", "../etc", "a", "-shop"] {
        assert!(
            store
                .add_user(&new_user(name), "hash", 1, 30_000, Path::new("/home"))
                .is_err(),
            "{name}"
        );
    }
}

#[test]
fn display_name_changes_without_changing_username_or_home() {
    let mut store = open("display-name");
    let user = add(&mut store, "shop", 30_000);
    store.set_display_name("shop", "Shop Inc", 2).unwrap();
    let renamed = store.user(user.id).unwrap().unwrap();
    assert_eq!(renamed.id, user.id);
    assert_eq!(renamed.username, "shop");
    assert_eq!(renamed.display_name, "Shop Inc");
    assert_eq!(renamed.root, user.root);
}

#[test]
fn state_changes_are_persisted() {
    let mut store = open("state");
    let user = add(&mut store, "shop", 30_000);
    store
        .set_state(user.id, hosting::State::Running, 2)
        .unwrap();
    assert_eq!(store.user(user.id).unwrap().unwrap().state, "running");
    assert!(matches!(
        store.set_state(1, hosting::State::Running, 3),
        Err(StoreError::NotFound(_))
    ));
}

#[test]
fn deletion_stamps_and_clears_deleted_at() {
    let mut store = open("deleted-at");
    let user = add(&mut store, "shop", 30_000);
    store
        .set_state(user.id, hosting::State::Deleted, 10)
        .unwrap();
    let deleted = store.user(user.id).unwrap().unwrap();
    assert_eq!(deleted.state, "deleted");
    assert_eq!(deleted.deleted_at, Some(10));
    store
        .set_state(user.id, hosting::State::Running, 11)
        .unwrap();
    assert_eq!(store.user(user.id).unwrap().unwrap().deleted_at, None);
}

#[test]
fn expired_selects_only_past_retention() {
    let mut store = open("expired");
    let old = add(&mut store, "old", 30_000);
    let fresh = add(&mut store, "fresh", 30_001);
    store
        .set_state(old.id, hosting::State::Deleted, 1_000)
        .unwrap();
    store
        .set_state(fresh.id, hosting::State::Deleted, 2_000_000)
        .unwrap();
    let expired = store.expired(2_000_000, 7).unwrap();
    assert_eq!(expired.len(), 1);
    assert_eq!(expired[0].id, old.id);
}

#[test]
fn removed_rows_are_gone() {
    let mut store = open("remove");
    let user = add(&mut store, "shop", 30_000);
    assert!(store.remove(user.id).unwrap());
    assert!(store.user(user.id).unwrap().is_none());
    assert!(!store.remove(user.id).unwrap());
}

#[test]
fn domains_bind_with_web_path_and_unbind() {
    let mut store = open("domains");
    let user = add(&mut store, "shop", 30_000);
    store
        .add_domain(
            "shop.example.com",
            user.id,
            "public_html",
            "8.2",
            &"a".repeat(64),
        )
        .unwrap();
    store
        .add_domain(
            "blog.example.com",
            user.id,
            "sites/blog",
            "8.2",
            &"b".repeat(64),
        )
        .unwrap();
    let domains = store.domains().unwrap();
    assert_eq!(domains.len(), 2);
    assert_eq!(domains[0].host, "blog.example.com");
    assert_eq!(domains[0].user_id, user.id);
    assert_eq!(domains[0].web_path, "sites/blog");
    assert_eq!(domains[0].php, "8.2");
    assert_eq!(domains[0].status, "pending");
    assert!(store
        .update_domain("blog.example.com", user.id, "blog/public", "8.5")
        .unwrap());
    let updated = store.domain("blog.example.com").unwrap().unwrap();
    assert_eq!(updated.web_path, "blog/public");
    assert_eq!(updated.php, "8.5");
    assert_eq!(
        store.remove_domain("shop.example.com").unwrap(),
        Some(user.id)
    );
    assert_eq!(store.domains().unwrap().len(), 1);
    assert_eq!(store.remove_domain("shop.example.com").unwrap(), None);
}

#[test]
fn domains_reject_duplicates_and_unknown_users() {
    let mut store = open("domains-errors");
    let user = add(&mut store, "shop", 30_000);
    store
        .add_domain(
            "shop.example.com",
            user.id,
            "public_html",
            "8.2",
            &"a".repeat(64),
        )
        .unwrap();
    assert!(matches!(
        store.add_domain(
            "shop.example.com",
            user.id,
            "public_html",
            "8.2",
            &"a".repeat(64)
        ),
        Err(StoreError::DuplicateDomain(_))
    ));
    assert!(matches!(
        store.add_domain(
            "other.example.com",
            99999,
            "public_html",
            "8.2",
            &"c".repeat(64)
        ),
        Err(StoreError::NotFound(_))
    ));
}

#[test]
fn removing_domains_for_user_cascades() {
    let mut store = open("domains-cascade");
    let user = add(&mut store, "shop", 30_000);
    store
        .add_domain(
            "shop.example.com",
            user.id,
            "public_html",
            "8.2",
            &"a".repeat(64),
        )
        .unwrap();
    store
        .add_domain(
            "www.shop.example.com",
            user.id,
            "public_html",
            "8.2",
            &"b".repeat(64),
        )
        .unwrap();
    assert_eq!(store.remove_domains_for(user.id).unwrap(), 2);
    assert!(store.domains().unwrap().is_empty());
}

#[test]
fn failing_and_verified_states_are_recorded() {
    let mut store = open("verification-state");
    let user = add(&mut store, "shop", 30_000);
    store
        .add_domain(
            "shop.example.com",
            user.id,
            "public_html",
            "8.2",
            &"a".repeat(64),
        )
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
    store.mark_checked("shop.example.com", 40).unwrap();
    let domain = store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.status, "pending");
    assert_eq!(domain.verified_at, None);
}

#[test]
fn tokens_must_be_64_hex_characters() {
    let mut store = open("verify-token");
    let user = add(&mut store, "shop", 30_000);
    assert!(store
        .add_domain("short.example", user.id, "public_html", "8.2", "abc")
        .is_err());
    assert!(store
        .add_domain(
            "upper.example",
            user.id,
            "public_html",
            "8.2",
            &"A".repeat(64)
        )
        .is_err());
    assert!(store
        .add_domain("ok.example", user.id, "public_html", "8.2", &"a".repeat(64))
        .is_ok());
}

#[test]
fn id_floor_is_honoured() {
    let mut store = open("id-floor");
    let user = add(&mut store, "shop", 42_000);
    assert_eq!(user.id, 42_000);
}

#[test]
fn user_keys_are_scoped_and_duplicate_safe() {
    let mut store = open("keys");
    let first = add(&mut store, "shop", 30_000);
    let second = add(&mut store, "blog", 30_001);
    let first_fp = format!("SHA256:{}", "a".repeat(43));
    let second_fp = format!("SHA256:{}", "b".repeat(43));
    let key = store
        .add_user_key(first.id, "laptop", "ssh-ed25519 AAAA", &first_fp, 10)
        .unwrap();
    assert_eq!(store.user_keys(first.id).unwrap(), vec![key.clone()]);
    assert!(matches!(
        store.add_user_key(first.id, "laptop", "ssh-ed25519 BBBB", &second_fp, 11),
        Err(StoreError::DuplicateKeyName(_))
    ));
    assert!(matches!(
        store.add_user_key(first.id, "other", "ssh-ed25519 AAAA", &first_fp, 11),
        Err(StoreError::DuplicateKey(_))
    ));
    store
        .add_user_key(second.id, "laptop", "ssh-ed25519 AAAA", &first_fp, 12)
        .unwrap();
    assert!(store.remove_user_key(first.id, key.id).unwrap());
    assert!(!store.remove_user_key(first.id, key.id).unwrap());
    assert!(store.user_keys(first.id).unwrap().is_empty());
    assert_eq!(store.user_keys(second.id).unwrap().len(), 1);
}

#[test]
fn databases_have_custom_names_and_deleting_state() {
    let mut store = open("databases");
    let first = add(&mut store, "shop", 30_000);
    let second = add(&mut store, "blog", 30_001);
    let shop = store.add_user_database(first.id, "shop_db", 10).unwrap();
    assert_eq!(shop.name, "shop_db");
    assert_eq!(shop.state, "active");
    assert!(matches!(
        store.add_user_database(second.id, "shop_db", 11),
        Err(StoreError::DuplicateDatabaseName(_))
    ));
    assert!(store.mark_database_deleting(first.id, shop.id).unwrap());
    assert!(!store.mark_database_deleting(first.id, shop.id).unwrap());
    assert_eq!(store.user_databases(first.id).unwrap()[0].state, "deleting");
    assert!(store.remove_user_database(first.id, shop.id).unwrap());
    assert!(store.user_databases(first.id).unwrap().is_empty());
}

#[test]
fn cron_jobs_are_scoped_and_updatable() {
    let mut store = open("cron");
    let user = add(&mut store, "shop", 30_000);
    let job = store
        .add_cron_job(user.id, "*/5 * * * *", "php cron.php", true, 60, 128, 10)
        .unwrap();
    assert_eq!(job.command, "php cron.php");
    let updated = store
        .update_cron_job(
            user.id,
            job.id,
            "0 3 * * *",
            "php nightly.php",
            false,
            120,
            256,
            20,
        )
        .unwrap()
        .unwrap();
    assert_eq!(updated.schedule, "0 3 * * *");
    assert!(!updated.enabled);
    assert_eq!(updated.updated_at, 20);
    assert_eq!(updated.timeout_seconds, 120);
    assert_eq!(updated.memory_mb, 256);
    assert!(store.remove_cron_job(user.id, job.id).unwrap());
    assert!(!store.remove_cron_job(user.id, job.id).unwrap());
}

#[test]
fn database_password_secret_lifecycle_and_backup_metadata() {
    use crate::secrets::{SealedSecret, SecretKey};

    let mut store = open("db-secrets");
    let user = add(&mut store, "shop", 30_000);
    let first = SealedSecret {
        nonce: "a".repeat(24),
        ciphertext: "b".repeat(64),
    };
    let database = store
        .add_user_database_with_secret(user.id, "shop_shopdb", Some(&first), 10)
        .unwrap();
    assert!(database.password_user);
    assert_eq!(database.password_version, 1);
    assert_eq!(
        store.database_secret(database.id).unwrap().unwrap().sealed,
        first
    );

    let second = SealedSecret {
        nonce: "c".repeat(24),
        ciphertext: "d".repeat(64),
    };
    let rotated = store
        .rotate_database_password(user.id, database.id, &second, 20)
        .unwrap()
        .unwrap();
    assert_eq!(rotated.password_version, 2);
    assert_eq!(rotated.password_rotated_at, Some(20));
    assert_eq!(
        store.database_secret(database.id).unwrap().unwrap().sealed,
        second
    );

    let backup = store
        .add_database_backup(
            user.id,
            database.id,
            "nightly",
            1024,
            &"e".repeat(64),
            "verified",
            30,
        )
        .unwrap()
        .unwrap();
    assert_eq!(backup.label, "nightly");
    assert_eq!(
        store.database_backups(user.id, database.id).unwrap().len(),
        1
    );
    assert!(!store
        .remove_database_backup(user.id + 1, database.id, backup.id)
        .unwrap());
    assert!(store
        .remove_database_backup(user.id, database.id, backup.id)
        .unwrap());

    let disabled = store
        .disable_database_password(user.id, database.id)
        .unwrap()
        .unwrap();
    assert!(!disabled.password_user);
    assert_eq!(disabled.password_version, 0);
    assert!(store.database_secret(database.id).unwrap().is_none());

    // Deleting the database cascades any remaining backup metadata.
    store
        .add_database_backup(user.id, database.id, "extra", 1, "", "recorded", 40)
        .unwrap();
    assert!(store.remove_user_database(user.id, database.id).unwrap());
    assert!(store
        .database_backups(user.id, database.id)
        .unwrap()
        .is_empty());

    // Key lifecycle is exercised separately so the store stays independent.
    let dir = temp_db("db-secrets-key").parent().unwrap().to_path_buf();
    let key = SecretKey::load_or_create(&dir).unwrap();
    let sealed = key.seal("shop_shopdb", "secret-value").unwrap();
    assert_eq!(key.open("shop_shopdb", &sealed).unwrap(), "secret-value");
}

#[test]
fn rename_job_commits_username_databases_and_secret_aad_atomically() {
    use crate::secrets::{SealedSecret, SecretKey};

    let mut store = open("rename-commit");
    let user = add(&mut store, "shop", 30_000);
    store
        .set_state(user.id, hosting::State::Stopped, 2)
        .unwrap();
    let first = SealedSecret {
        nonce: "1".repeat(24),
        ciphertext: "2".repeat(64),
    };
    let database = store
        .add_user_database_with_secret(user.id, "shop_shopdb", Some(&first), 3)
        .unwrap();
    let job = store.add_rename_job(user.id, "shop", "store", 4).unwrap();
    assert!(store.active_rename_for_user(user.id).unwrap().is_some());
    assert!(matches!(
        store.add_rename_job(user.id, "shop", "store2", 5),
        Err(StoreError::RenamePending(_))
    ));
    let dir = temp_db("rename-key").parent().unwrap().to_path_buf();
    let key = SecretKey::load_or_create(&dir).unwrap();
    let resealed = key.seal("store_shopdb", "secret-password").unwrap();
    store
        .commit_rename(
            job.id,
            user.id,
            "shop",
            "store",
            "/home/store",
            &[(
                database.id,
                "store_shopdb".to_string(),
                Some(resealed.clone()),
            )],
            6,
        )
        .unwrap();
    let renamed = store.user(user.id).unwrap().unwrap();
    assert_eq!(renamed.username, "store");
    assert_eq!(renamed.root, "/home/store");
    let database = store.user_database(database.id).unwrap().unwrap();
    assert_eq!(database.name, "store_shopdb");
    assert_eq!(
        store.database_secret(database.id).unwrap().unwrap().sealed,
        resealed
    );
    let job = store.rename_job(job.id).unwrap().unwrap();
    assert_eq!(job.stage, "state_committed");
    assert_eq!(job.status, "running");
    assert_eq!(
        key.open("store_shopdb", &resealed).unwrap(),
        "secret-password"
    );
}

#[test]
fn packages_and_user_overrides_roundtrip_with_delete_guard() {
    let mut store = open("packages");
    let fields = PackageFields {
        name: "starter".to_string(),
        quota_mb: 1024,
        quota_inodes: 5000,
        bandwidth_mb: 20_000,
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
    };
    let package = store.add_package(&fields, 1).unwrap();
    assert_eq!(package.name, "starter");
    assert_eq!(store.packages().unwrap(), vec![package.clone()]);
    assert_eq!(
        store.package_by_name("starter").unwrap().unwrap().id,
        package.id
    );
    assert!(matches!(
        store.add_package(&fields, 2),
        Err(StoreError::DuplicatePackageName(_))
    ));

    let user = add(&mut store, "shop", 30_000);
    let overrides = UserOverrides {
        quota_mb: Some(1024),
        php: Some("8.3".to_string()),
        ..UserOverrides::default()
    };
    store
        .set_user_limits(user.id, Some(package.id), 1024, 200, "8.3", &overrides, 3)
        .unwrap();
    let limited = store.user(user.id).unwrap().unwrap();
    assert_eq!(limited.package_id, Some(package.id));
    assert_eq!(limited.quota_mb, 1024);
    assert_eq!(limited.quota_inodes, 200);
    assert_eq!(limited.php, "8.3");
    assert_eq!(store.user_overrides(user.id).unwrap(), overrides);
    assert!(matches!(
        store.remove_package(package.id),
        Err(StoreError::PackageInUse(_))
    ));

    let updated_fields = PackageFields {
        quota_mb: 4096,
        ..fields.clone()
    };
    let updated = store
        .update_package(package.id, &updated_fields, 4)
        .unwrap()
        .unwrap();
    assert_eq!(updated.quota_mb, 4096);
    assert_eq!(updated.updated_at, 4);

    store
        .set_user_limits(user.id, None, 0, 0, "8.2", &UserOverrides::default(), 5)
        .unwrap();
    assert!(store.user_overrides(user.id).unwrap().is_empty());
    assert_eq!(store.user(user.id).unwrap().unwrap().package_id, None);
    assert!(store.remove_package(package.id).unwrap());
    assert!(store.package_by_id(package.id).unwrap().is_none());
}

#[test]
fn v13_database_migrates_to_v14_with_packages() {
    let path = temp_db("migrate-v13");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for schema in [SCHEMA_V9, SCHEMA_V10, SCHEMA_V11, SCHEMA_V12, SCHEMA_V13] {
            connection.execute_batch(schema).unwrap();
        }
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.migrate().unwrap(), 28);
    let user = add(&mut store, "shop", 30_000);
    assert_eq!(user.package_id, None);
    let fields = PackageFields {
        name: "basic".to_string(),
        quota_mb: 512,
        quota_inodes: 0,
        bandwidth_mb: 0,
        cpu_quota_percent: 0,
        memory_limit_mb: 0,
        io_weight: 0,
        max_processes: 0,
        bandwidth_rate_kbps: 0,
        max_domains: 2,
        max_databases: 0,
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
    assert_eq!(store.add_package(&fields, 2).unwrap().name, "basic");
}

#[test]
fn v14_database_migrates_to_v15_with_bandwidth_tables() {
    let path = temp_db("migrate-v14");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for schema in [
            SCHEMA_V9, SCHEMA_V10, SCHEMA_V11, SCHEMA_V12, SCHEMA_V13, SCHEMA_V14,
        ] {
            connection.execute_batch(schema).unwrap();
        }
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.migrate().unwrap(), 28);
    let user = add(&mut store, "shop", 30_000);
    let cursor = BandwidthCursor {
        path: "/tmp/bandwidth.log".to_string(),
        dev: 1,
        inode: 2,
        offset: 10,
    };
    store
        .apply_bandwidth_tally(&cursor, &[(user.id, "2026-12".to_string(), 4096)], 3)
        .unwrap();
    assert_eq!(
        store
            .bandwidth_record(user.id, "2026-12")
            .unwrap()
            .unwrap()
            .bytes,
        4096
    );
}

#[test]
fn bandwidth_usage_cursor_and_state_roundtrip() {
    let mut store = open("bandwidth");
    let user = add(&mut store, "shop", 30_000);
    let cursor = BandwidthCursor {
        path: "/var/log/nginx/r3panel-bandwidth.log".to_string(),
        dev: 4,
        inode: 9,
        offset: 100,
    };
    store
        .apply_bandwidth_tally(&cursor, &[(user.id, "2026-12".to_string(), 1_500)], 10)
        .unwrap();
    let next = BandwidthCursor {
        offset: 220,
        ..cursor.clone()
    };
    store
        .apply_bandwidth_tally(
            &next,
            &[
                (user.id, "2026-12".to_string(), 500),
                (user.id, "2027-01".to_string(), 250),
            ],
            11,
        )
        .unwrap();
    assert_eq!(store.bandwidth_cursor().unwrap(), Some(next));
    let december = store.bandwidth_record(user.id, "2026-12").unwrap().unwrap();
    assert_eq!(december.bytes, 2_000);
    assert_eq!(december.limited_at, None);
    assert_eq!(
        store
            .bandwidth_record(user.id, "2027-01")
            .unwrap()
            .unwrap()
            .bytes,
        250
    );
    assert_eq!(store.bandwidth_records("2026-12").unwrap().len(), 1);
    store
        .set_bandwidth_state(user.id, Some(12), Some("2026-12"))
        .unwrap();
    let state = store.bandwidth_record(user.id, "2026-12").unwrap().unwrap();
    assert_eq!(state.limited_at, Some(12));
    assert_eq!(state.warned_period.as_deref(), Some("2026-12"));
    assert_eq!(store.bandwidth_summary("2026-12").unwrap(), (2_000, 1));
    store.set_bandwidth_state(user.id, None, None).unwrap();
    assert_eq!(store.bandwidth_summary("2026-12").unwrap(), (2_000, 0));
    let state = store.bandwidth_record(user.id, "2026-12").unwrap().unwrap();
    assert_eq!(state.limited_at, None);
    assert_eq!(state.warned_period, None);
    store.remove(user.id).unwrap();
    assert_eq!(store.bandwidth_records("2026-12").unwrap().len(), 0);
    assert_eq!(store.bandwidth_summary("2026-12").unwrap(), (0, 0));
}

#[test]
fn v15_database_migrates_to_v16_with_api_tokens() {
    let path = temp_db("migrate-v15");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for schema in [
            SCHEMA_V9, SCHEMA_V10, SCHEMA_V11, SCHEMA_V12, SCHEMA_V13, SCHEMA_V14, SCHEMA_V15,
        ] {
            connection.execute_batch(schema).unwrap();
        }
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.migrate().unwrap(), 28);
    let user = add(&mut store, "shop", 30_000);
    let token = store
        .add_api_token(
            user.id,
            "ci",
            &crate::tokens::hash("r3t_test"),
            "files:read",
            None,
            5,
        )
        .unwrap();
    assert_eq!(store.api_tokens(user.id).unwrap(), vec![token]);
}

#[test]
fn api_tokens_store_hashes_scopes_expiry_and_cascade() {
    let mut store = open("api-tokens");
    let user = add(&mut store, "shop", 30_000);
    let secret = "r3t_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let hash = crate::tokens::hash(secret);
    let token = store
        .add_api_token(user.id, "ci", &hash, "files:read,files:write", Some(100), 5)
        .unwrap();
    assert_eq!(token.scopes, vec!["files:read", "files:write"]);
    assert_eq!(token.expires_at, Some(100));
    assert_eq!(store.api_token_by_hash(&hash).unwrap(), Some(token.clone()));
    assert!(matches!(
        store.add_api_token(
            user.id,
            "ci",
            &crate::tokens::hash("other"),
            "files:read",
            None,
            6
        ),
        Err(StoreError::DuplicateTokenName(name)) if name == "ci"
    ));
    store.touch_api_token(token.id, 50).unwrap();
    assert_eq!(
        store
            .api_token_by_hash(&hash)
            .unwrap()
            .unwrap()
            .last_used_at,
        Some(50)
    );
    assert!(store.revoke_api_token(user.id, token.id).unwrap());
    assert!(store.api_token_by_hash(&hash).unwrap().is_none());
    assert!(store.api_tokens(user.id).unwrap().is_empty());
    let token = store
        .add_api_token(
            user.id,
            "keep",
            &crate::tokens::hash("second"),
            "files:read",
            None,
            7,
        )
        .unwrap();
    store.remove(user.id).unwrap();
    assert!(store
        .api_token_by_hash(&crate::tokens::hash("second"))
        .unwrap()
        .is_none());
    assert!(store.api_tokens(token.user_id).unwrap().is_empty());
}

#[test]
fn v16_database_migrates_to_current_with_resource_limits_and_helper_state() {
    let path = temp_db("migrate-v16");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for schema in [
            SCHEMA_V9, SCHEMA_V10, SCHEMA_V11, SCHEMA_V12, SCHEMA_V13, SCHEMA_V14, SCHEMA_V15,
            SCHEMA_V16,
        ] {
            connection.execute_batch(schema).unwrap();
        }
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.migrate().unwrap(), 28);
    let helper = store.helper_state().unwrap();
    assert_eq!(helper.total_runs, 0);
    store.record_helper_run(10, 12, true, "").unwrap();
    store.record_helper_run(13, 14, false, "boom").unwrap();
    let helper = store.helper_state().unwrap();
    assert_eq!(helper.total_runs, 2);
    assert_eq!(helper.total_failures, 1);
    assert_eq!(helper.consecutive_failures, 1);
    assert_eq!(helper.last_error, "boom");
    assert_eq!(helper.last_success_at, Some(12));
    let user = add(&mut store, "shop", 30_000);
    let fields = PackageFields {
        name: "limited".to_string(),
        quota_mb: 512,
        quota_inodes: 1000,
        bandwidth_mb: 2000,
        cpu_quota_percent: 75,
        memory_limit_mb: 256,
        io_weight: 100,
        max_processes: 32,
        bandwidth_rate_kbps: 128,
        max_domains: 2,
        max_databases: 2,
        max_ssh_keys: 2,
        max_cron_jobs: 2,
        sftp_enabled: true,
        webdav_enabled: true,
        ssh_shell_enabled: false,
        php_enabled: true,
        php_mode: "shared".to_string(),
        max_apps: 0,
        cron_enabled: true,
        default_php: "8.2".to_string(),
    };
    let package = store.add_package(&fields, 1).unwrap();
    assert_eq!(package.cpu_quota_percent, 75);
    assert_eq!(package.bandwidth_rate_kbps, 128);
    let overrides = UserOverrides {
        cpu_quota_percent: Some(50),
        memory_limit_mb: Some(128),
        io_weight: Some(200),
        max_processes: Some(16),
        bandwidth_rate_kbps: Some(64),
        ..UserOverrides::default()
    };
    store
        .set_user_limits(user.id, Some(package.id), 512, 1000, "8.2", &overrides, 2)
        .unwrap();
    assert_eq!(store.user_overrides(user.id).unwrap(), overrides);
}

#[test]
fn v17_database_migrates_to_current_with_update_jobs() {
    let path = temp_db("migrate-v17");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for schema in [
            SCHEMA_V9, SCHEMA_V10, SCHEMA_V11, SCHEMA_V12, SCHEMA_V13, SCHEMA_V14, SCHEMA_V15,
            SCHEMA_V16, SCHEMA_V17,
        ] {
            connection.execute_batch(schema).unwrap();
        }
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.migrate().unwrap(), 28);
    assert!(store.latest_update_job().unwrap().is_none());
    let job = store.add_update_job("0.9.0", 10).unwrap();
    assert_eq!(job.status, "pending");
    assert_eq!(job.target_version, "0.9.0");
    let check = store.update_check().unwrap();
    assert_eq!(check.status, "idle");
    assert_eq!(check.latest_version, "");
}

#[test]
fn update_check_lifecycle_conflicts_and_preserves_last_known_version() {
    let mut store = open("update-check");
    let check = store.update_check().unwrap();
    assert_eq!(check.status, "idle");
    assert!(store.active_update_check().unwrap().is_none());
    let pending = store.begin_update_check(100).unwrap().unwrap();
    assert_eq!(pending.status, "pending");
    assert_eq!(pending.requested_at, Some(100));
    assert!(store.begin_update_check(101).unwrap().is_none());
    assert!(matches!(
        store.add_update_job("0.9.2", 102),
        Err(StoreError::UpdateCheckActive)
    ));
    let running = store.claim_update_check(103).unwrap().unwrap();
    assert_eq!(running.status, "running");
    assert_eq!(running.started_at, Some(103));
    assert!(store.claim_update_check(104).unwrap().is_none());
    let completed = store.complete_update_check("0.12.0", 105).unwrap().unwrap();
    assert_eq!(completed.status, "completed");
    assert_eq!(completed.latest_version, "0.12.0");
    assert_eq!(completed.checked_at, Some(105));
    assert_eq!(completed.finished_at, Some(105));
    assert!(store.begin_update_check(106).unwrap().is_some());
    assert!(store.claim_update_check(107).unwrap().is_some());
    let failed = store
        .fail_update_check("network down", 108)
        .unwrap()
        .unwrap();
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.latest_version, "0.12.0");
    assert_eq!(failed.checked_at, Some(105));
    assert_eq!(failed.finished_at, Some(108));
    assert_eq!(failed.error, "network down");
}

#[test]
fn update_jobs_allow_one_active_and_finish_once() {
    let mut store = open("update-jobs");
    let job = store.add_update_job("0.9.1", 10).unwrap();
    assert_eq!(job.status, "pending");
    assert!(matches!(
        store.add_update_job("0.9.2", 11),
        Err(StoreError::UpdateJobActive)
    ));
    assert_eq!(store.latest_update_job().unwrap().unwrap().id, job.id);
    let running = store.claim_update_job(job.id, 12).unwrap().unwrap();
    assert!(store.claim_update_job(job.id, 13).unwrap().is_none());
    assert_eq!(running.status, "running");
    assert_eq!(running.stage, "claimed");
    assert_eq!(running.percent, 5);
    assert_eq!(running.started_at, Some(12));
    let progress = store
        .set_update_job_progress(
            job.id,
            "verifying",
            Some(22),
            Some("Verifying release signature"),
            12,
        )
        .unwrap()
        .unwrap();
    assert_eq!(progress.stage, "verifying");
    assert_eq!(progress.percent, 22);
    let logs = store.update_job_logs(job.id, 200).unwrap();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].stage, "verifying");
    assert_eq!(logs[0].message, "Verifying release signature");
    // Logs are bounded to the newest entries.
    for index in 0..205 {
        store
            .set_update_job_progress(
                job.id,
                "verifying",
                Some(22),
                Some(&format!("line {index}")),
                12,
            )
            .unwrap();
    }
    let logs = store.update_job_logs(job.id, 200).unwrap();
    assert_eq!(logs.len(), 200);
    assert_eq!(logs[0].message, "line 5");
    assert_eq!(logs[199].message, "line 204");
    let latest = store.latest_update_job().unwrap().unwrap();
    assert_eq!(latest.stage, "verifying");
    assert_eq!(latest.percent, 22);
    assert!(matches!(
        store.add_update_job("0.9.2", 13),
        Err(StoreError::UpdateJobActive)
    ));
    assert!(store
        .finish_update_job(
            job.id,
            "completed",
            "completed",
            "/var/backups/r3panel/updates/test",
            "",
            14
        )
        .unwrap()
        .is_some());
    assert!(store
        .finish_update_job(job.id, "failed", "late", "", "late", 15)
        .unwrap()
        .is_none());
    let done = store.latest_update_job().unwrap().unwrap();
    assert_eq!(done.status, "completed");
    assert_eq!(done.percent, 100);
    assert_eq!(done.finished_at, Some(14));
    let next = store.add_update_job("0.9.3", 16).unwrap();
    assert_eq!(next.status, "pending");
}

#[test]
fn snapshot_copies_state_to_a_new_file() {
    let mut store = open("snapshot");
    add(&mut store, "shop", 30_000);
    let snapshot = temp_db("snapshot-target");
    store.snapshot_to(&snapshot).unwrap();
    let copy = Store::open(&snapshot).unwrap();
    assert_eq!(copy.schema_version().unwrap(), 28);
    assert_eq!(copy.users().unwrap().len(), 1);
    // VACUUM INTO refuses to overwrite an existing file.
    assert!(store.snapshot_to(&snapshot).is_err());
}

#[test]
fn email_changes_without_touching_identity() {
    let mut store = open("email");
    let user = add(&mut store, "shop", 30_000);
    assert_eq!(user.email, "");
    store.set_email("shop", "shop@example.com", 2).unwrap();
    let updated = store.user(user.id).unwrap().unwrap();
    assert_eq!(updated.email, "shop@example.com");
    assert_eq!(updated.username, "shop");
    assert_eq!(updated.root, "/home/shop");
    assert!(matches!(
        store.set_email("missing", "x@example.com", 3),
        Err(StoreError::NotFound(_))
    ));
}

#[test]
fn v18_database_migrates_to_v19_with_email() {
    let path = temp_db("migrate-v18");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for schema in [
            SCHEMA_V9, SCHEMA_V10, SCHEMA_V11, SCHEMA_V12, SCHEMA_V13, SCHEMA_V14, SCHEMA_V15,
            SCHEMA_V16, SCHEMA_V17, SCHEMA_V18,
        ] {
            connection.execute_batch(schema).unwrap();
        }
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.migrate().unwrap(), 28);
    let user = add(&mut store, "shop", 30_000);
    assert_eq!(user.email, "");
    store.set_email("shop", "shop@example.com", 2).unwrap();
    assert_eq!(
        store.user(user.id).unwrap().unwrap().email,
        "shop@example.com"
    );
}

#[test]
fn v25_database_migrates_to_v26_with_php_apps_status_and_deployments() {
    let path = temp_db("migrate-v25");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for schema in [
            SCHEMA_V9, SCHEMA_V10, SCHEMA_V11, SCHEMA_V12, SCHEMA_V13, SCHEMA_V14, SCHEMA_V15,
            SCHEMA_V16, SCHEMA_V17, SCHEMA_V18, SCHEMA_V19, SCHEMA_V20, SCHEMA_V21, SCHEMA_V22,
            SCHEMA_V23, SCHEMA_V24, SCHEMA_V25,
        ] {
            connection.execute_batch(schema).unwrap();
        }
    }
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "INSERT INTO users
                     (id, username, display_name, email, password_hash, role, disabled, root,
                      php, state, quota_mb, quota_inodes, created_at, updated_at)
                 VALUES (30000, 'shop', '', '', 'hash', 'user', 0, '/home/shop',
                         '8.2', 'stopped', 512, 0, 1, 1);
                 UPDATE meta SET value = '30001' WHERE key = 'next_id';
                 INSERT INTO apps
                     (id, user_id, name, runtime, working_dir, command, env_json, port,
                      autostart, enabled, created_at, updated_at)
                 VALUES (1, 30000, 'bot', 'python', '.', 'python3 bot.py', '{}', NULL,
                         1, 1, 2, 2);",
            )
            .unwrap();
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), 25);
    assert_eq!(store.migrate().unwrap(), 28);
    let user = store.user(30_000).unwrap().unwrap();
    let existing = store.app_by_id(1).unwrap().unwrap();
    let preserved = store.app_by_id(existing.id).unwrap().unwrap();
    assert_eq!(preserved.name, "bot");
    let php = store
        .add_app(
            user.id,
            &AppFields {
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
    assert_eq!(php.runtime, "php");

    let status = AppStatus {
        app_id: php.id,
        state: "active".to_string(),
        sub_state: "running".to_string(),
        pid: 4321,
        restarts: 2,
        result: "success".to_string(),
        exit_code: 0,
        memory_bytes: 1024,
        tasks: 3,
        last_error: String::new(),
        log_tail: "worker tick\n".to_string(),
        updated_at: 4,
    };
    store.upsert_app_status(&status).unwrap();
    assert_eq!(store.app_status(php.id).unwrap().unwrap(), status);

    let first = store.create_app_deployment(php.id, user.id, 5).unwrap();
    assert_eq!(first.status, "pending");
    assert!(matches!(
        store.create_app_deployment(php.id, user.id, 6),
        Err(StoreError::AppDeployActive(_))
    ));
    let claimed = store.claim_app_deployment(first.id, 6).unwrap().unwrap();
    assert_eq!(claimed.status, "running");
    assert_eq!(claimed.stage, "preparing");
    store
        .update_app_deployment_stage(first.id, "composer")
        .unwrap();
    store
        .complete_app_deployment(first.id, "composer output", 7)
        .unwrap();
    let done = store.latest_app_deployment(php.id).unwrap().unwrap();
    assert_eq!(done.status, "completed");
    assert_eq!(done.stage, "completed");
    assert_eq!(done.output, "composer output");
    assert_eq!(done.finished_at, Some(7));

    let second = store.create_app_deployment(php.id, user.id, 8).unwrap();
    assert!(store.claim_app_deployment(second.id, 9).unwrap().is_some());
    let pending = store.recover_pending_app_deployments(10).unwrap();
    assert!(pending.is_empty());
    let failed = store.latest_app_deployment(php.id).unwrap().unwrap();
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.stage, "interrupted");
    store
        .fail_app_deployment(second.id, "composer", "boom", "details", 11)
        .unwrap();
    let failed = store.app_deployment(second.id).unwrap().unwrap();
    assert_eq!(failed.error, "boom");
    assert_eq!(failed.output, "details");
}

#[test]
fn v26_database_migrates_to_v28_with_suspension_totp_and_notifications() {
    let path = temp_db("migrate-v26");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for schema in [
            SCHEMA_V9, SCHEMA_V10, SCHEMA_V11, SCHEMA_V12, SCHEMA_V13, SCHEMA_V14, SCHEMA_V15,
            SCHEMA_V16, SCHEMA_V17, SCHEMA_V18, SCHEMA_V19, SCHEMA_V20, SCHEMA_V21, SCHEMA_V22,
            SCHEMA_V23, SCHEMA_V24, SCHEMA_V25, SCHEMA_V26,
        ] {
            connection.execute_batch(schema).unwrap();
        }
    }
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "INSERT INTO users
                     (id, username, display_name, email, password_hash, role, disabled, root,
                      php, state, quota_mb, quota_inodes, created_at, updated_at)
                 VALUES (30000, 'shop', '', '', 'hash', 'user', 0, '/home/shop',
                         '8.2', 'stopped', 512, 0, 1, 1);
                 UPDATE meta SET value = '30001' WHERE key = 'next_id';",
            )
            .unwrap();
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), 26);
    assert_eq!(store.migrate().unwrap(), 28);
    let user = store.user(30_000).unwrap().unwrap();
    let suspended = store
        .suspend_user(user.id, "abuse report", 10)
        .unwrap()
        .unwrap();
    assert_eq!(suspended.state, "suspended");
    assert_eq!(suspended.suspended_at, Some(10));
    assert_eq!(suspended.suspended_reason, "abuse report");
    let resumed = store.resume_user(user.id, 11).unwrap().unwrap();
    assert_eq!(resumed.state, "stopped");
    assert_eq!(resumed.suspended_at, None);
    assert_eq!(resumed.suspended_reason, "");

    let sealed = crate::secrets::SealedSecret {
        nonce: "a".repeat(24),
        ciphertext: "b".repeat(64),
    };
    store.upsert_totp_setup(user.id, &sealed, 12).unwrap();
    let record = store.totp(user.id).unwrap().unwrap();
    assert!(!record.enabled);
    assert_eq!(record.last_used_step, -1);
    let hash = vec![7u8; 32];
    store
        .enable_totp(user.id, 42, std::slice::from_ref(&hash), 13)
        .unwrap();
    let record = store.totp(user.id).unwrap().unwrap();
    assert!(record.enabled);
    assert_eq!(record.last_used_step, 42);
    assert_eq!(store.recovery_codes_remaining(user.id).unwrap(), 1);
    assert!(store.consume_recovery_code(user.id, &hash, 14).unwrap());
    assert!(!store.consume_recovery_code(user.id, &hash, 15).unwrap());
    assert_eq!(store.recovery_codes_remaining(user.id).unwrap(), 0);
    store.update_totp_last_used(user.id, 50).unwrap();
    assert_eq!(store.totp(user.id).unwrap().unwrap().last_used_step, 50);

    let first = store
        .add_notification(user.id, "backup", "info", "Backup complete", 20)
        .unwrap();
    let second = store
        .add_notification(user.id, "quota", "warning", "Over quota", 21)
        .unwrap();
    assert_eq!(store.unread_notifications(user.id).unwrap(), 2);
    let listed = store.notifications(user.id, 10).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, second.id);
    assert_eq!(listed[1].id, first.id);
    assert_eq!(
        store
            .mark_notifications_read(user.id, Some(first.id), 22)
            .unwrap(),
        1
    );
    assert_eq!(store.unread_notifications(user.id).unwrap(), 1);
    assert_eq!(store.mark_notifications_read(user.id, None, 23).unwrap(), 1);
    assert_eq!(store.unread_notifications(user.id).unwrap(), 0);
    store.delete_totp(user.id).unwrap();
    assert!(store.totp(user.id).unwrap().is_none());
}

#[test]
fn v27_database_migrates_to_v28_with_backup_and_custom_tls_metadata() {
    let path = temp_db("migrate-v27");
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        for schema in [
            SCHEMA_V9, SCHEMA_V10, SCHEMA_V11, SCHEMA_V12, SCHEMA_V13, SCHEMA_V14, SCHEMA_V15,
            SCHEMA_V16, SCHEMA_V17, SCHEMA_V18, SCHEMA_V19, SCHEMA_V20, SCHEMA_V21, SCHEMA_V22,
            SCHEMA_V23, SCHEMA_V24, SCHEMA_V25, SCHEMA_V26, SCHEMA_V27,
        ] {
            connection.execute_batch(schema).unwrap();
        }
    }
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "INSERT INTO users
                     (id, username, display_name, email, password_hash, role, disabled, root,
                      php, state, quota_mb, quota_inodes, created_at, updated_at)
                 VALUES (30000, 'shop', '', '', 'hash', 'user', 0, '/home/shop',
                         '8.2', 'stopped', 512, 0, 1, 1);
                 UPDATE meta SET value = '30001' WHERE key = 'next_id';
                 INSERT INTO domains
                     (host, user_id, web_path, php, verify_token)
                 VALUES ('shop.example.com', 30000, 'public_html', '8.2',
                         'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa');
                 INSERT INTO account_backups (user_id, operation, archive_path, created_at)
                 VALUES (30000, 'backup', 'backup.tar.gz', 1);",
            )
            .unwrap();
    }
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), 27);
    assert_eq!(store.migrate().unwrap(), 28);
    let domain = store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.tls_source, "acme");
    let backups = store.account_backups(30_000).unwrap();
    assert_eq!(backups[0].offsite_path, "");
}

#[test]
fn custom_tls_and_scheduled_backups_round_trip() {
    let mut store = open("custom-tls-backups");
    let user = add(&mut store, "shop", 30_000);
    store
        .add_domain(
            "shop.example.com",
            user.id,
            "public_html",
            "8.2",
            &"a".repeat(64),
        )
        .unwrap();
    let sealed = crate::secrets::SealedSecret {
        nonce: "a".repeat(24),
        ciphertext: "b".repeat(64),
    };
    assert!(store
        .set_domain_custom_tls("shop.example.com", &sealed, 10)
        .unwrap());
    let domain = store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.tls_source, "custom");
    assert_eq!(domain.tls_mode, "on");
    assert_eq!(domain.tls_status, "pending");
    assert_eq!(
        store.domain_custom_tls("shop.example.com").unwrap(),
        Some(sealed.clone())
    );
    assert!(!store
        .set_domain_custom_tls("missing.example.com", &sealed, 10)
        .unwrap());
    assert!(store
        .clear_domain_custom_tls("shop.example.com", 11)
        .unwrap());
    let domain = store.domain("shop.example.com").unwrap().unwrap();
    assert_eq!(domain.tls_source, "acme");
    assert_eq!(domain.tls_status, "pending");
    assert!(store
        .domain_custom_tls("shop.example.com")
        .unwrap()
        .is_none());

    let hour = 3_600;
    let now = 1_000_000;
    let scheduled = store.schedule_due_account_backups(hour, now).unwrap();
    assert_eq!(scheduled.len(), 1);
    assert_eq!(scheduled[0].user_id, user.id);
    assert!(scheduled[0].offsite_path.is_empty());
    assert!(store
        .schedule_due_account_backups(hour, now + 10)
        .unwrap()
        .is_empty());
    let job = store
        .claim_account_backup(scheduled[0].id, now + 1)
        .unwrap()
        .unwrap();
    store
        .complete_account_backup(
            job.id,
            "backups/r3panel-backup.tar.gz",
            "/mnt/offsite/shop/r3panel-backup.tar.gz",
            42,
            &"c".repeat(64),
            now + 2,
        )
        .unwrap();
    let completed = store.account_backup(job.id).unwrap().unwrap();
    assert_eq!(
        completed.offsite_path,
        "/mnt/offsite/shop/r3panel-backup.tar.gz"
    );
    assert!(store
        .schedule_due_account_backups(hour, now + 20)
        .unwrap()
        .is_empty());
    let due = store
        .schedule_due_account_backups(hour, now + hour + 10)
        .unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].user_id, user.id);
}

#[test]
fn notifications_are_bounded_prunable_and_capacity_counts_aggregate() {
    let mut store = open("capacity-notifications");
    let user = add(&mut store, "shop", 30_000);
    let mut last_id = 0;
    for index in 0..(NOTIFICATION_LIMIT + 5) {
        let item = store
            .add_notification(
                user.id,
                "quota",
                "info",
                &format!("notice {index}"),
                100 + index,
            )
            .unwrap();
        last_id = item.id;
    }
    assert_eq!(
        store.unread_notifications(user.id).unwrap(),
        NOTIFICATION_LIMIT as u64
    );
    let items = store.notifications(user.id, 500).unwrap();
    assert_eq!(items.len(), NOTIFICATION_LIMIT as usize);
    assert_eq!(items[0].id, last_id);
    assert_eq!(items[items.len() - 1].message, "notice 5");
    assert_eq!(
        store
            .mark_notifications_read(user.id, Some(last_id), 500)
            .unwrap(),
        1
    );
    assert_eq!(
        store.unread_notifications(user.id).unwrap(),
        (NOTIFICATION_LIMIT - 1) as u64
    );
    assert_eq!(store.prune_notifications_read(400).unwrap(), 0);
    assert_eq!(store.prune_notifications_read(501).unwrap(), 1);
    assert_eq!(
        store.notifications(user.id, 500).unwrap().len(),
        (NOTIFICATION_LIMIT - 1) as usize
    );

    let usage = UserUsage {
        user_id: user.id,
        disk_bytes: 1024,
        database_bytes: 2048,
        database_over_quota: true,
        updated_at: 7,
        ..UserUsage::default()
    };
    store.upsert_user_usage(&usage).unwrap();
    let app = store
        .add_app(
            user.id,
            &AppFields {
                name: "worker".to_string(),
                runtime: "php".to_string(),
                working_dir: ".".to_string(),
                command: "php worker.php".to_string(),
                env_json: "{}".to_string(),
                port: None,
                autostart: true,
                enabled: true,
            },
            8,
        )
        .unwrap();
    store.create_app_deployment(app.id, user.id, 9).unwrap();
    store
        .create_account_backup(user.id, "backup", "backup.tar.gz", 10)
        .unwrap();
    assert_eq!(
        store.capacity_counts().unwrap(),
        CapacityCounts {
            usage_snapshots: 1,
            apps_total: 1,
            apps_enabled: 1,
            app_deployments_active: 1,
            account_backups_active: 1,
        }
    );
    assert_eq!(store.usage_totals().unwrap(), (1024, 2048, 1));
}
