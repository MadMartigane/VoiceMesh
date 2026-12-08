//! OpenAI pass-through route: relays chat-completions calls verbatim to
//! `https://api.openai.com/v1/...` with the server-side `Authorization: Bearer`
//! header. No parsing: request bytes go out as received, response bytes
//! (JSON or SSE) stream back in order, upstream errors are relayed verbatim.

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::post;

/// Upstream base, overridable for tests via `OPENAI_UPSTREAM_URL`.
fn upstream_base() -> String {
    std::env::var("OPENAI_UPSTREAM_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "https://api.openai.com/v1".to_string())
}

/// Mount the pass-through routes under `/llm/openai` (bare and sub-paths).
pub fn router() -> Router {
    let key = crate::config::load().openai_api_key.unwrap_or_default();
    router_with_upstream(upstream_base(), key)
}

/// Same router, with an explicit upstream base URL and key (fake-provider tests).
pub fn router_with_upstream(base: impl Into<String>, api_key: impl Into<String>) -> Router {
    Router::new()
        .route("/llm/openai", post(relay))
        .route("/llm/openai/{*path}", post(relay))
        .with_state((base.into(), api_key.into()))
}

/// Build the upstream URL: base + path suffix after `/llm/openai` + query.
fn upstream_url(base: &str, uri: &Uri) -> String {
    let prefix = "/llm/openai";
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
            "missing OPENAI_API_KEY".to_string(),
        )
            .into_response();
    }

    let url = upstream_url(&base, &uri);
    // Client credentials are never relayed: the Authorization header comes
    // from the server configuration only.
    let mut upstream = reqwest::Client::new().post(&url);

    // Content-type verbatim; Authorization never relayed from the client.
    if let Some(v) = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|ct| ct.to_str().ok())
    {
        upstream = upstream.header(reqwest::header::CONTENT_TYPE, v);
    }
    upstream = upstream.header(reqwest::header::AUTHORIZATION, format!("Bearer {key}"));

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
