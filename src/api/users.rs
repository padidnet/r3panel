//! Self-service password change and root-only panel user management.

use serde_json::json;

use super::{
    field_str, field_str_value, map_store, now, object, only, require_csrf, ApiError, App,
};
use crate::accounts::AccountError;
use crate::auth;
use crate::present;

impl App {
    pub(super) fn change_password(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let body = object(request)?;
        only(&body, &["current_password", "new_password"])?;
        let current = field_str(&body, "current_password")?;
        let new = field_str(&body, "new_password")?;
        auth::validate_password(new).map_err(ApiError::bad)?;

        let Some((_, hash)) = self
            .store
            .user_by_name(&auth.user.username)
            .map_err(map_account)?
        else {
            return Err(ApiError::unauthenticated());
        };
        let candidate = if current.len() <= auth::MAX_PASSWORD {
            current
        } else {
            ""
        };
        if !auth::verify_password(&hash, candidate) {
            return Err(ApiError::new(
                400,
                "invalid_password",
                "current password is incorrect",
            ));
        }
        let new_hash = auth::hash_password(new).map_err(ApiError::internal)?;
        let revoked = self
            .store
            .set_password_keep_session(&auth.user.username, &new_hash, &auth.token_hash)
            .map_err(map_account)?;
        self.store
            .audit(Some(auth.user.id), None, "auth.password", "", now())
            .map_err(ApiError::internal)?;
        Ok(super::Response::json(
            200,
            json!({ "ok": true, "sessions_revoked": revoked }),
        ))
    }

    pub(super) fn list_users(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let users = self.store.users().map_err(map_account)?;
        Ok(super::Response::json(
            200,
            json!(users.iter().map(present::user).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn create_user(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let body = object(request)?;
        only(&body, &["username", "password", "role"])?;
        let username =
            auth::validate_username(field_str(&body, "username")?).map_err(ApiError::bad)?;
        let password = field_str(&body, "password")?;
        auth::validate_password(password).map_err(ApiError::bad)?;
        let role = match body.get("role") {
            Some(value) => field_str_value(value, "role")?,
            None => "user",
        };
        auth::validate_role(role).map_err(ApiError::bad)?;
        let hash = auth::hash_password(password).map_err(ApiError::internal)?;
        let user = self
            .store
            .create_user(&username, &hash, role, now())
            .map_err(map_account)?;
        self.store
            .audit(Some(auth.user.id), None, "user.create", &username, now())
            .map_err(ApiError::internal)?;
        Ok(super::Response::json(201, present::user(&user)))
    }

    pub(super) fn get_user(
        &mut self,
        request: &super::Request,
        username: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let username = username_path(username)?;
        let Some((user, _)) = self.store.user_by_name(&username).map_err(map_account)? else {
            return Err(ApiError::not_found());
        };
        let tenants = self.store.tenant_ids(user.id).map_err(map_account)?;
        Ok(super::Response::json(
            200,
            json!({ "user": present::user(&user), "tenants": tenants }),
        ))
    }

    pub(super) fn update_user(
        &mut self,
        request: &super::Request,
        username: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let username = username_path(username)?;
        let body = object(request)?;
        only(&body, &["password", "role", "disabled"])?;
        let changes = body
            .keys()
            .filter(|key| matches!(key.as_str(), "password" | "role" | "disabled"))
            .count();
        if changes != 1 {
            return Err(ApiError::bad(
                "provide exactly one of `password`, `role` or `disabled`",
            ));
        }
        let mut detail = "";
        if let Some(value) = body.get("password") {
            let password = field_str_value(value, "password")?;
            auth::validate_password(password).map_err(ApiError::bad)?;
            let hash = auth::hash_password(password).map_err(ApiError::internal)?;
            self.store
                .set_password(&username, &hash)
                .map_err(map_account)?;
            detail = "password";
        } else if let Some(value) = body.get("role") {
            let role = field_str_value(value, "role")?;
            auth::validate_role(role).map_err(ApiError::bad)?;
            self.store.set_role(&username, role).map_err(map_account)?;
            detail = "role";
        } else if let Some(value) = body.get("disabled") {
            let disabled = value
                .as_bool()
                .ok_or_else(|| ApiError::bad("`disabled` must be a boolean"))?;
            self.store
                .set_disabled(&username, disabled)
                .map_err(map_account)?;
            detail = "disabled";
        }
        let Some((user, _)) = self.store.user_by_name(&username).map_err(map_account)? else {
            return Err(ApiError::not_found());
        };
        self.store
            .audit(
                Some(auth.user.id),
                None,
                "user.update",
                &format!("{username} {detail}"),
                now(),
            )
            .map_err(ApiError::internal)?;
        Ok(super::Response::json(200, present::user(&user)))
    }

    pub(super) fn grant_tenant(
        &mut self,
        request: &super::Request,
        username: &str,
        tenant_id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let username = username_path(username)?;
        let tenant_id = super::parse_tenant_id(tenant_id)?;
        if self.store.tenant(tenant_id).map_err(map_store)?.is_none() {
            return Err(ApiError::not_found());
        }
        self.store
            .grant_tenant(&username, tenant_id)
            .map_err(map_account)?;
        self.store
            .audit(
                Some(auth.user.id),
                Some(tenant_id),
                "user.grant",
                &username,
                now(),
            )
            .map_err(ApiError::internal)?;
        Ok(super::Response::json(
            200,
            json!({ "username": username, "tenant_id": tenant_id, "granted": true }),
        ))
    }

    pub(super) fn revoke_tenant(
        &mut self,
        request: &super::Request,
        username: &str,
        tenant_id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        require_csrf(&auth, request)?;
        let username = username_path(username)?;
        let tenant_id = super::parse_tenant_id(tenant_id)?;
        if self.store.tenant(tenant_id).map_err(map_store)?.is_none() {
            return Err(ApiError::not_found());
        }
        self.store
            .revoke_tenant(&username, tenant_id)
            .map_err(map_account)?;
        self.store
            .audit(
                Some(auth.user.id),
                Some(tenant_id),
                "user.revoke",
                &username,
                now(),
            )
            .map_err(ApiError::internal)?;
        Ok(super::Response::json(
            200,
            json!({ "username": username, "tenant_id": tenant_id, "granted": false }),
        ))
    }
}

fn username_path(value: &str) -> Result<String, ApiError> {
    auth::validate_username(value).map_err(|_| ApiError::not_found())
}

fn map_account(error: AccountError) -> ApiError {
    match error {
        AccountError::DuplicateUsername => {
            ApiError::new(409, "conflict", "panel username already exists")
        }
        AccountError::UnknownUser(_) | AccountError::UnknownTenant(_) => ApiError::not_found(),
        AccountError::LastRoot => ApiError::new(
            409,
            "last_root",
            "refusing to disable or demote the last enabled root",
        ),
        AccountError::InvalidRole => ApiError::bad("role must be `root` or `user`"),
        AccountError::Sqlite(other) => ApiError::internal(other),
    }
}
