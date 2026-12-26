mod auth;

use auth::{
    build_set_cookie_header, check_browser_origin, is_authorized, limit_failed_auth, tokens_match,
    unauthorized, url_encode_component, valid_token_from_request, AuthRateLimit,
};
use std::time::Duration;

use axum::{
    body::Bytes,
    extract::{
        ws::{Message as WsMessage, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{header, HeaderMap, StatusCode},
    middleware,
    response::{Html, IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::json;

use crate::genres::{GenreError, GenreStore, TrackEntry};
use crate::protocol::{extract_video_id, validate_and_normalize_cmd};
use crate::upstream::{SendCmdError, UpstreamHandle};

const INDEX_HTML: &str = include_str!("../assets/index.html");
const STYLE_CSS: &str = include_str!("../assets/style.css");
const APP_JS: &str = include_str!("../assets/app.js");
const SERVICE_WORKER: &str = include_str!("../assets/sw.js");
const OFFLINE_HTML: &str = include_str!("../assets/offline.html");
const MANIFEST_JSON: &str = include_str!("../assets/manifest.webmanifest");
const ICON_SVG: &str = include_str!("../assets/icon.svg");

#[derive(Clone)]
pub struct AppState {
    pub upstream: UpstreamHandle,
    pub token: Option<String>,
    pub genres: GenreStore,
}

#[derive(Debug, Default, Deserialize)]
pub struct AuthQuery {
    token: Option<String>,
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route(
            "/style.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    STYLE_CSS,
                )
            }),
        )
        .route(
            "/app.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    APP_JS,
                )
            }),
        )
        .route(
            "/sw.js",
            get(|| async {
                (
                    [
                        (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
                        (header::CACHE_CONTROL, "no-cache"),
                    ],
                    SERVICE_WORKER,
                )
            }),
        )
        .route(
            "/offline.html",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                    OFFLINE_HTML,
                )
            }),
        )
        .route("/manifest.webmanifest", get(serve_manifest))
        .route("/icon.svg", get(serve_icon))
        .route("/ws", get(ws_handler))
        .route("/api/state", get(get_state))
        .route("/api/cmd", post(post_cmd))
        .route("/api/toggle", post(post_toggle))
        .route("/api/next", post(post_next))
        .route("/api/prev", post(post_prev))
        .route("/api/restart", post(post_restart))
        .route("/api/volume-up", post(post_volume_up))
        .route("/api/volume-down", post(post_volume_down))
        .route("/api/genres", get(get_genres).post(post_create_genre))
        .route("/api/genres/{id}", delete(delete_genre))
        .route("/api/genres/{id}/tracks", post(post_add_genre_track))
        .route(
            "/api/genres/{id}/tracks/{track_id}",
            delete(delete_genre_track),
        )
        .route("/api/randomize", post(post_randomize))
        .layer(middleware::from_fn(check_browser_origin))
        .layer(middleware::from_fn_with_state(
            AuthRateLimit::default(),
            limit_failed_auth,
        ))
        .with_state(state)
}

async fn serve_index(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
) -> Response {
    let matched = valid_token_from_request(&state.token, &headers, &query);
    let body = if let Some(tok) = matched {
        let encoded = url_encode_component(tok);
        let replacement = format!(r#"href="/manifest.webmanifest?token={encoded}""#);
        INDEX_HTML.replace(r#"href="/manifest.webmanifest""#, &replacement)
    } else {
        INDEX_HTML.to_owned()
    };

    let mut resp = (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        Html(body),
    )
        .into_response();
    if let Some(tok) = matched {
        if let Some(cookie) = build_set_cookie_header(tok) {
            resp.headers_mut().append(header::SET_COOKIE, cookie);
        }
    }
    resp
}

async fn serve_manifest(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
) -> Response {
    let matched = valid_token_from_request(&state.token, &headers, &query);
    let (cache_control, body) = if let Some(tok) = matched {
        let start_url = format!("/?token={}", url_encode_component(tok));
        let Ok(mut val) = serde_json::from_str::<serde_json::Value>(MANIFEST_JSON) else {
            return (
                [
                    (
                        header::CONTENT_TYPE,
                        "application/manifest+json; charset=utf-8",
                    ),
                    (header::CACHE_CONTROL, "no-store"),
                ],
                MANIFEST_JSON.to_owned(),
            )
                .into_response();
        };
        val["start_url"] = json!(start_url);
        let rendered =
            serde_json::to_string_pretty(&val).unwrap_or_else(|_| MANIFEST_JSON.to_owned());
        ("no-store", rendered)
    } else {
        ("no-store", MANIFEST_JSON.to_owned())
    };

    (
        [
            (
                header::CONTENT_TYPE,
                "application/manifest+json; charset=utf-8",
            ),
            (header::CACHE_CONTROL, cache_control),
        ],
        body,
    )
        .into_response()
}

async fn serve_icon() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        ICON_SVG,
    )
}

async fn get_state(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return unauthorized();
    }
    let mut resp = (StatusCode::OK, Json(state.upstream.current())).into_response();
    if let (Some(expected), Some(q_token)) = (state.token.as_deref(), query.token.as_deref()) {
        if tokens_match(expected, q_token) {
            if let Some(cookie) = build_set_cookie_header(expected) {
                resp.headers_mut().append(header::SET_COOKIE, cookie);
            }
        }
    }
    resp
}

fn send_normalized_response(state: &AppState, normalized: String) -> Response {
    match state.upstream.send_cmd(normalized) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))).into_response(),
        Err(SendCmdError::Disconnected) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": "Aeri no está conectado" })),
        )
            .into_response(),
        Err(SendCmdError::Busy) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": "cola de comandos ocupada" })),
        )
            .into_response(),
    }
}

async fn post_cmd(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
    body: Bytes,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return unauthorized();
    }
    let Ok(raw) = std::str::from_utf8(&body) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "body no es UTF-8 válido" })),
        )
            .into_response();
    };
    let Some(normalized) = validate_and_normalize_cmd(raw) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "comando inválido" })),
        )
            .into_response();
    };
    send_normalized_response(&state, normalized)
}

async fn quick_cmd(
    state: AppState,
    headers: HeaderMap,
    query: AuthQuery,
    cmd_json: &'static str,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return unauthorized();
    }
    send_normalized_response(&state, cmd_json.to_owned())
}

async fn post_toggle(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
) -> Response {
    quick_cmd(state, headers, query, r#"{"cmd":"toggle"}"#).await
}

async fn post_next(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
) -> Response {
    quick_cmd(state, headers, query, r#"{"cmd":"next"}"#).await
}

async fn post_prev(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
) -> Response {
    quick_cmd(state, headers, query, r#"{"cmd":"prev"}"#).await
}

async fn post_restart(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
) -> Response {
    quick_cmd(state, headers, query, r#"{"cmd":"seek","value":0}"#).await
}

async fn post_volume_up(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
) -> Response {
    quick_cmd(state, headers, query, r#"{"cmd":"volume_up"}"#).await
}

async fn post_volume_down(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
) -> Response {
    quick_cmd(state, headers, query, r#"{"cmd":"volume_down"}"#).await
}

#[derive(Debug, Deserialize)]
struct CreateGenreBody {
    name: String,
    #[serde(default)]
    color: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AddTrackBody {
    #[serde(default)]
    current: bool,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    cover_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RandomizeBody {
    #[serde(default)]
    genre_id: Option<String>,
}

async fn get_genres(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return unauthorized();
    }
    (StatusCode::OK, Json(state.genres.summary())).into_response()
}

fn genre_error_response(error: GenreError, invalid_status: StatusCode) -> Response {
    let (status, message) = match error {
        GenreError::Invalid(message) => (invalid_status, message),
        GenreError::Persistence(error) => {
            eprintln!("No se pudieron guardar los géneros: {error}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "No se pudieron guardar los géneros",
            )
        }
    };
    (status, Json(json!({ "ok": false, "error": message }))).into_response()
}

async fn post_create_genre(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
    body: Bytes,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return unauthorized();
    }
    let Ok(payload) = serde_json::from_slice::<CreateGenreBody>(&body) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "JSON inválido" })),
        )
            .into_response();
    };
    match state
        .genres
        .create_genre(&payload.name, payload.color.as_deref())
    {
        Ok(genre) => (StatusCode::OK, Json(json!({ "ok": true, "genre": genre }))).into_response(),
        Err(error) => genre_error_response(error, StatusCode::BAD_REQUEST),
    }
}

async fn delete_genre(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
    Path(id): Path<String>,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return unauthorized();
    }
    match state.genres.delete_genre(&id) {
        Ok(true) => (StatusCode::OK, Json(json!({ "ok": true }))).into_response(),
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "género no encontrado" })),
        )
            .into_response(),
        Err(error) => genre_error_response(error, StatusCode::NOT_FOUND),
    }
}

async fn post_add_genre_track(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
    Path(genre_id): Path<String>,
    body: Bytes,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return unauthorized();
    }
    let Ok(payload) = serde_json::from_slice::<AddTrackBody>(&body) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "JSON inválido" })),
        )
            .into_response();
    };

    let track = if payload.current || payload.id.is_none() {
        let cur = state.upstream.current();
        let Some(snap) = cur.state else {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "ok": false, "error": "Aeri no está reproduciendo nada" })),
            )
                .into_response();
        };
        let Some(id) = snap.id.filter(|s| !s.is_empty()) else {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": "No hay una canción activa" })),
            )
                .into_response();
        };
        TrackEntry {
            id,
            title: if snap.title.is_empty() {
                "Sin título".into()
            } else {
                snap.title
            },
            artist: snap.artist,
            cover_url: snap.cover_url,
        }
    } else {
        let raw_id = payload.id.unwrap_or_default();
        let Some(id) = extract_video_id(&raw_id) else {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": "ID o enlace de YouTube inválido" })),
            )
                .into_response();
        };
        TrackEntry {
            id: id.clone(),
            title: payload.title.filter(|s| !s.trim().is_empty()).unwrap_or(id),
            artist: payload.artist.unwrap_or_default(),
            cover_url: payload.cover_url,
        }
    };

    match state.genres.add_track(&genre_id, track.clone()) {
        Ok(added) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "added": added, "track": track })),
        )
            .into_response(),
        Err(error) => genre_error_response(error, StatusCode::NOT_FOUND),
    }
}

async fn delete_genre_track(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
    Path((genre_id, track_id)): Path<(String, String)>,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return unauthorized();
    }
    match state.genres.remove_track(&genre_id, &track_id) {
        Ok(_) => (StatusCode::OK, Json(json!({ "ok": true }))).into_response(),
        Err(error) => genre_error_response(error, StatusCode::NOT_FOUND),
    }
}

async fn clear_after_and_jump(
    upstream: &UpstreamHandle,
    sub: &mut tokio::sync::watch::Receiver<crate::protocol::BridgeEvent>,
    target_id: &str,
) {
    // Remove all trailing songs behind target_id in descending index order BEFORE jumping,
    // so when Aeri runs start_current() on target_id, queue.at_end() is true and Aeri
    // immediately triggers top_up() -> ask_radio(target_id) for the NEW genre.
    const MAX_ROUNDS: usize = 10;
    for _ in 0..MAX_ROUNDS {
        let (target_idx, to_remove) = {
            let cur = sub.borrow();
            if !cur.connected {
                return;
            }
            let Some(snap) = &cur.state else {
                return;
            };
            let Some(target) = snap.up_next.iter().find(|q| q.id == target_id) else {
                return;
            };
            let mut trailing: Vec<(usize, String)> = snap
                .up_next
                .iter()
                .filter(|q| q.index > target.index)
                .map(|q| (q.index, q.id.clone()))
                .collect();
            trailing.sort_by_key(|a| std::cmp::Reverse(a.0));
            (target.index, trailing)
        };

        if to_remove.is_empty() {
            let jump = json!({ "cmd": "jump", "value": target_idx, "id": target_id }).to_string();
            let _ = upstream.send_cmd_async(jump).await;
            return;
        }

        let prev_len = to_remove.len();
        let prev_last = to_remove[0].clone();
        for (idx, id) in to_remove {
            let rm = json!({ "cmd": "remove", "value": idx, "id": id }).to_string();
            if upstream.send_cmd_async(rm).await.is_err() {
                return;
            }
        }

        // Wait for Aeri to publish the updated queue snapshot before checking for more trailing songs.
        let deadline = tokio::time::Instant::now() + Duration::from_millis(1200);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            if tokio::time::timeout(remaining, sub.changed())
                .await
                .is_err()
            {
                break;
            }
            let cur = sub.borrow();
            if !cur.connected {
                return;
            }
            let Some(snap) = &cur.state else { continue };
            let Some(target) = snap.up_next.iter().find(|q| q.id == target_id) else {
                return;
            };
            let trailing_count = snap
                .up_next
                .iter()
                .filter(|q| q.index > target.index)
                .count();
            let last_still_there = snap
                .up_next
                .iter()
                .any(|q| q.index == prev_last.0 && q.id == prev_last.1);
            if trailing_count == 0 || trailing_count < prev_len || !last_still_there {
                break;
            }
        }
    }

    // Fallback jump even if the original queue was enormous (>500 songs).
    let target_idx = {
        let cur = sub.borrow();
        cur.state
            .as_ref()
            .and_then(|s| s.up_next.iter().find(|q| q.id == target_id))
            .map(|q| q.index)
    };
    if let Some(idx) = target_idx {
        let jump = json!({ "cmd": "jump", "value": idx, "id": target_id }).to_string();
        let _ = upstream.send_cmd_async(jump).await;
    }
}

async fn enqueue_and_jump(upstream: UpstreamHandle, target_id: String) {
    // If already queued in up_next, clear everything behind it and jump right away.
    let already_queued = upstream
        .current()
        .state
        .is_some_and(|s| s.up_next.iter().any(|q| q.id == target_id));

    if already_queued {
        tokio::spawn(async move {
            let mut sub = upstream.subscribe();
            clear_after_and_jump(&upstream, &mut sub, &target_id).await;
        });
        return;
    }

    let enqueue_cmd = json!({ "cmd": "enqueue", "value": target_id, "next": true }).to_string();
    if upstream.send_cmd(enqueue_cmd).is_err() {
        return;
    }

    // Watch up_next for up to 8 seconds until Aeri finishes resolving the video ID,
    // then clear all old trailing songs and jump so Aeri triggers a fresh radio.
    let mut sub = upstream.subscribe();
    let target = target_id.clone();
    tokio::spawn(async move {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return;
            }
            let found = {
                let cur = sub.borrow();
                if !cur.connected {
                    return;
                }
                if let Some(snap) = &cur.state {
                    if snap.id.as_deref() == Some(target.as_str()) {
                        return;
                    }
                    snap.up_next.iter().any(|q| q.id == target)
                } else {
                    false
                }
            };
            if found {
                clear_after_and_jump(&upstream, &mut sub, &target).await;
                return;
            }
            if tokio::time::timeout(remaining, sub.changed())
                .await
                .is_err()
            {
                return;
            }
        }
    });
}

async fn post_randomize(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
    body: Bytes,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return unauthorized();
    }
    if !state.upstream.is_connected() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": "Aeri no está conectado" })),
        )
            .into_response();
    }

    let req: RandomizeBody = if body.is_empty() {
        RandomizeBody::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(b) => b,
            Err(_) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "error": "JSON inválido" })),
                )
                    .into_response();
            }
        }
    };

    let cur_snap = state.upstream.current().state;
    let current_id = cur_snap.as_ref().and_then(|s| s.id.clone());
    let repeat_all_warning = cur_snap
        .as_ref()
        .is_some_and(|s| s.repeat == crate::protocol::RepeatMode::All);

    let picked = match state
        .genres
        .pick_random(req.genre_id.as_deref(), current_id.as_deref())
    {
        Ok(p) => p,
        Err(msg) => {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "ok": false, "error": msg })),
            )
                .into_response();
        }
    };

    enqueue_and_jump(state.upstream.clone(), picked.track.id.clone()).await;

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "genre_id": picked.genre_id,
            "genre_name": picked.genre_name,
            "color": picked.color,
            "track": picked.track,
            "repeat_all_warning": repeat_all_warning,
        })),
    )
        .into_response()
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthQuery>,
) -> Response {
    if !is_authorized(&state.token, &headers, &query) {
        return unauthorized();
    }
    ws.max_message_size(8192)
        .on_upgrade(move |socket| handle_client_socket(socket, state.upstream))
}

async fn handle_client_socket(mut socket: WebSocket, upstream: UpstreamHandle) {
    let mut state_rx = upstream.subscribe();
    let initial = state_rx.borrow_and_update().to_json();
    if socket.send(WsMessage::Text(initial.into())).await.is_err() {
        return;
    }

    let mut ping_interval = tokio::time::interval(Duration::from_secs(20));
    ping_interval.tick().await;

    loop {
        tokio::select! {
            changed = state_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                let json = state_rx.borrow_and_update().to_json();
                if socket.send(WsMessage::Text(json.into())).await.is_err() {
                    return;
                }
            }
            msg = socket.recv() => {
                match msg {
                    Some(Ok(WsMessage::Text(text))) => {
                        if let Some(normalized) = validate_and_normalize_cmd(text.as_str()) {
                            let _ = upstream.send_cmd(normalized);
                        }
                    }
                    Some(Ok(WsMessage::Close(_))) | None => return,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => return,
                }
            }
            _ = ping_interval.tick() => {
                if socket.send(WsMessage::Ping(Vec::new().into())).await.is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use serde_json::Value;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::mpsc;
    use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
    use tokio_tungstenite::tungstenite::Message as TMessage;

    use super::auth::same_origin_or_absent;
    use crate::upstream::spawn_upstream;
    use std::net::SocketAddr;
    use std::time::Instant;

    #[test]
    fn browser_origin_must_match_host() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "music.example:8765".parse().unwrap());
        assert!(same_origin_or_absent(&headers));
        headers.insert(
            header::ORIGIN,
            "https://music.example:8765".parse().unwrap(),
        );
        assert!(same_origin_or_absent(&headers));
        for origin in [
            "https://evil.example:8765",
            "null",
            "https://music.example:8765/path",
        ] {
            headers.insert(header::ORIGIN, origin.parse().unwrap());
            assert!(!same_origin_or_absent(&headers), "{origin}");
        }
    }

    #[test]
    fn failed_auth_is_limited_per_peer_and_expires() {
        let limiter = AuthRateLimit::default();
        let ip = "192.0.2.1".parse().unwrap();
        let other = "192.0.2.2".parse().unwrap();
        let now = Instant::now();
        for _ in 0..10 {
            assert!(limiter.update(ip, true, now));
        }
        assert!(!limiter.update(ip, false, now));
        assert!(limiter.update(other, false, now));
        assert!(limiter.update(ip, false, now + Duration::from_secs(60)));
    }

    #[allow(clippy::result_large_err)]
    fn reject_origin(req: &Request, resp: Response) -> Result<Response, ErrorResponse> {
        if req.headers().contains_key(header::ORIGIN) {
            return Err(axum::http::Response::builder()
                .status(StatusCode::FORBIDDEN)
                .body(Some("browser origins are not allowed".into()))
                .unwrap());
        }
        Ok(resp)
    }

    async fn spawn_mock_ytm() -> (String, mpsc::Receiver<String>, mpsc::Sender<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (rx_cmd_tx, rx_cmd_rx) = mpsc::channel::<String>(32);
        let (push_snap_tx, mut push_snap_rx) = mpsc::channel::<String>(16);

        tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let ws = tokio_tungstenite::accept_hdr_async(stream, reject_origin)
                .await
                .expect("upstream handshake should not send Origin header");
            let (mut write, mut read) = ws.split();

            let initial = r#"{"id":"dQw4w9WgXcQ","index":0,"title":"Track 1","artist":"Artist 1","album":"Album","cover_url":"https://example.com/1.jpg","playing":true,"liked":false,"disliked":false,"repeat":"off","shuffle":false,"volume":0.6,"position":15,"duration":200,"up_next":[{"index":1,"id":"abc12345678","title":"Track 2","artist":"Artist 2","cover_url":null,"duration":180}]}"#;
            let _ = write.send(TMessage::text(initial)).await;

            loop {
                tokio::select! {
                    msg = read.next() => {
                        match msg {
                            Some(Ok(TMessage::Text(text))) => {
                                let _ = rx_cmd_tx.send(text.to_string()).await;
                            }
                            Some(Ok(TMessage::Ping(p))) => {
                                let _ = write.send(TMessage::Pong(p)).await;
                            }
                            Some(Ok(TMessage::Close(_))) | None | Some(Err(_)) => break,
                            Some(Ok(_)) => {}
                        }
                    }
                    snap = push_snap_rx.recv() => {
                        let Some(s) = snap else { break; };
                        let _ = write.send(TMessage::text(s)).await;
                    }
                }
            }
        });

        (format!("ws://{addr}"), rx_cmd_rx, push_snap_tx)
    }

    async fn http_request(addr: std::net::SocketAddr, req: &str) -> (String, String) {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.unwrap();
        let text = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        (head.to_owned(), body.to_owned())
    }

    #[tokio::test]
    async fn end_to_end_bridge_auth_ws_and_rest() {
        let (upstream_url, mut cmd_rx, push_snap_tx) = spawn_mock_ytm().await;
        let upstream = spawn_upstream(upstream_url);

        // Wait until bridge connects and receives initial snapshot.
        let mut sub = upstream.subscribe();
        tokio::time::timeout(Duration::from_secs(3), async {
            while sub.borrow().state.is_none() {
                sub.changed().await.unwrap();
            }
        })
        .await
        .expect("bridge should connect to mock ytm-rs");

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let tmp_genres =
            std::env::temp_dir().join(format!("aeri-remote-srv-test-{}.json", std::process::id()));
        let genres = GenreStore::load_at(tmp_genres.clone(), None);
        let app = router(AppState {
            upstream: upstream.clone(),
            token: Some("secret123".into()),
            genres: genres.clone(),
        });
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        });

        // 1. Unauthorized REST and WS must return 401.
        let (head, _) = http_request(
            addr,
            "GET /api/state HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 401"), "{head}");

        let ws_unauth = tokio_tungstenite::connect_async(format!("ws://{addr}/ws?token=wrong"))
            .await
            .expect_err("wrong token must be rejected");
        assert!(ws_unauth.to_string().contains("401"), "{ws_unauth}");

        let (head, _) = http_request(
            addr,
            "POST /api/toggle HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nCookie: aeri_token=secret123\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 403"), "{head}");
        let (head, _) = http_request(
            addr,
            "GET /ws?token=secret123 HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 403"), "{head}");

        // 2. Authorized GET /api/state returns connected snapshot.
        let (head, body) = http_request(
            addr,
            "GET /api/state?token=secret123 HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["connected"], true);
        assert_eq!(v["state"]["title"], "Track 1");

        // 2b. Cookie persistence and dynamic manifest start_url for iOS Home Screen PWA.
        let (head, body) = http_request(
            addr,
            "GET /?token=secret123 HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(
            head.to_ascii_lowercase()
                .contains("set-cookie: aeri_token=secret123"),
            "expected Set-Cookie header: {head}"
        );
        assert!(
            body.contains(r#"href="/manifest.webmanifest?token=secret123""#),
            "expected manifest link with token"
        );

        let (head, body) = http_request(
            addr,
            "GET /manifest.webmanifest?token=secret123 HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let manifest_auth: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(manifest_auth["start_url"], "/?token=secret123");

        let (head, body) = http_request(
            addr,
            "GET /manifest.webmanifest HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let manifest_pub: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(manifest_pub["start_url"], "/");

        // Authorized via Cookie header alone (no query param, no Bearer header).
        let (head, body) = http_request(
            addr,
            "GET /api/state HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: aeri_token=secret123\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["connected"], true);

        // 3. Authorized WS receives initial snapshot, live update, and forwards commands.
        let (mut ws, _) =
            tokio_tungstenite::connect_async(format!("ws://{addr}/ws?token=secret123"))
                .await
                .unwrap();

        let msg = ws.next().await.unwrap().unwrap();
        let TMessage::Text(first) = msg else {
            panic!("expected text frame")
        };
        let v: Value = serde_json::from_str(first.as_str()).unwrap();
        assert_eq!(v["connected"], true);
        assert_eq!(v["state"]["artist"], "Artist 1");

        // Send restart -> normalized to seek: 0
        ws.send(TMessage::text(r#"{"cmd":"restart"}"#))
            .await
            .unwrap();
        let got = tokio::time::timeout(Duration::from_secs(2), cmd_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&got).unwrap(),
            json!({ "cmd": "seek", "value": 0 })
        );

        // Send enqueue with full YouTube Music URL -> normalized to 11-char ID
        ws.send(TMessage::text(
            r#"{"cmd":"enqueue","value":"https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RD","next":true}"#,
        ))
        .await
        .unwrap();
        let got = tokio::time::timeout(Duration::from_secs(2), cmd_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&got).unwrap(),
            json!({ "cmd": "enqueue", "value": "dQw4w9WgXcQ", "next": true })
        );

        // Push updated snapshot from mock ytm-rs and verify phone WS receives it.
        push_snap_tx
            .send(r#"{"id":"new12345678","index":1,"title":"Track 2","artist":"Artist 2","playing":false,"volume":0.5,"position":0,"duration":180,"repeat":"one","shuffle":true,"liked":true,"disliked":false,"up_next":[]}"#.into())
            .await
            .unwrap();
        let msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let TMessage::Text(updated) = msg else {
            panic!("expected updated text frame")
        };
        let v: Value = serde_json::from_str(updated.as_str()).unwrap();
        assert_eq!(v["state"]["title"], "Track 2");
        assert_eq!(v["state"]["repeat"], "one");

        // 4. REST shortcut POST /api/toggle & invalid POST /api/cmd.
        let (head, _) = http_request(
            addr,
            "POST /api/toggle HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer secret123\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let got = tokio::time::timeout(Duration::from_secs(2), cmd_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&got).unwrap(),
            json!({ "cmd": "toggle" })
        );

        let bad_body = r#"{"cmd":"invalid_cmd"}"#;
        let (head, _) = http_request(
            addr,
            &format!(
                "POST /api/cmd?token=secret123 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{bad_body}",
                bad_body.len()
            ),
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 400"), "{head}");

        // 4b. Genre tagging + smart randomize (enqueue -> wait for up_next -> jump).
        let add_body = r#"{"current":true}"#;
        let (head, body) = http_request(
            addr,
            &format!(
                "POST /api/genres/rock-chileno/tracks?token=secret123 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{add_body}",
                add_body.len()
            ),
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head} {body}");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["track"]["id"], "new12345678");

        let add_other = r#"{"id":"alt12345678","title":"Rock Alt","artist":"Los Tres"}"#;
        let (head, body) = http_request(
            addr,
            &format!(
                "POST /api/genres/rock-chileno/tracks?token=secret123 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{add_other}",
                add_other.len()
            ),
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head} {body}");

        let rand_body = r#"{"genre_id":"rock-chileno"}"#;
        let (head, body) = http_request(
            addr,
            &format!(
                "POST /api/randomize?token=secret123 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{rand_body}",
                rand_body.len()
            ),
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head} {body}");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["genre_id"], "rock-chileno");
        assert_eq!(v["track"]["id"], "alt12345678");
        let got = tokio::time::timeout(Duration::from_secs(2), cmd_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&got).unwrap(),
            json!({ "cmd": "enqueue", "value": "alt12345678", "next": true })
        );

        // Simulate Aeri finishing lookup and placing the new song at index 2 BEFORE old songs 3 & 4.
        push_snap_tx
            .send(r#"{"id":"new12345678","index":1,"title":"Track 2","artist":"Artist 2","playing":true,"volume":0.5,"position":0,"duration":180,"repeat":"off","shuffle":false,"liked":false,"disliked":false,"up_next":[{"index":2,"id":"alt12345678","title":"Rock Alt","artist":"Los Tres","cover_url":null,"duration":180},{"index":3,"id":"old11111111","title":"Old 1","artist":"DnB","cover_url":null,"duration":180},{"index":4,"id":"old22222222","title":"Old 2","artist":"DnB","cover_url":null,"duration":180}]}"#.into())
            .await
            .unwrap();

        let rm1 = tokio::time::timeout(Duration::from_secs(2), cmd_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&rm1).unwrap(),
            json!({ "cmd": "remove", "value": 4, "id": "old22222222" })
        );
        let rm2 = tokio::time::timeout(Duration::from_secs(2), cmd_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&rm2).unwrap(),
            json!({ "cmd": "remove", "value": 3, "id": "old11111111" })
        );

        // Simulate Aeri publishing the cleared queue snapshot (only alt12345678 left behind current).
        push_snap_tx
            .send(r#"{"id":"new12345678","index":1,"title":"Track 2","artist":"Artist 2","playing":true,"volume":0.5,"position":0,"duration":180,"repeat":"off","shuffle":false,"liked":false,"disliked":false,"up_next":[{"index":2,"id":"alt12345678","title":"Rock Alt","artist":"Los Tres","cover_url":null,"duration":180}]}"#.into())
            .await
            .unwrap();

        let got_jump = tokio::time::timeout(Duration::from_secs(2), cmd_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&got_jump).unwrap(),
            json!({ "cmd": "jump", "value": 2, "id": "alt12345678" })
        );

        // 5. Disconnect propagation -> WS sees connected: false and REST returns 503.
        drop(push_snap_tx);
        let msg = loop {
            let m = tokio::time::timeout(Duration::from_secs(2), ws.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let TMessage::Text(txt) = m else { continue };
            let parsed: Value = serde_json::from_str(txt.as_str()).unwrap();
            if parsed["connected"] == false {
                break parsed;
            }
        };
        assert_eq!(msg["connected"], false);
        assert!(msg["state"].is_null());

        let (head, _) = http_request(
            addr,
            "POST /api/toggle?token=secret123 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 503"), "{head}");

        for _ in 0..8 {
            let (head, _) = http_request(
                addr,
                "GET /api/state?token=wrong HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            )
            .await;
            assert!(head.starts_with("HTTP/1.1 401"), "{head}");
        }
        let (head, _) = http_request(
            addr,
            "GET /api/state?token=secret123 HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 429"), "{head}");

        let _ = ws.close(None).await;
        server_task.abort();
        let _ = std::fs::remove_file(tmp_genres);
    }
}
