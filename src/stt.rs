//! The speech-to-text connectors behind one interface.
//!
//! The page opens an [`SttSession`] for the selected `SttProvider` and model,
//! streams 16 kHz mono 16-bit PCM chunks, ends segments, and receives
//! provider-neutral [`SttEvent`]s. One connector today: ElevenLabs Scribe
//! (`scribe.rs`, its token from `elevenlabs.rs`).

use crate::config::SttProvider;
use crate::elevenlabs;
use crate::scribe::ScribeSession;

/// Who decides the end of a segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitStrategy {
    /// The provider's server VAD ends the segment (milestone 1, and the
    /// fallback of milestone 2).
    Vad,
    /// The page ends the segment when the local turn-taking (VAD + Smart Turn)
    /// decides that the turn is over.
    Manual,
}

/// What the page needs to know about the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SttEvent {
    /// The connection is open; the session is not ready yet.
    Opened,
    /// The provider accepted the session: audio can be sent.
    Started { session_id: String },
    /// The in-progress segment, which later partials replace.
    Partial { text: String },
    /// The stable text of a finished segment.
    Committed { text: String },
    /// An error message from the provider; it closes the connection afterwards.
    ServerError { kind: String, message: String },
    /// The connection closed.
    Closed { code: u16, reason: String },
    /// The connection reported an error.
    SocketError,
}

/// An open transcription session of one connector.
pub enum SttSession {
    ElevenLabs(ScribeSession),
}

impl SttSession {
    /// Opens a session for `provider` and `model_id` and reports every event to `on_event`.
    pub async fn open(
        provider: SttProvider,
        api_key: &str,
        model_id: &str,
        strategy: CommitStrategy,
        on_event: impl Fn(SttEvent) + 'static,
    ) -> Result<Self, String> {
        match provider {
            SttProvider::ElevenLabs => {
                let token = elevenlabs::fetch_single_use_token(api_key)
                    .await
                    .map_err(|error| error.to_string())?;
                ScribeSession::connect(&token, model_id, strategy, on_event).map(Self::ElevenLabs)
            }
        }
    }

    /// Sends a chunk of PCM audio; `false` when the connection is not open.
    pub fn send_audio(&self, pcm: &[u8]) -> bool {
        match self {
            Self::ElevenLabs(session) => session.send_audio(pcm),
        }
    }

    /// Ends the current segment with the audio not sent yet; `false` when the connection is not open.
    pub fn finish_segment(&self, pcm: &[u8]) -> bool {
        match self {
            Self::ElevenLabs(session) => session.finish_segment(pcm),
        }
    }

    /// Closes the session.
    pub fn close(&self) {
        match self {
            Self::ElevenLabs(session) => session.close(),
        }
    }
}
