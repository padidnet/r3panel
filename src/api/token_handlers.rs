//! API token management endpoints (password-session authenticated only).

use serde_json::{json, Value};

use super::{field_str, map_control, now, object, only, require_csrf, ApiError, App};
use crate::{control, present};

impl App {
    pub(super) fn list_api_tokens(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let tokens = control::list_api_tokens(&self.store, auth.user.id).map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!(tokens.iter().map(present::api_token).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn create_api_token(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let body = object(request)?;
        only(&body, &["name", "scopes", "expires_at"])?;
        let name = field_str(&body, "name")?;
        let scopes_value = body
            .get("scopes")
            .ok_or_else(|| ApiError::bad("missing `scopes`"))?;
        let scopes_array = scopes_value
            .as_array()
            .ok_or_else(|| ApiError::bad("`scopes` must be an array of strings"))?;
        let scopes: Vec<String> = scopes_array
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_string)
                    .ok_or_else(|| ApiError::bad("`scopes` must be an array of strings"))
            })
            .collect::<Result<_, _>>()?;
        let expires_at = match body.get("expires_at") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_i64()
                    .ok_or_else(|| ApiError::bad("`expires_at` must be an integer or null"))?,
            ),
        };
        let created = control::create_api_token(
            &mut self.store,
            auth.user.id,
            name,
            &scopes,
            expires_at,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            201,
            present::api_token_created(&created),
        ))
    }

    pub(super) fn revoke_api_token(
        &mut self,
        request: &super::Request,
        token_id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let token_id = parse_token_id(token_id)?;
        control::revoke_api_token(
            &mut self.store,
            auth.user.id,
            token_id,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "id": token_id, "removed": true }),
        ))
    }
}

fn parse_token_id(value: &str) -> Result<i64, ApiError> {
    value
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(ApiError::not_found)
}
