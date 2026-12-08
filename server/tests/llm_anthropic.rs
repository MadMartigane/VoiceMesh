//! Integration test for the Anthropic pass-through route: a fake Anthropic
//! server records the request and streams SSE events.

use axum::Router;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use tokio::net::TcpListener;

const SSE_BODY: &str = "event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"delta\":{\"text\":\"salut\"}}\n\n\
event: message_stop\n\
data: {\"type\":\"message_stop\"}\n\n";

/// Fake Anthropic: records path, auth headers and body; streams SSE. A body of
/// `error` makes it answer 401 with its own body (relayed verbatim).
async fn fake_anthropic() -> String {
    async fn handle(req: Request) -> Response {
        let (parts, body) = req.into_parts();
        let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        if bytes.as_ref() == b"error" {
            return (StatusCode::UNAUTHORIZED, "bad-key".to_string()).into_response();
        }
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .map(|v| v.to_str().unwrap().to_string())
        };
        assert_eq!(header("x-api-key").as_deref(), Some("test-key"));
        assert_eq!(header("anthropic-version").as_deref(), Some("2023-06-01"));
        assert_eq!(parts.uri.path(), "/v1/messages");
        assert_eq!(bytes.as_ref(), br#"{"model":"claude-x","stream":true}"#);
        (
            [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
            SSE_BODY,
        )
            .into_response()
    }

    let app: Router = Router::new().route("/{*path}", post(handle));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}/v1")
}

#[tokio::test]
async fn anthropic_relays_request_and_sse_in_order() {
    let app =
        voicemesh_server::llm_anthropic::router_with_upstream(fake_anthropic().await, "test-key");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let client = reqwest::Client::new();
    let response = client
        .post(format!("http://{addr}/llm/anthropic/messages"))
        .header("content-type", "application/json")
        .header("x-api-key", "browser-key-never-relayed")
        .body(r#"{"model":"claude-x","stream":true}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "text/event-stream"
    );
    let body = response.bytes().await.unwrap();
    assert_eq!(body.as_ref(), SSE_BODY.as_bytes());
}

#[tokio::test]
async fn anthropic_relays_upstream_error_verbatim() {
    let app =
        voicemesh_server::llm_anthropic::router_with_upstream(fake_anthropic().await, "test-key");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let client = reqwest::Client::new();
    let response = client
        .post(format!("http://{addr}/llm/anthropic/messages"))
        .header("content-type", "application/json")
        .body("error")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    assert_eq!(response.text().await.unwrap(), "bad-key");
}
