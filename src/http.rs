//! Minimal HTTP/1.1 parsing for the unix-socket API.
//!
//! Only what nginx sends: one request, a `Content-Length` body, then close.
//! Chunked bodies, pipelining and query strings are rejected.

use std::io::{self, Read, Write};

use serde_json::{json, Value};

/// Maximum request head, including the request line and headers.
pub const MAX_HEAD: usize = 16 * 1024;
/// Maximum JSON body.
pub const MAX_BODY: usize = 64 * 1024;
const MAX_HEADERS: usize = 64;

/// A parsed request.
#[derive(Debug, Clone)]
pub struct Request {
    /// Uppercase method.
    pub method: String,
    /// Absolute path without a query string.
    pub path: String,
    /// Lowercase header names.
    pub headers: Vec<(String, String)>,
    /// Body bytes.
    pub body: Vec<u8>,
}

impl Request {
    /// First value for a lowercase header name.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// An HTTP response.
#[derive(Debug, Clone)]
pub struct Response {
    /// HTTP status.
    pub status: u16,
    /// Serialized body.
    pub body: String,
    /// Optional content type; JSON when absent.
    pub content_type: Option<&'static str>,
    /// Optional `Set-Cookie`.
    pub set_cookie: Option<String>,
    /// Optional `WWW-Authenticate` challenge.
    pub www_authenticate: Option<&'static str>,
}

impl Response {
    /// A JSON response with the standard shape.
    pub fn json(status: u16, body: Value) -> Self {
        Self {
            status,
            body: body.to_string(),
            content_type: None,
            set_cookie: None,
            www_authenticate: None,
        }
    }

    /// A Prometheus 0.0.4 exposition response.
    pub fn prometheus(body: String) -> Self {
        Self {
            status: 200,
            body,
            content_type: Some("text/plain; version=0.0.4; charset=utf-8"),
            set_cookie: None,
            www_authenticate: None,
        }
    }

    /// An error response `{code, message}`.
    pub fn error(status: u16, code: &str, message: &str) -> Self {
        Self::json(status, json!({ "code": code, "message": message }))
    }

    /// Add a `Set-Cookie` header.
    pub fn cookie(mut self, cookie: String) -> Self {
        self.set_cookie = Some(cookie);
        self
    }

    /// Add a Basic `WWW-Authenticate` challenge.
    pub fn challenge(mut self) -> Self {
        self.www_authenticate = Some("Basic realm=\"r3panel\", charset=\"UTF-8\"");
        self
    }
}

/// Request parse failure.
#[derive(Debug)]
pub enum HttpError {
    /// The peer closed or the read failed.
    Io(io::Error),
    /// Malformed syntax or a disallowed feature.
    Malformed(&'static str),
    /// The body is too large.
    TooLarge,
}

impl From<io::Error> for HttpError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl HttpError {
    /// A response for client-visible failures; `None` closes quietly.
    pub fn response(&self) -> Option<Response> {
        match self {
            Self::Io(_) => None,
            Self::Malformed(message) => Some(Response::error(400, "bad_request", message)),
            Self::TooLarge => Some(Response::error(
                413,
                "too_large",
                "request body is too large",
            )),
        }
    }
}

/// Read and parse one request.
pub fn read_request<R: Read>(reader: &mut R) -> Result<Request, HttpError> {
    let mut buffer = Vec::with_capacity(2048);
    let head_end = loop {
        if let Some(position) = find(&buffer, b"\r\n\r\n") {
            break position;
        }
        if buffer.len() >= MAX_HEAD {
            return Err(HttpError::Malformed("request head is too large"));
        }
        let mut chunk = [0u8; 2048];
        let read = reader.read(&mut chunk)?;
        if read == 0 {
            return Err(HttpError::Malformed("incomplete request head"));
        }
        buffer.extend_from_slice(&chunk[..read]);
    };

    let head = std::str::from_utf8(&buffer[..head_end])
        .map_err(|_| HttpError::Malformed("request head is not UTF-8"))?;
    let mut lines = head.split("\r\n");
    let request_line = lines
        .next()
        .ok_or(HttpError::Malformed("missing request line"))?;
    let mut parts = request_line.split(' ');
    let (Some(method), Some(path), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(HttpError::Malformed("malformed request line"));
    };
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(HttpError::Malformed("unsupported HTTP version"));
    }
    if method.is_empty()
        || !method
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte == b'-')
    {
        return Err(HttpError::Malformed("malformed method"));
    }
    validate_path(path)?;

    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or(HttpError::Malformed("malformed header"))?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(HttpError::Malformed("malformed header name"));
        }
        let name = name.to_ascii_lowercase();
        if value
            .bytes()
            .any(|byte| byte.is_ascii_control() && byte != b'\t')
        {
            return Err(HttpError::Malformed("control character in header value"));
        }
        if headers.iter().any(|(seen, _)| seen == &name) {
            return Err(HttpError::Malformed("duplicate header"));
        }
        if headers.len() >= MAX_HEADERS {
            return Err(HttpError::Malformed("too many headers"));
        }
        headers.push((name, value.trim().to_string()));
    }
    if headers.iter().any(|(name, _)| name == "transfer-encoding") {
        return Err(HttpError::Malformed("transfer-encoding is not supported"));
    }
    let length = match headers.iter().find(|(name, _)| name == "content-length") {
        Some((_, value)) => value
            .parse::<usize>()
            .map_err(|_| HttpError::Malformed("malformed content-length"))?,
        None => 0,
    };
    if length > MAX_BODY {
        return Err(HttpError::TooLarge);
    }

    let mut body = buffer[head_end + 4..].to_vec();
    if body.len() > length {
        return Err(HttpError::Malformed("body is longer than content-length"));
    }
    while body.len() < length {
        let mut chunk = [0u8; 2048];
        let read = reader.read(&mut chunk)?;
        if read == 0 {
            return Err(HttpError::Malformed("incomplete body"));
        }
        body.extend_from_slice(&chunk[..read]);
    }

    Ok(Request {
        method: method.to_string(),
        path: path.to_string(),
        headers,
        body,
    })
}

fn validate_path(path: &str) -> Result<(), HttpError> {
    if !path.starts_with('/') || path.len() > 1024 {
        return Err(HttpError::Malformed("malformed path"));
    }
    if path.contains('?') || path.contains('#') {
        return Err(HttpError::Malformed("query strings are not supported"));
    }
    if !path.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(HttpError::Malformed("non-ASCII path"));
    }
    for segment in path.split('/') {
        if segment == "." || segment == ".." {
            return Err(HttpError::Malformed("path traversal"));
        }
    }
    Ok(())
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Write one response and close the connection.
pub fn write_response<W: Write>(writer: &mut W, response: &Response) -> io::Result<()> {
    let content_type = response
        .content_type
        .unwrap_or("application/json; charset=utf-8");
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {content_type}\r\n\
         Content-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n",
        response.status,
        reason(response.status),
        response.body.len()
    );
    if let Some(cookie) = &response.set_cookie {
        head.push_str("Set-Cookie: ");
        head.push_str(cookie);
        head.push_str("\r\n");
    }
    if let Some(challenge) = response.www_authenticate {
        head.push_str("WWW-Authenticate: ");
        head.push_str(challenge);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes())?;
    writer.write_all(response.body.as_bytes())?;
    writer.flush()
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn parse(raw: &str) -> Result<Request, HttpError> {
        read_request(&mut Cursor::new(raw.as_bytes().to_vec()))
    }

    #[test]
    fn reads_a_json_request() {
        let request = parse(
            "POST /v1/auth/login HTTP/1.1\r\nHost: panel\r\n\
             Content-Length: 2\r\nContent-Type: application/json\r\n\r\n{}",
        )
        .unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/v1/auth/login");
        assert_eq!(request.header("host"), Some("panel"));
        assert_eq!(request.body, b"{}");
    }

    #[test]
    fn rejects_ambiguous_or_dangerous_requests() {
        for raw in [
            "GET /v1/health?x=1 HTTP/1.1\r\n\r\n",
            "GET /v1/../etc HTTP/1.1\r\n\r\n",
            "POST /v1 HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
            "GET /v1 HTTP/1.1\r\nX: 1\r\nX: 2\r\n\r\n",
            "GET /v1 HTTP/2.0\r\n\r\n",
        ] {
            assert!(parse(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn enforces_the_body_limit() {
        let raw = format!(
            "POST /v1 HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            MAX_BODY + 1
        );
        assert!(matches!(parse(&raw), Err(HttpError::TooLarge)));
    }

    #[test]
    fn writes_prometheus_content_type() {
        let mut output = Vec::new();
        write_response(&mut output, &Response::prometheus("x 1\n".to_string())).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("Content-Type: text/plain; version=0.0.4; charset=utf-8\r\n"));
        assert!(text.ends_with("x 1\n"));
    }

    #[test]
    fn writes_a_complete_response() {
        let mut output = Vec::new();
        write_response(
            &mut output,
            &Response::error(401, "unauthenticated", "login required")
                .cookie("__Host-r3panel=x; Secure".to_string()),
        )
        .unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.starts_with("HTTP/1.1 401 Unauthorized\r\n"));
        assert!(text.contains("Connection: close\r\n"));
        assert!(text.contains("Set-Cookie: __Host-r3panel=x; Secure\r\n"));
        assert!(text.ends_with("{\"code\":\"unauthenticated\",\"message\":\"login required\"}"));
        assert!(!text.contains("WWW-Authenticate"));

        let mut output = Vec::new();
        write_response(
            &mut output,
            &Response::error(401, "unauthenticated", "login required").challenge(),
        )
        .unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("WWW-Authenticate: Basic realm=\"r3panel\", charset=\"UTF-8\"\r\n"));
    }
}
