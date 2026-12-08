//! Integration test for the STT pass-through route: a fake Scribe WebSocket
//! server replaces the ElevenLabs upstream via `SCRIBE_UPSTREAM_URL`.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

const TEXT: &str = r#"{"message_type":"input_audio_chunk","audio_base_64":"AAAA"}"#;
const REPLY: &str = r#"{"type":"partial_transcript","text":"bonjour"}"#;

/// Fake Scribe: echoes each text frame prefixed, then answers a fixed frame.
async fn fake_scribe() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let ws = tokio_tungstenite::accept_async(stream).await;
            if let Ok(ws) = ws {
                let (mut tx, mut rx) = ws.split();
                tokio::spawn(async move {
                    while let Some(Ok(msg)) = rx.next().await {
                        match msg {
                            Message::Text(t) => {
                                let _ = tx.send(Message::Text(format!("echo:{t}").into())).await;
                                let _ = tx.send(Message::Text(REPLY.into())).await;
                            }
                            Message::Close(_) => break,
                            _ => {}
                        }
                    }
                });
            }
        }
    });
    format!("ws://{addr}")
}

async fn ws_connect(
    url: &str,
) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>> {
    match tokio_tungstenite::connect_async(url).await {
        Ok((ws, _)) => ws,
        Err(e) => panic!("client connect to {url} failed: {e}"),
    }
}

#[tokio::test]
async fn stt_relays_frames_and_close() {
    let upstream = fake_scribe().await;
    let app = voicemesh_server::stt::router_with_upstream(upstream, "test-key");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let mut client = ws_connect(&format!(
        "ws://{addr}/stt?model_id=scribe_v1&language_code=fr"
    ))
    .await;

    // Text frame relayed upstream (echoed back with prefix) and fixed reply back.
    client.send(Message::Text(TEXT.into())).await.unwrap();
    let got = timeout(Duration::from_secs(5), client.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(got, Message::Text(format!("echo:{TEXT}").into()));
    let got = timeout(Duration::from_secs(5), client.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(got, Message::Text(REPLY.into()));

    // Closing the client closes the upstream: no more frames afterwards.
    client.send(Message::Close(None)).await.unwrap();
    let closed = timeout(Duration::from_secs(5), async {
        loop {
            match client.next().await {
                Some(Ok(Message::Close(_))) => return true,
                None => return true, // stream ended: upstream closed
                Some(_) => continue,
            }
        }
    })
    .await
    .expect("client should see close");
    assert!(closed);
}
