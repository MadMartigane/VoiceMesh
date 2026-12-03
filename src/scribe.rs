//! WebSocket client for ElevenLabs Scribe v3 Live (realtime speech to text).
//!
//! Protocol, checked against the ElevenLabs documentation on 2026-12-03
//! (see `DECISIONS.md`): the browser opens
//! `wss://api.elevenlabs.io/v1/speech-to-text/realtime` with a single-use token in
//! the `token` query parameter, sends `input_audio_chunk` JSON messages and
//! receives `session_started`, `partial_transcript` and `committed_transcript`.

use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;
use web_sys::{CloseEvent, MessageEvent, WebSocket};

use crate::mic::SAMPLE_RATE;

/// Base of the realtime transcription endpoint.
const ENDPOINT: &str = "wss://api.elevenlabs.io/v1/speech-to-text/realtime";

/// Seconds of silence after which the server commits the segment (VAD).
/// The documented range is 0.192 to 3.0; 0.3 is the grace period of the brief.
const VAD_SILENCE_SECS: &str = "0.3";

/// 10 ms of 16-bit silence at 16 kHz, sent with a commit that has no audio left.
const COMMIT_SILENCE: [u8; 320] = [0; 320];

/// WebSocket `readyState` value of an open connection.
const READY_STATE_OPEN: u16 = 1;

/// Percent-encodes everything except unreserved URL characters.
fn percent_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// Who decides the end of a segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitStrategy {
    /// Scribe's server VAD commits after `VAD_SILENCE_SECS` of silence
    /// (milestone 1, and the fallback of milestone 2).
    Vad,
    /// The page commits (`commit: true`) when the local turn-taking (VAD + Smart
    /// Turn) decides that the turn is over.
    Manual,
}

/// Builds the connection URL: the chosen realtime `model_id`, 16 kHz PCM, French
/// hint, the commit strategy, single-use `token`.
pub fn connection_url(token: &str, model_id: &str, strategy: CommitStrategy) -> String {
    let commit = match strategy {
        CommitStrategy::Vad => {
            format!("commit_strategy=vad&vad_silence_threshold_secs={VAD_SILENCE_SECS}")
        }
        CommitStrategy::Manual => "commit_strategy=manual".to_owned(),
    };
    format!(
        "{ENDPOINT}?model_id={}&audio_format=pcm_{SAMPLE_RATE}&language_code=fr&{commit}&token={}",
        percent_encode(model_id),
        percent_encode(token)
    )
}

#[derive(Serialize)]
struct InputAudioChunk<'a> {
    message_type: &'static str,
    audio_base_64: &'a str,
    commit: bool,
    sample_rate: u32,
}

/// The `input_audio_chunk` message for a PCM buffer. `commit: true` closes the
/// current segment: the server answers with its `committed_transcript`.
pub fn chunk_message(pcm: &[u8], commit: bool) -> String {
    let audio = STANDARD.encode(pcm);
    serde_json::to_string(&InputAudioChunk {
        message_type: "input_audio_chunk",
        audio_base_64: &audio,
        commit,
        sample_rate: SAMPLE_RATE,
    })
    .expect("a struct of strings, a bool and a number always serializes")
}

/// What the page needs to know about the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScribeEvent {
    /// The WebSocket is open; the session is not ready yet.
    Opened,
    /// `session_started`: audio can be sent.
    Started { session_id: String },
    /// `partial_transcript`: the in-progress segment, which later partials replace.
    Partial { text: String },
    /// `committed_transcript`: the stable text of a finished segment.
    Committed { text: String },
    /// An error message from the server (`auth_error`, `rate_limited`, ...); the
    /// server closes the connection afterwards.
    ServerError { kind: String, message: String },
    /// The WebSocket closed.
    Closed { code: u16, reason: String },
    /// The WebSocket reported an error.
    SocketError,
}

#[derive(Deserialize)]
struct RawMessage {
    message_type: String,
    session_id: Option<String>,
    text: Option<String>,
    error: Option<String>,
}

/// Parses a text frame from the server. Frames the page does not use (for
/// example `committed_transcript_with_timestamps`) give `None`.
pub fn parse_server_message(raw: &str) -> Option<ScribeEvent> {
    let message: RawMessage = serde_json::from_str(raw).ok()?;
    match message.message_type.as_str() {
        "session_started" => Some(ScribeEvent::Started {
            session_id: message.session_id.unwrap_or_default(),
        }),
        "partial_transcript" => Some(ScribeEvent::Partial {
            text: message.text.unwrap_or_default(),
        }),
        "committed_transcript" => Some(ScribeEvent::Committed {
            text: message.text.unwrap_or_default(),
        }),
        kind => message.error.map(|error| ScribeEvent::ServerError {
            kind: kind.to_owned(),
            message: error,
        }),
    }
}

/// An open Scribe WebSocket and the closures that feed its events.
pub struct ScribeSession {
    socket: WebSocket,
    _on_open: Closure<dyn FnMut()>,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_error: Closure<dyn FnMut()>,
    _on_close: Closure<dyn FnMut(CloseEvent)>,
}

impl ScribeSession {
    /// Opens the WebSocket with the single-use `token` and reports every event to `on_event`.
    pub fn connect(
        token: &str,
        model_id: &str,
        strategy: CommitStrategy,
        on_event: impl Fn(ScribeEvent) + 'static,
    ) -> Result<Self, String> {
        let socket = WebSocket::new(&connection_url(token, model_id, strategy))
            .map_err(|_| "impossible d'ouvrir la connexion WebSocket".to_owned())?;
        let on_event = Rc::new(on_event);

        let handler = Rc::clone(&on_event);
        let on_open = Closure::<dyn FnMut()>::new(move || handler(ScribeEvent::Opened));

        let handler = Rc::clone(&on_event);
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            let raw = event.data().as_string();
            match raw.as_deref().and_then(parse_server_message) {
                Some(event) => handler(event),
                // Frames the page does not use are ignored; debug builds leave a trace.
                None if cfg!(debug_assertions) => web_sys::console::debug_2(
                    &"scribe : trame ignorée".into(),
                    &raw.unwrap_or_else(|| "(non textuelle)".to_owned()).into(),
                ),
                None => {}
            }
        });

        let handler = Rc::clone(&on_event);
        let on_error = Closure::<dyn FnMut()>::new(move || handler(ScribeEvent::SocketError));

        let handler = on_event;
        let on_close = Closure::<dyn FnMut(CloseEvent)>::new(move |event: CloseEvent| {
            handler(ScribeEvent::Closed {
                code: event.code(),
                reason: event.reason(),
            });
        });

        socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        socket.set_onerror(Some(on_error.as_ref().unchecked_ref()));
        socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));

        Ok(Self {
            socket,
            _on_open: on_open,
            _on_message: on_message,
            _on_error: on_error,
            _on_close: on_close,
        })
    }

    /// Sends a PCM buffer. Returns false when the socket is not open or the send failed.
    pub fn send_audio(&self, pcm: &[u8]) -> bool {
        self.send(pcm, false)
    }

    /// Sends the last PCM of the segment with `commit: true`. An empty `pcm` is
    /// replaced by 10 ms of silence, so that the message always carries audio.
    pub fn send_commit(&self, pcm: &[u8]) -> bool {
        if pcm.is_empty() {
            self.send(&COMMIT_SILENCE, true)
        } else {
            self.send(pcm, true)
        }
    }

    fn send(&self, pcm: &[u8], commit: bool) -> bool {
        self.socket.ready_state() == READY_STATE_OPEN
            && self
                .socket
                .send_with_str(&chunk_message(pcm, commit))
                .is_ok()
    }

    /// Closes the connection. No further event is reported.
    pub fn close(&self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onerror(None);
        self.socket.set_onclose(None);
        let _ = self.socket.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_carries_model_format_vad_and_token() {
        let url = connection_url("sutkn_abc", "scribe_v3_live", CommitStrategy::Vad);
        assert!(url.starts_with("wss://api.elevenlabs.io/v1/speech-to-text/realtime?"));
        assert!(url.contains("model_id=scribe_v3_live"));
        assert!(url.contains("audio_format=pcm_16000"));
        assert!(url.contains("commit_strategy=vad"));
        assert!(url.contains("vad_silence_threshold_secs=0.3"));
        assert!(url.ends_with("&token=sutkn_abc"));
    }

    #[test]
    fn token_is_percent_encoded() {
        assert!(
            connection_url("a b&c", "scribe_v3_live", CommitStrategy::Vad)
                .ends_with("&token=a%20b%26c")
        );
    }

    #[test]
    fn url_carries_the_selected_model_and_manual_commit() {
        let url = connection_url("t", "scribe_v2_realtime", CommitStrategy::Manual);
        assert!(url.contains("model_id=scribe_v2_realtime&"));
        assert!(url.contains("commit_strategy=manual&"));
        assert!(!url.contains("vad_silence_threshold_secs"));
        assert!(!url.contains("scribe_v3_live"));
    }

    #[test]
    fn commit_message_sets_the_flag() {
        let message: serde_json::Value =
            serde_json::from_str(&chunk_message(&[0, 0], true)).expect("valid JSON");
        assert_eq!(message["commit"], true);
        assert_eq!(COMMIT_SILENCE.len(), 320);
    }

    #[test]
    fn chunk_message_has_the_documented_fields() {
        let message: serde_json::Value =
            serde_json::from_str(&chunk_message(&[1, 2, 3, 4], false)).expect("valid JSON");
        assert_eq!(message["message_type"], "input_audio_chunk");
        assert_eq!(message["audio_base_64"], "AQIDBA==");
        assert_eq!(message["commit"], false);
        assert_eq!(message["sample_rate"], 16_000);
    }

    #[test]
    fn parses_the_three_documented_events() {
        assert_eq!(
            parse_server_message(
                r#"{"message_type":"session_started","session_id":"sess_1","config":{"sample_rate":16000}}"#
            ),
            Some(ScribeEvent::Started {
                session_id: "sess_1".into()
            })
        );
        assert_eq!(
            parse_server_message(r#"{"message_type":"partial_transcript","text":"bon"}"#),
            Some(ScribeEvent::Partial { text: "bon".into() })
        );
        assert_eq!(
            parse_server_message(r#"{"message_type":"committed_transcript","text":"Bonjour."}"#),
            Some(ScribeEvent::Committed {
                text: "Bonjour.".into()
            })
        );
    }

    #[test]
    fn parses_errors_and_ignores_the_rest() {
        assert_eq!(
            parse_server_message(r#"{"message_type":"rate_limited","error":"slow down"}"#),
            Some(ScribeEvent::ServerError {
                kind: "rate_limited".into(),
                message: "slow down".into()
            })
        );
        assert_eq!(
            parse_server_message(r#"{"message_type":"committed_transcript_with_timestamps"}"#),
            None
        );
        assert_eq!(parse_server_message("not json"), None);
    }
}
