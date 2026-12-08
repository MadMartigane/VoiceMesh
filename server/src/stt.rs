//! STT pass-through route: relays a WebSocket between the browser and the
//! ElevenLabs Scribe realtime endpoint, verbatim, both directions.
//!
//! Upstream: `wss://api.elevenlabs.io/v1/speech-to-text/realtime`, authenticated
//! server-side with the `xi-api-key: <ELEVENLABS_API_KEY>` header. The query
//! string the client sent (model_id, audio_format, language_code, commit
//! strategy, ...) is forwarded verbatim; the front-end no longer needs a token.
//!
//! For tests, the upstream base URL is overridden with the `SCRIBE_UPSTREAM_URL`
//! environment variable (see `upstream_request`).

use axum::Router;
use axum::extract::ws::{CloseFrame, Message as AxMessage, WebSocket, WebSocketUpgrade};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

/// Default upstream Scribe endpoint (matches `src/scribe.rs` in the front-end).
const DEFAULT_UPSTREAM: &str = "wss://api.elevenlabs.io/v1/speech-to-text/realtime";

/// Environment variable overriding the upstream base URL (tests, fake provider).
const UPSTREAM_ENV: &str = "SCRIBE_UPSTREAM_URL";

/// Builds the upstream request: base URL (or `SCRIBE_UPSTREAM_URL`) plus the
/// client's query string forwarded verbatim, and the `xi-api-key` header from
/// the server configuration.
pub fn upstream_request(
    base: &str,
    query: &str,
    api_key: &str,
) -> Result<tokio_tungstenite::tungstenite::http::Request<()>, String> {
    let base = if base.is_empty() {
        std::env::var(UPSTREAM_ENV).unwrap_or_else(|_| DEFAULT_UPSTREAM.to_owned())
    } else {
        base.to_owned()
    };
    // Normalize: a base without a path (e.g. `ws://host`) still needs `/`.
    let has_path = base
        .strip_prefix("ws://")
        .or_else(|| base.strip_prefix("wss://"))
        .is_some_and(|rest| rest.contains('/'));
    let base = if has_path { base } else { format!("{base}/") };
    let url = match query {
        "" => base,
        q => format!("{base}?{q}"),
    };
    let mut request = url
        .into_client_request()
        .map_err(|e| format!("invalid upstream url: {e}"))?;
    request.headers_mut().insert(
        "xi-api-key",
        HeaderValue::from_str(api_key).map_err(|e| format!("invalid api key: {e}"))?,
    );
    Ok(request)
}

/// `GET /stt`: upgrade to WebSocket and start the relay.
async fn stt(
    axum::extract::State((base, api_key)): axum::extract::State<(String, String)>,
    ws: WebSocketUpgrade,
    uri: axum::http::Uri,
) -> Response {
    if api_key.is_empty() {
        return axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let query = uri.query().unwrap_or("").to_owned();
    ws.on_upgrade(move |socket| relay(socket, query, api_key, base))
}

/// Pipes every text/binary frame both ways, verbatim. Closing one side closes
/// the other; upstream error frames are relayed as received. No parsing.
async fn relay(client: WebSocket, query: String, api_key: String, base: String) {
    let request = match upstream_request(&base, &query, &api_key) {
        Ok(r) => r,
        Err(_) => return,
    };
    let (upstream, _response) = match tokio_tungstenite::connect_async(request).await {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("stt relay: upstream connect failed: {err}");
            return;
        }
    };
    let (mut up_tx, mut up_rx) = upstream.split();
    let (mut cl_tx, mut cl_rx) = client.split();

    // Client -> upstream.
    let to_upstream = async move {
        while let Some(Ok(msg)) = cl_rx.next().await {
            let msg = match msg {
                AxMessage::Text(t) => WsMessage::Text(t.as_str().into()),
                AxMessage::Binary(b) => WsMessage::Binary(b),
                AxMessage::Ping(p) => WsMessage::Ping(p),
                AxMessage::Pong(p) => WsMessage::Pong(p),
                AxMessage::Close(_) => {
                    let _ = up_tx.send(WsMessage::Close(None)).await;
                    break;
                }
            };
            if up_tx.send(msg).await.is_err() {
                break;
            }
        }
    };

    // Upstream -> client (any upstream frame, including errors, relayed as-is).
    let to_client = async move {
        while let Some(Ok(msg)) = up_rx.next().await {
            let msg = match msg {
                WsMessage::Text(t) => AxMessage::Text(t.as_str().into()),
                WsMessage::Binary(b) => AxMessage::Binary(b),
                WsMessage::Ping(p) => AxMessage::Ping(p),
                WsMessage::Pong(p) => AxMessage::Pong(p),
                WsMessage::Close(f) => {
                    let frame = f.map(|f| CloseFrame {
                        code: f.code.into(),
                        reason: f.reason.as_str().into(),
                    });
                    let _ = cl_tx.send(AxMessage::Close(frame)).await;
                    break;
                }
                WsMessage::Frame(_) => continue,
            };
            if cl_tx.send(msg).await.is_err() {
                break;
            }
        }
    };

    // When either direction finishes, the whole relay ends and both sockets drop.
    tokio::select! {
        _ = to_upstream => {},
        _ = to_client => {},
    }
}

/// Router mounted by `main` (task T3): upstream from `SCRIBE_UPSTREAM_URL`
/// (or the default), key from the server configuration.
pub fn router() -> Router {
    let base = std::env::var(UPSTREAM_ENV).unwrap_or_else(|_| DEFAULT_UPSTREAM.to_owned());
    let api_key = crate::config::load().elevenlabs_api_key.unwrap_or_default();
    router_with_upstream(base, api_key)
}

/// Same router, with an explicit upstream base URL and key (fake-provider tests).
pub fn router_with_upstream(base: impl Into<String>, api_key: impl Into<String>) -> Router {
    Router::new()
        .route("/stt", get(stt))
        .with_state((base.into(), api_key.into()))
}
