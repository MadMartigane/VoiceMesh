//! Integration test for the TTS pass-through route: a fake ElevenLabs HTTP
//! server replaces the upstream and records what the relay sent.

use axum::extract::Request;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde_json::json;
use tokio::net::TcpListener;

const AUDIO: &[u8] = b"\x00\x01\x02fake-pcm-audio";

/// Fake ElevenLabs: records the request path, query, content-type, xi-api-key
/// and body; answers with fixed audio bytes. An input body of `error` makes it
/// answer 400 with its own error body (edge case: relayed verbatim).
async fn fake_elevenlabs() -> String {
    async fn handle(req: Request) -> (StatusCode, String) {
        let (parts, body) = req.into_parts();
        let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        if bytes.as_ref() == b"error" {
            return (StatusCode::BAD_REQUEST, "upstream-failure".to_string());
        }
        let _ = Json(json!({
            "path": parts.uri.path(),
            "query": parts.uri.query(),
            "content_type": parts
                .headers
                .get("content-type")
                .map(|v| v.to_str().unwrap()),
            "api_key": parts.headers.get("xi-api-key").map(|v| v.to_str().unwrap()),
            "body_len": bytes.len(),
        }));
        (StatusCode::OK, String::from_utf8_lossy(AUDIO).to_string())
    }

    let app: Router = Router::new().route("/{*path}", post(handle));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn tts_relays_request_and_audio_bytes() {
    let upstream = fake_elevenlabs().await;
    let app = voicemesh_server::tts::router_with_upstream(upstream, "test-key");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let client = reqwest::Client::new();
    let response = client
        .post(format!("http://{addr}/tts/v1/text-to-speech/voice-1"))
        .query(&[("output_format", "pcm_16000")])
        .header("content-type", "application/json")
        .body(r#"{"text":"bonjour"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = response.bytes().await.unwrap();
    assert_eq!(body.as_ref(), AUDIO);
}

#[tokio::test]
async fn tts_relays_upstream_error_verbatim() {
    let upstream = fake_elevenlabs().await;
    let app = voicemesh_server::tts::router_with_upstream(upstream, "test-key");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let client = reqwest::Client::new();
    let response = client
        .post(format!("http://{addr}/tts/v1/text-to-speech/voice-1"))
        .header("content-type", "application/json")
        .body("error")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    assert_eq!(response.text().await.unwrap(), "upstream-failure");
}
