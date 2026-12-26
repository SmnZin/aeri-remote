use super::AuthQuery;
use axum::{
    extract::{ConnectInfo, State},
    http::{header, HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
const COOKIE_NAME: &str = "aeri_token";

#[derive(Clone, Default)]
pub(super) struct AuthRateLimit(Arc<Mutex<HashMap<IpAddr, (Instant, u32)>>>);

impl AuthRateLimit {
    pub(super) fn update(&self, ip: IpAddr, failed: bool, now: Instant) -> bool {
        let mut entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        entries.retain(|_, (start, _)| now.duration_since(*start) < Duration::from_secs(60));
        if let Some((_, count)) = entries.get_mut(&ip) {
            if *count >= 10 {
                return false;
            }
            if failed {
                *count += 1;
            }
        } else {
            if entries.len() >= 4096 {
                return false;
            }
            if failed {
                entries.insert(ip, (now, 1));
            }
        }
        true
    }
}

pub(super) async fn limit_failed_auth(
    State(limiter): State<AuthRateLimit>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    if !request.uri().path().starts_with("/api/") && request.uri().path() != "/ws" {
        return next.run(request).await;
    }
    let Some(ConnectInfo(peer)) = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .copied()
    else {
        eprintln!("No se pudo identificar la conexión para limitar intentos");
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    if !limiter.update(peer.ip(), false, Instant::now()) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "Demasiados intentos; espera un minuto",
        )
            .into_response();
    }
    let response = next.run(request).await;
    if response.status() == StatusCode::UNAUTHORIZED {
        limiter.update(peer.ip(), true, Instant::now());
    }
    response
}

pub(super) async fn check_browser_origin(request: axum::extract::Request, next: Next) -> Response {
    let method = request.method();
    let protected = method != axum::http::Method::GET && method != axum::http::Method::HEAD
        || request.uri().path() == "/ws";
    if protected && !same_origin_or_absent(request.headers()) {
        return (StatusCode::FORBIDDEN, "Origen no permitido").into_response();
    }
    next.run(request).await
}

pub(super) fn same_origin_or_absent(headers: &HeaderMap) -> bool {
    let mut origins = headers.get_all(header::ORIGIN).iter();
    let Some(origin) = origins.next() else {
        return true;
    };
    if origins.next().is_some() {
        return false;
    }
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Ok(origin) = origin.to_str().unwrap_or("").parse::<axum::http::Uri>() else {
        return false;
    };
    matches!(origin.scheme_str(), Some("http" | "https"))
        && origin.path() == "/"
        && origin.query().is_none()
        && origin
            .authority()
            .is_some_and(|authority| authority.as_str().eq_ignore_ascii_case(host))
        && !host.contains('@')
}

pub(super) fn url_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

fn is_cookie_safe(token: &str) -> bool {
    !token.is_empty()
        && token
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b';' | b'"' | b'\\' | b','))
}

pub(super) fn build_set_cookie_header(token: &str) -> Option<axum::http::HeaderValue> {
    if !is_cookie_safe(token) {
        return None;
    }
    let val = format!("{COOKIE_NAME}={token}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax");
    axum::http::HeaderValue::from_str(&val).ok()
}

fn extract_cookie_token(headers: &HeaderMap) -> Option<&str> {
    for val in headers.get_all(header::COOKIE) {
        let Ok(raw) = val.to_str() else { continue };
        for part in raw.split(';') {
            let trimmed = part.trim();
            if let Some(rest) = trimmed.strip_prefix(COOKIE_NAME) {
                if let Some(token) = rest.strip_prefix('=') {
                    return Some(token.trim());
                }
            }
        }
    }
    None
}

pub(super) fn valid_token_from_request<'a>(
    expected: &'a Option<String>,
    headers: &HeaderMap,
    query: &AuthQuery,
) -> Option<&'a str> {
    let expected = expected.as_deref()?;

    if let Some(q_token) = query.token.as_deref() {
        if tokens_match(expected, q_token) {
            return Some(expected);
        }
    }
    if let Some(c_token) = extract_cookie_token(headers) {
        if tokens_match(expected, c_token) {
            return Some(expected);
        }
    }
    None
}

pub(super) fn tokens_match(expected: &str, provided: &str) -> bool {
    let a = expected.as_bytes();
    let b = provided.as_bytes();
    let mut diff = a.len() ^ b.len();
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= (x ^ y) as usize;
    }
    diff == 0
}

pub(super) fn is_authorized(
    expected: &Option<String>,
    headers: &HeaderMap,
    query: &AuthQuery,
) -> bool {
    let Some(expected) = expected.as_deref() else {
        return true;
    };

    if let Some(auth_val) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(bearer) = auth_val
            .strip_prefix("Bearer ")
            .or_else(|| auth_val.strip_prefix("bearer "))
        {
            return tokens_match(expected, bearer.trim());
        }
    }

    if let Some(q_token) = query.token.as_deref() {
        if tokens_match(expected, q_token) {
            return true;
        }
    }

    if let Some(c_token) = extract_cookie_token(headers) {
        if tokens_match(expected, c_token) {
            return true;
        }
    }

    false
}

pub(super) fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "ok": false, "error": "token inválido o faltante" })),
    )
        .into_response()
}
