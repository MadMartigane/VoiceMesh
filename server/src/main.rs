//! VoiceMesh local pass-through backend: the only component allowed to talk to
//! the outside world. Pure relay, no business logic.

use voicemesh_server::{config, llm_anthropic, llm_openai, stt, tts};

#[tokio::main]
async fn main() {
    let port = config::port();
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("failed to bind 127.0.0.1");
    let missing = config::load().missing_keys();
    if !missing.is_empty() {
        println!("warning: missing provider keys: {}", missing.join(", "));
    }
    let app = stt::router()
        .merge(tts::router())
        .merge(llm_openai::router())
        .merge(llm_anthropic::router())
        .route(
            "/health",
            axum::routing::get(|| async {
                axum::Json(serde_json::json!({
                    "status": "ok",
                    "missing_keys": config::load().missing_keys(),
                }))
            }),
        );
    println!("voicemesh-server listening on 127.0.0.1:{port}");
    axum::serve(listener, app).await.unwrap();
}
