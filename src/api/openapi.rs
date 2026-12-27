//! OpenAPI document generated from the route table in [`super::routes`].
//!
//! Path operations, parameters, request bodies, success responses and error
//! responses come from the route table. Shared schema/component definitions
//! are kept in `openapi_components.json`; the document is generated at runtime
//! and can be printed with `r3panel openapi` or fetched at `/v1/openapi.json`.

use std::sync::OnceLock;

use serde_json::{json, Map, Value};

use super::routes::{self, AuthKind, Handler, Route, Schema};

const COMPONENTS: &str = include_str!("openapi_components.json");
const DESCRIPTION: &str = "JSON control API over the unix socket `/run/r3panel/api.sock`. nginx terminates HTTPS and proxies `/v1/`. Authenticate with the `__Host-r3panel` cookie or a per-account `__Host-r3panel-a-<username>` cookie selected by the `X-R3Panel-Account` header for multi-account browser tabs; session mutations also require the per-session `X-CSRF-Token`. Scoped API tokens (`r3t_...`) authenticate JSON requests with `Authorization: Bearer <token>` (no CSRF) and authorize `/files/` and Adminer only through `/v1/files/authorize` / `/v1/adminer/authorize`; file/WebDAV clients may send HTTP Basic `username:<token>`. Login failures are throttled per username and source address.";

/// Cached generated OpenAPI 3.0 JSON document (pretty-printed, trailing newline).
pub(crate) fn document() -> &'static str {
    static DOCUMENT: OnceLock<String> = OnceLock::new();
    DOCUMENT.get_or_init(build).as_str()
}

fn build() -> String {
    let components: Value =
        serde_json::from_str(COMPONENTS).expect("embedded openapi components must be valid JSON");
    let mut paths = Map::new();
    for route in routes::ROUTES {
        let entry = paths
            .entry(route.path.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        let item = entry.as_object_mut().expect("path item is an object");
        if !item.contains_key("parameters") {
            let parameters: Vec<Value> = path_parameters(route.path)
                .into_iter()
                .map(|name| json!({"$ref": format!("#/components/parameters/{}", parameter_component(&name))}))
                .collect();
            if !parameters.is_empty() {
                item.insert("parameters".to_string(), Value::Array(parameters));
            }
        }
        item.insert(route.method.to_ascii_lowercase(), operation(route));
    }
    let document = json!({
        "openapi": "3.0.3",
        "info": {
            "title": "r3panel operator API",
            "version": "1.0.0",
            "description": DESCRIPTION,
            "license": {"name": "MIT OR Apache-2.0"}
        },
        "x-r3panel-schema-version": 20,
        "servers": [
            {
                "url": "https://panel.example.com",
                "description": "Operator panel host (nginx to unix socket)"
            }
        ],
        "security": [{"cookieAuth": []}],
        "paths": Value::Object(paths),
        "components": components
    });
    let mut text = serde_json::to_string_pretty(&document).expect("OpenAPI document serializes");
    text.push('\n');
    text
}

fn path_parameters(path: &str) -> Vec<String> {
    path.split('/')
        .filter_map(|segment| {
            segment
                .strip_prefix('{')
                .and_then(|segment| segment.strip_suffix('}'))
                .map(str::to_string)
        })
        .collect()
}

fn parameter_component(name: &str) -> &'static str {
    match name {
        "user_id" => "UserId",
        "host" => "Host",
        "key_id" => "KeyId",
        "database_id" => "DatabaseId",
        "backup_id" => "BackupId",
        "app_id" => "AppId",
        "route_id" => "RouteId",
        "job_id" => "CronJobId",
        "package_id" => "PackageId",
        "token_id" => "TokenId",
        "limit" => "AuditLimit",
        _ => "Unknown",
    }
}

fn schema(schema: Schema) -> Value {
    match schema {
        Schema::Ref(name) => json!({"$ref": format!("#/components/schemas/{name}")}),
        Schema::Array(name) => json!({
            "type": "array",
            "items": {"$ref": format!("#/components/schemas/{name}")}
        }),
        Schema::Inline(text) => {
            serde_json::from_str(text).expect("route inline schema must be valid JSON")
        }
    }
}

fn operation(route: &Route) -> Value {
    let mut operation = Map::new();
    operation.insert(
        "operationId".to_string(),
        Value::String(route.operation_id.to_string()),
    );
    operation.insert(
        "summary".to_string(),
        Value::String(route.summary.to_string()),
    );
    match (route.auth, route.csrf) {
        (AuthKind::Public, _) => {
            operation.insert("security".to_string(), json!([]));
        }
        (AuthKind::Session, true) => {
            operation.insert(
                "security".to_string(),
                json!([{"cookieAuth": [], "csrfToken": []}]),
            );
        }
        (AuthKind::Session, false) => {
            operation.insert("security".to_string(), json!([{"cookieAuth": []}]));
        }
        (AuthKind::SessionOrToken, true) => {
            operation.insert(
                "security".to_string(),
                json!([{"cookieAuth": [], "csrfToken": []}, {"bearerAuth": []}]),
            );
        }
        (AuthKind::SessionOrToken, false) => {
            operation.insert(
                "security".to_string(),
                json!([{"cookieAuth": []}, {"bearerAuth": []}]),
            );
        }
        (AuthKind::BasicOrSession, _) => {
            operation.insert(
                "security".to_string(),
                json!([{"cookieAuth": []}, {"basicAuth": []}, {"bearerAuth": []}]),
            );
        }
    }
    if let Some(request) = route.request {
        operation.insert(
            "requestBody".to_string(),
            json!({
                "required": true,
                "content": {
                    "application/json": {"schema": schema(request)}
                }
            }),
        );
    }
    let mut responses = Map::new();
    let success_code = route.success_status.to_string();
    let success = match route.success {
        Some(success) => {
            let media = if route.handler == Handler::MetricsPrometheus {
                "text/plain"
            } else {
                "application/json"
            };
            json!({
                "description": success_description(route.success_status),
                "content": {media: {"schema": schema(success)}}
            })
        }
        None => json!({"description": success_description(route.success_status)}),
    };
    responses.insert(success_code, success);
    for (code, name) in error_responses(route) {
        responses.insert(
            code.to_string(),
            json!({"$ref": format!("#/components/responses/{name}")}),
        );
    }
    operation.insert("responses".to_string(), Value::Object(responses));
    Value::Object(operation)
}

fn success_description(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Queued",
        204 => "Authorized",
        _ => "OK",
    }
}

fn error_responses(route: &Route) -> Vec<(&'static str, &'static str)> {
    match route.handler {
        Handler::Health | Handler::Openapi | Handler::Branding | Handler::MetricsPrometheus => {
            Vec::new()
        }
        Handler::Login => vec![
            ("400", "BadRequest"),
            ("401", "Unauthorized"),
            ("415", "UnsupportedMedia"),
            ("429", "RateLimited"),
        ],
        _ if route.csrf => vec![
            ("400", "BadRequest"),
            ("401", "Unauthorized"),
            ("403", "Forbidden"),
            ("404", "NotFound"),
            ("409", "Conflict"),
            ("415", "UnsupportedMedia"),
        ],
        _ => vec![
            ("401", "Unauthorized"),
            ("403", "Forbidden"),
            ("404", "NotFound"),
        ],
    }
}
