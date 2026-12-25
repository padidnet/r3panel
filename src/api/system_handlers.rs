//! Shared status, audit and queue/jobs read endpoints.

use serde_json::json;

use super::{ApiError, App};
use crate::{present, system};

impl App {
    pub(super) fn branding(&self) -> Result<super::Response, ApiError> {
        let logo = if self.config.brand_logo.is_empty() {
            crate::config::DEFAULT_BRAND_LOGO
        } else {
            self.config.brand_logo.as_str()
        };
        Ok(super::Response::json(
            200,
            json!({
                "title": self.config.brand_title,
                "description": self.config.brand_description,
                "logo": logo,
            }),
        ))
    }

    pub(super) fn status(&mut self, request: &super::Request) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let status = system::status(&self.store, &self.config).map_err(super::map_system)?;
        Ok(super::Response::json(200, present::status(&status)))
    }

    pub(super) fn audit(
        &mut self,
        request: &super::Request,
        limit: Option<&str>,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let limit = match limit {
            None => 100,
            Some(value) => value
                .parse::<u32>()
                .ok()
                .filter(|value| (1..=1000).contains(value))
                .ok_or_else(|| ApiError::bad("`limit` must be between 1 and 1000"))?,
        };
        let entries = system::audit(&self.store, limit).map_err(super::map_system)?;
        Ok(super::Response::json(
            200,
            json!(entries.iter().map(present::audit_entry).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn jobs(&mut self, request: &super::Request) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        self.require_root(&auth)?;
        let jobs = system::jobs(&self.store, &self.config).map_err(super::map_system)?;
        Ok(super::Response::json(200, present::jobs(&jobs)))
    }
}
