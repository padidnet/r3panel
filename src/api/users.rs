//! Self-service password change.

use serde_json::json;

use super::{field_str, map_control, now, object, only, require_csrf, ApiError, App};
use crate::accounts::AccountError;
use crate::auth;
use crate::control;

pub(super) fn map_account(error: AccountError) -> ApiError {
    match error {
        AccountError::UnknownUser(name) => {
            ApiError::new(404, "not_found", format!("user {name} not found"))
        }
        AccountError::LastRoot => {
            ApiError::new(409, "conflict", "cannot disable or demote the last root")
        }
        AccountError::InvalidRole => ApiError::bad("role must be `root` or `user`"),
        AccountError::DuplicateUsername => {
            ApiError::new(409, "conflict", "username already exists")
        }
        other => ApiError::internal(other),
    }
}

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
        let revoked = control::change_password_keep_session(
            &mut self.store,
            &self.config,
            &auth.user.username,
            new,
            &auth.token_hash,
        )
        .map_err(map_control)?;
        self.store
            .audit(Some(auth.user.id), None, "auth.password", "", now())
            .map_err(ApiError::internal)?;
        Ok(super::Response::json(
            200,
            json!({ "ok": true, "sessions_revoked": revoked }),
        ))
    }
}
