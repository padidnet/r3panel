//! Self-service notification inbox endpoints.

use serde_json::{json, Value};

use super::{field_u64_value, map_control, now, object, only, require_csrf, ApiError, App};
use crate::{control, present};

impl App {
    pub(super) fn list_notifications(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let items = control::list_notifications(&self.store, auth.user.id).map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!(items.iter().map(present::notification).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn mark_notifications_read(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let body = object(request)?;
        only(&body, &["id", "all"])?;
        let id = match body.get("id") {
            None | Some(Value::Null) => None,
            Some(value) => {
                let raw = field_u64_value(value, "id")?;
                let id = i64::try_from(raw).map_err(|_| ApiError::bad("`id` is too large"))?;
                if id <= 0 {
                    return Err(ApiError::bad("`id` must be a positive integer"));
                }
                Some(id)
            }
        };
        let all = match body.get("all") {
            None | Some(Value::Null) => false,
            Some(value) => value
                .as_bool()
                .ok_or_else(|| ApiError::bad("`all` must be a boolean"))?,
        };
        if id.is_none() && !all {
            return Err(ApiError::bad(
                "provide either a notification `id` or `all: true`",
            ));
        }
        let updated = control::mark_notifications_read(
            &mut self.store,
            auth.user.id,
            id,
            all,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(200, json!({ "updated": updated })))
    }
}
