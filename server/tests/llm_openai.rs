//! Integration test for the OpenAI pass-through route: a fake OpenAI server
//! records the request and streams SSE chunks.

use axum::Router;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use tokio::net::TcpListener;

const SSE_BODY: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"bon\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"jour\"}}]}\n\n\
data: [DONE]\n\n";

/// Fake OpenAI: records path, Authorization header and body; streams SSE in
/// three chunks. A body of `error` makes it answer 401 with its own body.
async fn fake_openai() -> String {
    async fn handle(req: Request) -> Response {
        let (parts, body) = req.into_parts();
        let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        if bytes.as_ref() == b"error" {
            return (StatusCode::UNAUTHORIZED, "bad-key".to_string()).into_response();
        }
        let auth = parts
            .headers
            .get("authorization")
            .map(|v| v.to_str().unwrap().to_string());
        assert_eq!(auth.as_deref(), Some("Bearer test-key"));
        assert_eq!(parts.uri.path(), "/v1/chat/completions");
        assert_eq!(bytes.as_ref(), br#"{"model":"gpt-x","stream":true}"#);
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

async fn serve(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn openai_relays_request_and_sse_in_order() {
    let app = voicemesh_server::llm_openai::router_with_upstream(fake_openai().await, "test-key");
    let addr = serve(app).await;

    let client = reqwest::Client::new();
    let response = client
        .post(format!("{addr}/llm/openai/chat/completions"))
        .header("content-type", "application/json")
        .header("authorization", "Bearer browser-key-never-relayed")
        .body(r#"{"model":"gpt-x","stream":true}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "text/event-stream"
    );
    // The SSE stream is relayed byte-for-byte, chunks in order.
    let body = response.bytes().await.unwrap();
    assert_eq!(body.as_ref(), SSE_BODY.as_bytes());
}

#[tokio::test]
async fn openai_relays_upstream_error_verbatim() {
    let app = voicemesh_server::llm_openai::router_with_upstream(fake_openai().await, "test-key");
    let addr = serve(app).await;

    let client = reqwest::Client::new();
    let response = client
        .post(format!("{addr}/llm/openai/chat/completions"))
        .header("content-type", "application/json")
        .body("error")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    assert_eq!(response.text().await.unwrap(), "bad-key");
}
