//! JSON shapes shared by the CLI and the HTTP API.

use serde_json::{json, Value};

use crate::{accounts, domains, names, store};

/// One tenant.
pub fn tenant(tenant: &store::Tenant) -> Value {
    json!({
        "id": tenant.id,
        "username": tenant.username,
        "php": tenant.php,
        "state": tenant.state,
        "root": tenant.root,
        "quota_mb": tenant.quota_mb,
        "quota_inodes": tenant.quota_inodes,
        "unix_user": names::unix_user(tenant.id),
        "database": names::database(tenant.id),
        "cron_timer": names::cron_timer(tenant.id),
    })
}

/// One tenant SSH public key.
pub fn tenant_key(key: &store::TenantKey) -> Value {
    json!({
        "id": key.id,
        "tenant_id": key.tenant_id,
        "name": key.name,
        "public_key": key.public_key,
        "fingerprint": key.fingerprint,
        "created_at": key.created_at,
    })
}

/// One hostname binding.
pub fn domain(domain: &store::Domain) -> Value {
    json!({
        "host": domain.host,
        "tenant_id": domain.tenant_id,
        "status": domain.status,
        "verify_token": domain.token,
        "txt_name": domains::verification_name(&domain.host),
        "txt_value": format!("r3panel-verify={}", domain.token),
        "verified_at": domain.verified_at,
        "checked_at": domain.checked_at,
        "failed_at": domain.failed_at,
    })
}

/// One panel user.
pub fn user(user: &accounts::User) -> Value {
    json!({
        "id": user.id,
        "username": user.username,
        "role": user.role,
        "disabled": user.disabled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tenant() -> store::Tenant {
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

    fn sample_domain() -> store::Domain {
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
    fn tenant_shape_has_paths_and_derived_names() {
        let value = tenant(&sample_tenant());
        assert_eq!(value["id"], json!(30_000));
        assert_eq!(value["database"], json!("r3panel_30000"));
        assert_eq!(value["unix_user"], json!("r3panel_30000"));
        assert_eq!(value["cron_timer"], json!("r3panel-cron@30000.timer"));
    }

    #[test]
    fn tenant_key_shape_has_fingerprint_and_not_secret_material() {
        let value = tenant_key(&store::TenantKey {
            id: 7,
            tenant_id: 30_000,
            name: "laptop".to_string(),
            public_key: "ssh-ed25519 AAAA".to_string(),
            fingerprint: "SHA256:abc".to_string(),
            created_at: 12,
        });
        assert_eq!(value["id"], json!(7));
        assert_eq!(value["name"], json!("laptop"));
        assert_eq!(value["fingerprint"], json!("SHA256:abc"));
    }

    #[test]
    fn domain_shape_has_verification_fields() {
        let value = domain(&sample_domain());
        assert_eq!(value["txt_name"], json!("_r3panel.shop.example.com"));
        assert_eq!(
            value["txt_value"],
            json!(format!("r3panel-verify={}", "a".repeat(64)))
        );
        assert_eq!(value["failed_at"], json!(20));
    }

    #[test]
    fn user_shape_hides_password_material() {
        let value = user(&accounts::User {
            id: 1,
            username: "admin".to_string(),
            role: "root".to_string(),
            disabled: false,
        });
        assert_eq!(value["username"], json!("admin"));
        assert!(value.get("password_hash").is_none());
    }
}
