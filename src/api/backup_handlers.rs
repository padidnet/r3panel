//! Full-account backup and restore endpoints.

use serde_json::Value;

use super::{now, ApiError, App};
use crate::{control, present};

impl App {
    pub(super) fn list_user_backups(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let user = self.user_target(&auth, super::parse_user_id(id)?)?;
        let jobs = self
            .store
            .account_backups(user.id)
            .map_err(super::map_store)?;
        Ok(super::Response::json(
            200,
            serde_json::json!(jobs.iter().map(present::account_backup).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn create_user_backup(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        super::require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let body = super::object(request)?;
        super::only(&body, &[])?;
        let job = control::create_account_backup(
            &mut self.store,
            &self.config,
            id,
            Some(auth.user.id),
            now(),
        )
        .map_err(super::map_control)?;
        Ok(super::Response::json(202, present::account_backup(&job)))
    }

    pub(super) fn restore_user_backup(
        &mut self,
        request: &super::Request,
        id: &str,
    ) -> Result<super::Response, ApiError> {
        let id = super::parse_user_id(id)?;
        let auth = self.authorize_own_or_root(request, id)?;
        super::require_csrf(&auth, request)?;
        self.user_target(&auth, id)?;
        let body = super::object(request)?;
        super::only(&body, &["backup_id", "archive_path", "confirm"])?;
        let backup_id = match body.get("backup_id") {
            None | Some(Value::Null) => None,
            Some(value) => {
                let raw = value
                    .as_i64()
                    .ok_or_else(|| ApiError::bad("`backup_id` must be an integer"))?;
                if raw <= 0 {
                    return Err(ApiError::bad("`backup_id` must be positive"));
                }
                Some(raw)
            }
        };
        let archive_path = match body.get("archive_path") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_str()
                    .ok_or_else(|| ApiError::bad("`archive_path` must be a string"))?,
            ),
        };
        let confirm = body.get("confirm").and_then(Value::as_bool) == Some(true);
        if !confirm {
            return Err(ApiError::bad("restore requires `confirm: true`"));
        }
        let job = control::restore_account_backup(
            &mut self.store,
            &self.config,
            id,
            backup_id,
            archive_path,
            confirm,
            Some(auth.user.id),
            now(),
        )
        .map_err(super::map_control)?;
        Ok(super::Response::json(202, present::account_backup(&job)))
    }
}
