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

/// Silence sent to end a segment in a `vad` session: twice `VAD_SILENCE_SECS`,
/// in 100 ms chunks, so that the server's own VAD commits it.
const VAD_FLUSH_CHUNKS: usize = 6;
const VAD_FLUSH_CHUNK: [u8; 3_200] = [0; 3_200];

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

/// The messages that close the current segment, with the audio not sent yet.
///
/// - `manual`: that audio (or 10 ms of silence) with `commit: true`.
/// - `vad`: the documentation describes only the server's VAD commit; whether a
///   `commit: true` is accepted in a `vad` session is not documented, and it
///   cannot be tried without a key. So nothing carries `commit: true`: the audio
///   is followed by 0.6 s of silence, which the server's VAD (0.3 s) commits.
pub fn final_messages(strategy: CommitStrategy, pcm: &[u8]) -> Vec<String> {
    match strategy {
        CommitStrategy::Manual if pcm.is_empty() => vec![chunk_message(&COMMIT_SILENCE, true)],
        CommitStrategy::Manual => vec![chunk_message(pcm, true)],
        CommitStrategy::Vad => {
            let mut messages = Vec::with_capacity(VAD_FLUSH_CHUNKS + 1);
            if !pcm.is_empty() {
                messages.push(chunk_message(pcm, false));
            }
            messages.extend((0..VAD_FLUSH_CHUNKS).map(|_| chunk_message(&VAD_FLUSH_CHUNK, false)));
            messages
        }
    }
}

/// An open Scribe WebSocket and the closures that feed its events.
pub struct ScribeSession {
    socket: WebSocket,
    strategy: CommitStrategy,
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
            strategy,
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

    /// Ends the current segment with the audio not sent yet (see
    /// `final_messages`). Returns false when the socket is not open or a send failed.
    pub fn finish_segment(&self, pcm: &[u8]) -> bool {
        final_messages(self.strategy, pcm)
            .iter()
            .all(|message| self.send_text(message))
    }

    fn send(&self, pcm: &[u8], commit: bool) -> bool {
        self.send_text(&chunk_message(pcm, commit))
    }

    fn send_text(&self, message: &str) -> bool {
        self.socket.ready_state() == READY_STATE_OPEN && self.socket.send_with_str(message).is_ok()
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

    fn commits(messages: &[String]) -> Vec<bool> {
        messages
            .iter()
            .map(|message| {
                let value: serde_json::Value = serde_json::from_str(message).expect("valid JSON");
                value["commit"].as_bool().expect("a bool")
            })
            .collect()
    }

    fn audio_bytes(messages: &[String]) -> usize {
        messages
            .iter()
            .map(|message| {
                let value: serde_json::Value = serde_json::from_str(message).expect("valid JSON");
                let audio = value["audio_base_64"].as_str().expect("a string");
                STANDARD.decode(audio).expect("base64").len()
            })
            .sum()
    }

    #[test]
    fn a_manual_session_ends_with_one_commit() {
        assert_eq!(
            commits(&final_messages(CommitStrategy::Manual, &[1, 2])),
            [true]
        );
        let empty = final_messages(CommitStrategy::Manual, &[]);
        assert_eq!(commits(&empty), [true]);
        assert_eq!(audio_bytes(&empty), 320);
    }

    #[test]
    fn a_vad_session_never_sends_commit_but_enough_silence() {
        for pcm in [&[][..], &[1, 2, 3, 4][..]] {
            let messages = final_messages(CommitStrategy::Vad, pcm);
            assert!(commits(&messages).iter().all(|commit| !commit));
            let silence_ms = (audio_bytes(&messages) - pcm.len()) / 32;
            let threshold_ms: usize = 300; // VAD_SILENCE_SECS
            assert!(silence_ms >= 2 * threshold_ms, "{silence_ms} ms");
        }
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
