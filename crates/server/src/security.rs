//! Request guards. Without a token the server only listens on loopback, and the guards stop
//! other web pages in the same browser from driving it (DNS rebinding, cross-site requests).
//! With a token every API call needs it, as a bearer header or a session cookie.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use nf_core::AppConfig;
use serde::Deserialize;
use serde_json::json;
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::error::ApiError;

const SESSION_COOKIE: &str = "nf_session";
const MAX_SESSIONS: usize = 64;

#[derive(Clone)]
pub struct Guard {
    token: Option<Arc<str>>,
    hosts: Arc<HashSet<String>>,
    sessions: Arc<Mutex<Vec<String>>>,
}

impl Guard {
    pub fn new(config: &AppConfig) -> Self {
        let hosts = ["localhost", "127.0.0.1", "[::1]"]
            .into_iter()
            .map(String::from)
            .chain([config.bind.ip().to_string()])
            .chain(config.allowed_hosts.iter().map(|h| h.to_ascii_lowercase()))
            .collect();
        Self {
            token: config.api_token.as_deref().map(Arc::from),
            hosts: Arc::new(hosts),
            sessions: Arc::default(),
        }
    }

    fn token_matches(&self, candidate: &str) -> bool {
        self.token
            .as_ref()
            .is_some_and(|t| bool::from(t.as_bytes().ct_eq(candidate.as_bytes())))
    }

    fn authorized(&self, headers: &HeaderMap) -> bool {
        if self.token.is_none() {
            return true;
        }
        let bearer = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        if bearer.is_some_and(|t| self.token_matches(t)) {
            return true;
        }
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|pair| pair.trim().split_once('='))
            .any(|(name, value)| name == SESSION_COOKIE && sessions.iter().any(|s| s == value))
    }
}

fn host_name(authority: &str) -> String {
    let name = if authority.starts_with('[') {
        authority
            .find(']')
            .map_or(authority, |end| &authority[..=end])
    } else {
        authority.split(':').next().unwrap_or(authority)
    };
    name.to_ascii_lowercase()
}

fn forbidden(message: &str) -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "forbidden", message)
}

/// Applies to every request, including static files.
pub async fn check_origin(State(guard): State<Guard>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .or_else(|| request.uri().authority().map(|a| a.to_string()));

    // With a token, a rebound hostname has no credentials, so any host name may be used.
    if guard.token.is_none()
        && !host
            .as_deref()
            .is_some_and(|h| guard.hosts.contains(&host_name(h)))
    {
        return forbidden("unrecognised Host header").into_response();
    }

    let safe = matches!(*request.method(), Method::GET | Method::HEAD);
    if !safe {
        let cross_site = headers
            .get("sec-fetch-site")
            .is_some_and(|v| v == "cross-site");
        let foreign_origin = headers.get(header::ORIGIN).is_some_and(|origin| {
            let authority = origin
                .to_str()
                .ok()
                .and_then(|o| o.split_once("://"))
                .map(|p| p.1);
            authority.is_none() || authority != host.as_deref()
        });
        if cross_site || foreign_origin {
            return forbidden("cross-origin requests are not allowed").into_response();
        }
    }

    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "no-referrer"),
        (
            "content-security-policy",
            "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; \
             media-src 'self' blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'",
        ),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

pub async fn require_auth(State(guard): State<Guard>, request: Request, next: Next) -> Response {
    if guard.authorized(request.headers()) {
        next.run(request).await
    } else {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "a valid API token is required",
        )
        .into_response()
    }
}

#[derive(Deserialize)]
pub struct Login {
    token: String,
}

/// Exchanges the token for an HttpOnly cookie, which event streams and audio tags can use.
pub async fn create_session(
    State(guard): State<Guard>,
    Json(login): Json<Login>,
) -> Result<Response, ApiError> {
    if !guard.token_matches(&login.token) {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "wrong token",
        ));
    }
    let session = format!("{}{}", Uuid::now_v7().simple(), Uuid::now_v7().simple());
    {
        let mut sessions = guard.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if sessions.len() == MAX_SESSIONS {
            sessions.remove(0);
        }
        sessions.push(session.clone());
    }
    let cookie = format!("{SESSION_COOKIE}={session}; HttpOnly; SameSite=Strict; Path=/");
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({ "ok": true }))).into_response())
}

#[cfg(test)]
mod tests {
    use super::host_name;

    #[test]
    fn strips_ports_and_keeps_ipv6_brackets() {
        assert_eq!(host_name("LocalHost:7878"), "localhost");
        assert_eq!(host_name("[::1]:80"), "[::1]");
        assert_eq!(host_name("evil.example"), "evil.example");
    }
}
