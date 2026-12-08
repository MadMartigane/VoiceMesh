//! Anthropic pass-through route: relays messages calls verbatim to
//! `https://api.anthropic.com/v1/...` with the server-side `x-api-key` and
//! `anthropic-version` headers. No parsing: request bytes go out as received,
//! response bytes (JSON or SSE) stream back in order, upstream errors are
//! relayed verbatim.

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::post;

const DEFAULT_UPSTREAM: &str = "https://api.anthropic.com/v1";
/// Environment variable overriding the upstream base URL (tests, fake provider).
const UPSTREAM_URL_ENV: &str = "ANTHROPIC_UPSTREAM_URL";
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Upstream base, overridable for tests via `ANTHROPIC_UPSTREAM_URL`.
fn upstream_base() -> String {
    std::env::var(UPSTREAM_URL_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_UPSTREAM.to_string())
}

/// Mount the pass-through routes under `/llm/anthropic` (bare and sub-paths).
pub fn router() -> Router {
    let key = crate::config::load().anthropic_api_key.unwrap_or_default();
    router_with_upstream(upstream_base(), key)
}

/// Same router, with an explicit upstream base URL and key (fake-provider tests).
pub fn router_with_upstream(base: impl Into<String>, api_key: impl Into<String>) -> Router {
    Router::new()
        .route("/llm/anthropic", post(relay))
        .route("/llm/anthropic/{*path}", post(relay))
        .with_state((base.into(), api_key.into()))
}

/// Build the upstream URL: base + path suffix after `/llm/anthropic` + query.
fn upstream_url(base: &str, uri: &Uri) -> String {
    let prefix = "/llm/anthropic";
    let path = uri.path().strip_prefix(prefix).unwrap_or("");
    let mut url = format!("{}{}", base.trim_end_matches('/'), path);
    if let Some(q) = uri.query() {
        url.push('?');
        url.push_str(q);
    }
    url
}

async fn relay(
    State((base, key)): State<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
    request: Request,
) -> Response {
    if key.is_empty() {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            "missing ANTHROPIC_API_KEY".to_string(),
        )
            .into_response();
    }

    let url = upstream_url(&base, &uri);
    // Client credentials are never relayed: x-api-key and authorization come
    // from the server configuration only.
    let mut upstream = reqwest::Client::new()
        .post(&url)
        .header("x-api-key", key)
        .header("anthropic-version", ANTHROPIC_VERSION);
    if let Some(v) = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|ct| ct.to_str().ok())
    {
        upstream = upstream.header(reqwest::header::CONTENT_TYPE, v);
    }

    let (_, body) = request.into_parts();
    let bytes = match axum::body::to_bytes(body, usize::MAX).await {
        Ok(bytes) => bytes,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                format!("failed to read request body: {err}"),
            )
                .into_response();
        }
    };

    let response = match upstream.body(bytes).send().await {
        Ok(response) => response,
        Err(err) => {
            return (
                StatusCode::BAD_GATEWAY,
                format!("upstream request failed: {err}"),
            )
                .into_response();
        }
    };

    // Relay status verbatim; stream the body byte-for-byte in order.
    let status =
        StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut builder = Response::builder().status(status);
    for (name, value) in response.headers() {
        if name != reqwest::header::TRANSFER_ENCODING
            && let (Ok(hname), Ok(value)) = (
                axum::http::HeaderName::from_bytes(name.as_str().as_bytes()),
                axum::http::HeaderValue::from_bytes(value.as_bytes()),
            )
        {
            builder = builder.header(hname, value);
        }
    }

    let body = Body::from_stream(response.bytes_stream());
    builder.body(body).unwrap_or_else(|err| {
        (
            StatusCode::BAD_GATEWAY,
            format!("failed to build response: {err}"),
        )
            .into_response()
    })
}
