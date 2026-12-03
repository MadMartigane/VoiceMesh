//! Streaming HTTP for the LLM (server-sent events) and the TTS (WAV): `fetch`
//! with an `AbortController`, and the body read chunk by chunk.

use std::fmt;

use js_sys::{Object, Reflect, Uint8Array};
use leptos::prelude::window;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AbortController, AbortSignal, FormData, Headers, ReadableStreamDefaultReader, RequestInit,
    Response,
};

/// Why a streamed request failed. Never carries a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// The request was cancelled (Stop, barge-in, timeout).
    Aborted,
    /// The request did not reach the server (offline, refused, CORS).
    Network(String),
    /// The server answered with an error status, and the start of its body.
    Http { status: u16, body: String },
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Aborted => write!(f, "requête annulée"),
            Self::Network(detail) => {
                write!(f, "réseau ou CORS : {detail}")
            }
            Self::Http { status, body } if body.is_empty() => write!(f, "erreur HTTP {status}"),
            Self::Http { status, body } => write!(f, "erreur HTTP {status} : {body}"),
        }
    }
}

/// The body of a request.
pub enum Body {
    Json(String),
    Form(FormData),
}

/// Cancels the requests that share its signal.
pub struct Abort(AbortController);

impl Abort {
    pub fn new() -> Option<Self> {
        AbortController::new().ok().map(Self)
    }

    pub fn signal(&self) -> AbortSignal {
        self.0.signal()
    }

    pub fn abort(&self) {
        self.0.abort();
    }
}

fn describe(error: &JsValue) -> String {
    if let Some(text) = error.as_string() {
        return text;
    }
    Reflect::get(error, &"message".into())
        .ok()
        .and_then(|value| value.as_string())
        .unwrap_or_else(|| "erreur inconnue".to_owned())
}

fn is_abort(error: &JsValue, signal: &AbortSignal) -> bool {
    signal.aborted()
        || Reflect::get(error, &"name".into())
            .ok()
            .and_then(|value| value.as_string())
            .is_some_and(|name| name == "AbortError")
}

/// Keeps the start of an error body, on one line.
fn excerpt(body: &str) -> String {
    const MAX: usize = 200;
    let line: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MAX {
        line
    } else {
        let head: String = line.chars().take(MAX).collect();
        format!("{head}…")
    }
}

/// POSTs `body` to `url` and hands every chunk of the answer to `on_chunk`,
/// until the body ends, `on_chunk` returns false, or `signal` is aborted.
pub async fn post_stream(
    url: &str,
    headers: &[(&str, &str)],
    body: Body,
    signal: &AbortSignal,
    mut on_chunk: impl FnMut(&[u8]) -> bool,
) -> Result<(), FetchError> {
    let fail = |error: JsValue| {
        if is_abort(&error, signal) {
            FetchError::Aborted
        } else {
            FetchError::Network(describe(&error))
        }
    };
    let init = RequestInit::new();
    init.set_method("POST");
    init.set_signal(Some(signal));
    let header_map = Headers::new().map_err(fail)?;
    for (name, value) in headers {
        header_map.append(name, value).map_err(fail)?;
    }
    match &body {
        Body::Json(json) => {
            header_map
                .append("Content-Type", "application/json")
                .map_err(fail)?;
            init.set_body(&JsValue::from_str(json));
        }
        // The browser sets the multipart boundary itself.
        Body::Form(form) => init.set_body(form),
    }
    init.set_headers(&header_map);

    let response: Response = JsFuture::from(window().fetch_with_str_and_init(url, &init))
        .await
        .map_err(fail)?
        .dyn_into()
        .map_err(|_| FetchError::Network("réponse inattendue".to_owned()))?;
    if !response.ok() {
        let text = match response.text() {
            Ok(promise) => JsFuture::from(promise)
                .await
                .ok()
                .and_then(|value| value.as_string())
                .unwrap_or_default(),
            Err(_) => String::new(),
        };
        return Err(FetchError::Http {
            status: response.status(),
            body: excerpt(&text),
        });
    }
    let Some(stream) = response.body() else {
        return Ok(());
    };
    let reader: ReadableStreamDefaultReader = stream
        .get_reader()
        .dyn_into()
        .map_err(|_| FetchError::Network("flux illisible".to_owned()))?;
    loop {
        let result: Object = JsFuture::from(reader.read())
            .await
            .map_err(fail)?
            .unchecked_into();
        let done = Reflect::get(&result, &"done".into())
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(true);
        if done {
            return Ok(());
        }
        if let Ok(value) = Reflect::get(&result, &"value".into())
            && let Ok(bytes) = value.dyn_into::<Uint8Array>()
            && !on_chunk(&bytes.to_vec())
        {
            let _ = reader.cancel();
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpts_are_short_and_on_one_line() {
        assert_eq!(excerpt("a\n  b\tc"), "a b c");
        let long = "x".repeat(500);
        assert_eq!(excerpt(&long).chars().count(), 201);
    }

    #[test]
    fn errors_read_well() {
        assert_eq!(
            FetchError::Http {
                status: 401,
                body: String::new()
            }
            .to_string(),
            "erreur HTTP 401"
        );
        assert!(FetchError::Network("x".into()).to_string().contains("CORS"));
    }
}
