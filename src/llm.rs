//! Client of an OpenAI-compatible chat API: `POST {base_url}/chat/completions`
//! with `stream: true`, read as server-sent events. No provider and no model are
//! fixed in the code: both come from the engine selected in the page.

use serde::Serialize;
use serde_json::Value;

use crate::config::LlmEngine;
use crate::http::{self, Abort, Body, FetchError};

/// Used when the configuration sets no `llm.system_prompt`.
pub const DEFAULT_SYSTEM_PROMPT: &str = "Tu es un interlocuteur vocal. Réponds en français, \
     brièvement (une à trois phrases), sans Markdown, sans liste ni titre : ta réponse est lue \
     à voix haute.";

/// Who wrote a message of the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
}

/// One message of the conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

impl Message {
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: Role::Assistant,
            content: content.into(),
        }
    }
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<Message>,
    stream: bool,
}

/// The JSON body: the system prompt, then the whole session history in order.
pub fn request_body(model: &str, system_prompt: &str, history: &[Message]) -> String {
    let mut messages = Vec::with_capacity(history.len() + 1);
    messages.push(Message {
        role: Role::System,
        content: system_prompt.to_owned(),
    });
    messages.extend_from_slice(history);
    serde_json::to_string(&ChatRequest {
        model,
        messages,
        stream: true,
    })
    .expect("strings and a bool always serialize")
}

/// What the stream says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    /// A piece of the reply.
    Delta(String),
    /// The provider reported an error inside the stream.
    Error(String),
}

/// Reads server-sent events (`data: {…}` lines) from byte chunks, tolerating
/// lines and UTF-8 characters split across chunks. A server that ignores
/// `stream: true` and answers one JSON document is handled by [`SseParser::finish`].
#[derive(Default)]
pub struct SseParser {
    buffer: Vec<u8>,
    saw_event: bool,
    done: bool,
}

/// The text of a chunk (`choices[0].delta.content`) or of a whole answer
/// (`choices[0].message.content`), or the provider's error message.
fn parse_payload(payload: &str) -> Option<StreamEvent> {
    let value: Value = serde_json::from_str(payload).ok()?;
    if let Some(error) = value.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .map_or_else(|| error.to_string(), str::to_owned);
        return Some(StreamEvent::Error(message));
    }
    let choice = value.get("choices")?.get(0)?;
    let text = choice
        .get("delta")
        .and_then(|delta| delta.get("content"))
        .or_else(|| choice.get("message").and_then(|m| m.get("content")))
        .and_then(Value::as_str)?;
    (!text.is_empty()).then(|| StreamEvent::Delta(text.to_owned()))
}

impl SseParser {
    /// Feeds bytes; returns the events of the complete lines.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<StreamEvent> {
        self.buffer.extend_from_slice(bytes);
        let mut events = Vec::new();
        while let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim();
            let Some(payload) = line.strip_prefix("data:") else {
                continue;
            };
            self.saw_event = true;
            let payload = payload.trim();
            if payload == "[DONE]" {
                self.done = true;
                continue;
            }
            if !self.done
                && let Some(event) = parse_payload(payload)
            {
                events.push(event);
            }
        }
        events
    }

    /// Ends the stream: a non-streamed JSON answer, if that is what came.
    pub fn finish(&mut self) -> Vec<StreamEvent> {
        let rest = String::from_utf8_lossy(&self.buffer).trim().to_owned();
        self.buffer.clear();
        if self.saw_event || rest.is_empty() {
            return Vec::new();
        }
        parse_payload(&rest).into_iter().collect()
    }
}

/// Why no reply came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmError {
    Fetch(FetchError),
    Provider(String),
}

impl std::fmt::Display for LlmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fetch(error) => write!(f, "{error}"),
            Self::Provider(message) => write!(f, "le fournisseur a répondu : {message}"),
        }
    }
}

/// Streams the reply of `engine` to `history`; every piece goes to `on_delta`.
/// Returns the whole reply. `abort` cancels the request.
pub async fn complete(
    engine: &LlmEngine,
    system_prompt: &str,
    history: &[Message],
    abort: &Abort,
    mut on_delta: impl FnMut(&str),
) -> Result<String, LlmError> {
    let body = request_body(&engine.model, system_prompt, history);
    let authorization = engine.api_key.as_ref().map(|key| format!("Bearer {key}"));
    let mut headers = vec![("Accept", "text/event-stream")];
    if let Some(value) = authorization.as_deref() {
        headers.push(("Authorization", value));
    }
    let mut parser = SseParser::default();
    let mut reply = String::new();
    let mut provider_error = None;
    let mut handle = |events: Vec<StreamEvent>, reply: &mut String| {
        for event in events {
            match event {
                StreamEvent::Delta(text) => {
                    reply.push_str(&text);
                    on_delta(&text);
                }
                StreamEvent::Error(message) => provider_error = Some(message),
            }
        }
    };
    let streamed = http::post_stream(
        &engine.completions_url(),
        &headers,
        Body::Json(body),
        &abort.signal(),
        |bytes| {
            handle(parser.feed(bytes), &mut reply);
            true
        },
    )
    .await;
    streamed.map_err(LlmError::Fetch)?;
    handle(parser.finish(), &mut reply);
    match provider_error {
        Some(message) => Err(LlmError::Provider(message)),
        None => Ok(reply),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_has_the_model_the_system_prompt_and_the_history() {
        let history = [Message::user("Salut"), Message::assistant("Bonjour !")];
        let body: Value = serde_json::from_str(&request_body("m", "sys", &history)).expect("json");
        assert_eq!(body["model"], "m");
        assert_eq!(body["stream"], true);
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][0]["content"], "sys");
        assert_eq!(body["messages"][1]["role"], "user");
        assert_eq!(body["messages"][2]["role"], "assistant");
        assert_eq!(body["messages"][2]["content"], "Bonjour !");
    }

    #[test]
    fn parses_deltas_split_across_chunks() {
        let mut parser = SseParser::default();
        let stream = "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n\
                      data: {\"choices\":[{\"delta\":{\"content\":\"Bon\"}}]}\n\n\
                      data: {\"choices\":[{\"delta\":{\"content\":\"jour é\"}}]}\n\n\
                      : keep-alive\n\
                      data: [DONE]\n\n";
        let bytes = stream.as_bytes();
        let mut events = Vec::new();
        // Split everywhere, including inside the two bytes of "é".
        for chunk in bytes.chunks(7) {
            events.extend(parser.feed(chunk));
        }
        events.extend(parser.finish());
        assert_eq!(
            events,
            [
                StreamEvent::Delta("Bon".into()),
                StreamEvent::Delta("jour é".into())
            ]
        );
    }

    #[test]
    fn reads_a_non_streamed_answer() {
        let mut parser = SseParser::default();
        assert!(
            parser
                .feed(br#"{"choices":[{"message":{"role":"assistant","content":"Oui."}}]}"#)
                .is_empty()
        );
        assert_eq!(parser.finish(), [StreamEvent::Delta("Oui.".into())]);
    }

    #[test]
    fn reports_errors_in_the_stream() {
        let mut parser = SseParser::default();
        let events = parser.feed(b"data: {\"error\":{\"message\":\"model not found\"}}\n");
        assert_eq!(events, [StreamEvent::Error("model not found".into())]);
    }

    #[test]
    fn ignores_what_comes_after_done() {
        let mut parser = SseParser::default();
        let events = parser
            .feed(b"data: [DONE]\ndata: {\"choices\":[{\"delta\":{\"content\":\"late\"}}]}\n");
        assert!(events.is_empty());
    }
}
