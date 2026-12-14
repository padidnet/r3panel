//! Domain endpoints.

use serde_json::json;

use super::{field_i64, field_str, map_control, now, object, only, require_csrf, ApiError, App};
use crate::{control, present};

impl App {
    pub(super) fn list_domains(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let domains = self.visible_domains(&auth)?;
        Ok(super::Response::json(
            200,
            json!(domains.iter().map(present::domain).collect::<Vec<_>>()),
        ))
    }

    pub(super) fn get_domain(
        &mut self,
        request: &super::Request,
        host: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        let domain = self.domain(&auth, &super::parse_domain(host)?)?;
        Ok(super::Response::json(200, present::domain(&domain)))
    }

    pub(super) fn create_domain(
        &mut self,
        request: &super::Request,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let body = object(request)?;
        only(&body, &["tenant_id", "host"])?;
        let tenant_id = field_i64(&body, "tenant_id")?;
        let host = field_str(&body, "host")?;
        self.tenant(&auth, tenant_id)?;
        let domain = control::create_domain(
            &mut self.store,
            &self.config,
            tenant_id,
            host,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(201, present::domain(&domain)))
    }

    pub(super) fn verify_domain(
        &mut self,
        request: &super::Request,
        host: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let domain = self.domain(&auth, &super::parse_domain(host)?)?;
        let (host, tenant_id) = control::verify_domain(
            &mut self.store,
            &self.config,
            &domain.host,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "host": host, "tenant_id": tenant_id, "queued": true }),
        ))
    }

    pub(super) fn delete_domain(
        &mut self,
        request: &super::Request,
        host: &str,
    ) -> Result<super::Response, ApiError> {
        let auth = self.authenticate(request)?;
        require_csrf(&auth, request)?;
        let host = super::parse_domain(host)?;
        let domain = self.domain(&auth, &host)?;
        let (host, _) = control::delete_domain(
            &mut self.store,
            &self.config,
            &domain.host,
            Some(auth.user.id),
            now(),
        )
        .map_err(map_control)?;
        Ok(super::Response::json(
            200,
            json!({ "host": host, "removed": true }),
        ))
    }
}
