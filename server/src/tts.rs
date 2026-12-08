//! TTS pass-through route (ElevenLabs): pure HTTP relay, no parsing, no business logic.
//!
//! Every request under `/tts` is forwarded verbatim to
//! `https://api.elevenlabs.io/v1/<suffix>?<query>` with the `xi-api-key` header set
//! server-side. The upstream response (status, content-type/content-length, bytes) is
//! streamed back unchanged; upstream errors are relayed as received.

use std::sync::OnceLock;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::any;

const DEFAULT_UPSTREAM: &str = "https://api.elevenlabs.io";
/// Environment variable overriding the upstream base URL (tests, self-hosting).
pub const UPSTREAM_URL_ENV: &str = "ELEVENLABS_UPSTREAM_URL";

/// Shared reqwest client (connection pooling across requests).
fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(reqwest::Client::new)
}

fn upstream_base() -> String {
    std::env::var(UPSTREAM_URL_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_UPSTREAM.to_string())
}

/// Router mounting the pass-through handlers under `/tts`.
pub fn router() -> Router {
    router_with_upstream(upstream_base(), api_key())
}

/// Same router, with an explicit upstream base URL and key (fake-provider tests).
pub fn router_with_upstream(base: impl Into<String>, api_key: impl Into<String>) -> Router {
    let state = (base.into(), api_key.into());
    Router::new()
        .route("/tts", any(handle))
        .route("/tts/{*path}", any(handle))
        .with_state(state)
}

async fn handle(
    State((base, api_key)): State<(String, String)>,
    uri: Uri,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let path_suffix = uri.path().trim_start_matches("/tts");
    let target = format!(
        "{}{}{}",
        base.trim_end_matches('/'),
        path_suffix,
        uri.query().map(|q| format!("?{q}")).unwrap_or_default(),
    );

    let bytes = match axum::body::to_bytes(body, usize::MAX).await {
        Ok(bytes) => bytes,
        Err(err) => {
            return (
                StatusCode::BAD_GATEWAY,
                format!("failed to read request body: {err}"),
            )
                .into_response();
        }
    };

    let mut upstream = client()
        .request(parts.method, &target)
        .header("xi-api-key", api_key);
    if let Some(content_type) = parts.headers.get(axum::http::header::CONTENT_TYPE) {
        upstream = upstream.header(axum::http::header::CONTENT_TYPE, content_type);
    }
    let upstream = match upstream.body(bytes.to_vec()).send().await {
        Ok(response) => response,
        Err(err) => {
            return (
                StatusCode::BAD_GATEWAY,
                format!("upstream request failed: {err}"),
            )
                .into_response();
        }
    };

    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut response = Response::builder().status(status);
    for header_name in [
        axum::http::header::CONTENT_TYPE,
        axum::http::header::CONTENT_LENGTH,
    ] {
        if let Some(value) = upstream.headers().get(&header_name)
            && let (Ok(name), Ok(value)) = (
                HeaderName::from_bytes(header_name.as_str().as_bytes()),
                HeaderValue::from_bytes(value.as_bytes()),
            )
        {
            response = response.header(name, value);
        }
    }

    response
        .body(Body::from_stream(upstream.bytes_stream()))
        .unwrap_or_else(|err| (StatusCode::BAD_GATEWAY, err.to_string()).into_response())
}

/// API key read from the configuration; empty string when absent (upstream rejects).
fn api_key() -> String {
    crate::config::load().elevenlabs_api_key.unwrap_or_default()
}
