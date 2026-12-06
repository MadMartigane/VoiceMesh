//! The REST side of the ElevenLabs connector, called from the browser with the
//! `xi-api-key` header (the API answers `access-control-allow-origin: *`):
//! the single-use token of the Scribe WebSocket (a browser cannot set headers
//! on a WebSocket), the discovery of the TTS models and voices, and the TTS
//! streaming request. The Scribe WebSocket itself stays in `scribe.rs`.

use std::fmt;

use gloo_net::http::{Request, RequestBuilder};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::{Catalog, Model, Voice};
use crate::scribe::percent_encode;

/// Endpoint of the single-use token for the realtime transcription.
pub const TOKEN_URL: &str = "https://api.elevenlabs.io/v1/single-use-token/realtime_scribe";

/// Header that carries the ElevenLabs API key.
pub const API_KEY_HEADER: &str = "xi-api-key";

const MODELS_URL: &str = "https://api.elevenlabs.io/v1/models";
const VOICES_URL: &str = "https://api.elevenlabs.io/v2/voices";
const API_BASE: &str = "https://api.elevenlabs.io";
const VOICES_PAGE_SIZE: u32 = 100;
const TTS_OUTPUT_FORMAT: &str = "pcm_24000";

/// Sample rate of the `pcm_24000` output format.
pub const TTS_SAMPLE_RATE: u32 = 24_000;

/// TTS models that `GET /v1/models` lists but that are not usable here: the
/// turbo models are listed as deprecated on
/// <https://elevenlabs.io/docs/overview/models>, and Eleven v4 / v4 Turbo are
/// documented there as available through Text to Dialogue only (checked
/// 2026-12-04).
const EXCLUDED_TTS_MODELS: [&str; 4] = [
    "eleven_turbo_v2",
    "eleven_turbo_v2_5",
    "eleven_v4",
    "eleven_v4_turbo",
];

/// Why an ElevenLabs call failed. Never carries the API key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// No key was entered.
    MissingKey,
    /// The request did not reach ElevenLabs (offline, blocked, CORS).
    Network(String),
    /// ElevenLabs answered with an error status.
    Http(u16),
    /// The answer is not the documented JSON.
    BadResponse,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingKey => write!(f, "Aucune clé API saisie."),
            Self::Network(detail) => write!(f, "Réseau : {detail}"),
            Self::Http(401) => write!(f, "Clé refusée par ElevenLabs (401)."),
            Self::Http(status) => write!(f, "ElevenLabs a répondu avec l'erreur {status}."),
            Self::BadResponse => write!(f, "Réponse inattendue d'ElevenLabs."),
        }
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    token: String,
}

/// Extracts the token from the JSON body of the token endpoint.
pub fn parse_token_response(body: &str) -> Result<String, ApiError> {
    serde_json::from_str::<TokenResponse>(body)
        .map(|response| response.token)
        .ok()
        .filter(|token| !token.is_empty())
        .ok_or(ApiError::BadResponse)
}

/// Shortens a token for display: the first characters, then an ellipsis.
pub fn truncate_token(token: &str) -> String {
    const VISIBLE: usize = 10;
    if token.chars().count() <= VISIBLE {
        return token.to_owned();
    }
    let head: String = token.chars().take(VISIBLE).collect();
    format!("{head}…")
}

/// Requests a token valid 15 minutes and consumed by its first use.
pub async fn fetch_single_use_token(api_key: &str) -> Result<String, ApiError> {
    parse_token_response(&send(Request::post(TOKEN_URL), api_key).await?)
}

#[derive(Deserialize)]
struct ModelEntry {
    model_id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    can_do_text_to_speech: bool,
    #[serde(default)]
    languages: Vec<ModelLanguage>,
}

#[derive(Deserialize)]
struct ModelLanguage {
    language_id: String,
}

/// Reads the answer of `GET /v1/models`: the TTS models that speak `language`
/// and are not in `EXCLUDED_TTS_MODELS`, in API order.
pub fn parse_models(body: &str, language: &str) -> Result<Vec<Model>, ApiError> {
    let entries: Vec<ModelEntry> = serde_json::from_str(body).map_err(|_| ApiError::BadResponse)?;
    Ok(entries
        .into_iter()
        .filter(|entry| entry.can_do_text_to_speech)
        .filter(|entry| !EXCLUDED_TTS_MODELS.contains(&entry.model_id.as_str()))
        .filter(|entry| {
            entry
                .languages
                .iter()
                .any(|spoken| spoken.language_id.eq_ignore_ascii_case(language))
        })
        .map(|entry| Model {
            label: entry
                .name
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .to_owned(),
            id: entry.model_id,
        })
        .collect())
}

#[derive(Deserialize)]
struct VoicesPage {
    voices: Vec<VoiceEntry>,
    #[serde(default)]
    has_more: bool,
    #[serde(default)]
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct VoiceEntry {
    voice_id: String,
    #[serde(default)]
    name: Option<String>,
    /// Values are not guaranteed to be strings.
    #[serde(default)]
    labels: Value,
    #[serde(default)]
    verified_languages: Option<Vec<VerifiedLanguage>>,
}

#[derive(Deserialize)]
struct VerifiedLanguage {
    language: String,
}

/// `"fr-FR"` → `"fr"`: trimmed, lowercase, the part before the first `-` or `_`.
fn normalise_language(language: &str) -> String {
    let lowered = language.trim().to_ascii_lowercase();
    lowered
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn voice_from_entry(entry: VoiceEntry) -> Voice {
    let mut languages: Vec<String> = Vec::new();
    for verified in entry.verified_languages.unwrap_or_default() {
        let language = normalise_language(&verified.language);
        if !language.is_empty() && !languages.contains(&language) {
            languages.push(language);
        }
    }
    let language = entry
        .labels
        .get("language")
        .and_then(Value::as_str)
        .map(normalise_language)
        .filter(|language| !language.is_empty())
        .or_else(|| languages.first().cloned())
        .unwrap_or_default();
    Voice {
        label: entry
            .name
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .to_owned(),
        id: entry.voice_id,
        language,
        languages,
    }
}

/// Reads one page of `GET /v2/voices`: its voices and the token of the next
/// page, when there is one.
pub fn parse_voices(body: &str) -> Result<(Vec<Voice>, Option<String>), ApiError> {
    let page: VoicesPage = serde_json::from_str(body).map_err(|_| ApiError::BadResponse)?;
    let next_token = page
        .next_page_token
        .filter(|token| page.has_more && !token.is_empty());
    let voices = page.voices.into_iter().map(voice_from_entry).collect();
    Ok((voices, next_token))
}

fn voices_url(page_token: Option<&str>) -> String {
    let base = format!("{VOICES_URL}?page_size={VOICES_PAGE_SIZE}");
    match page_token {
        Some(token) => format!("{base}&next_page_token={}", percent_encode(token)),
        None => base,
    }
}

/// URL of the streamed TTS request: headerless 24 kHz 16-bit mono PCM.
pub fn tts_stream_url(voice_id: &str) -> String {
    format!(
        "{API_BASE}/v1/text-to-speech/{}/stream?output_format={TTS_OUTPUT_FORMAT}",
        percent_encode(voice_id)
    )
}

/// JSON body of the streamed TTS request.
pub fn tts_body(text: &str, model_id: &str) -> String {
    json!({ "text": text, "model_id": model_id }).to_string()
}

/// Sends an authenticated request and returns the body of a successful answer.
async fn send(request: RequestBuilder, api_key: &str) -> Result<String, ApiError> {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err(ApiError::MissingKey);
    }
    let response = request
        .header(API_KEY_HEADER, api_key)
        .send()
        .await
        .map_err(|error| ApiError::Network(error.to_string()))?;
    if !response.ok() {
        return Err(ApiError::Http(response.status()));
    }
    response
        .text()
        .await
        .map_err(|error| ApiError::Network(error.to_string()))
}

/// Discovers the TTS models speaking `language` and every voice of the account
/// (all pages). The first error stops the discovery.
pub async fn fetch_catalog(api_key: &str, language: &str) -> Result<Catalog, ApiError> {
    let models = parse_models(&send(Request::get(MODELS_URL), api_key).await?, language)?;
    let mut voices = Vec::new();
    let mut page_token: Option<String> = None;
    loop {
        let body = send(Request::get(&voices_url(page_token.as_deref())), api_key).await?;
        let (page_voices, next_token) = parse_voices(&body)?;
        voices.extend(page_voices);
        match next_token {
            Some(token) => page_token = Some(token),
            None => break,
        }
    }
    Ok(Catalog { models, voices })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_token() {
        assert_eq!(
            parse_token_response(r#"{"token":"sutkn_1234567890"}"#),
            Ok("sutkn_1234567890".to_owned())
        );
    }

    #[test]
    fn rejects_malformed_or_empty_answers() {
        assert_eq!(parse_token_response("nope"), Err(ApiError::BadResponse));
        assert_eq!(parse_token_response("{}"), Err(ApiError::BadResponse));
        assert_eq!(
            parse_token_response(r#"{"token":""}"#),
            Err(ApiError::BadResponse)
        );
    }

    #[test]
    fn truncates_long_tokens_only() {
        assert_eq!(truncate_token("sutkn_1234567890abcdef"), "sutkn_1234…");
        assert_eq!(truncate_token("short"), "short");
    }

    #[test]
    fn errors_never_mention_a_key() {
        assert!(ApiError::Http(401).to_string().contains("401"));
    }

    #[test]
    fn keeps_the_french_tts_models_that_are_not_deprecated() {
        let body = r#"[
            {"model_id":"eleven_flash_v2_5","name":"Eleven Flash v2.5","can_do_text_to_speech":true,
             "languages":[{"language_id":"en"},{"language_id":"fr"}]},
            {"model_id":"eleven_multilingual_v2","can_do_text_to_speech":true,"languages":[{"language_id":"fr"}]},
            {"model_id":"eleven_turbo_v2_5","can_do_text_to_speech":true,"languages":[{"language_id":"fr"}]},
            {"model_id":"eleven_v4","can_do_text_to_speech":true,"languages":[{"language_id":"fr"}]},
            {"model_id":"eleven_multilingual_sts_v2","can_do_text_to_speech":false,"languages":[{"language_id":"fr"}]},
            {"model_id":"eleven_monolingual_v1","can_do_text_to_speech":true,"languages":[{"language_id":"en"}]},
            {"model_id":"eleven_x","can_do_text_to_speech":true}
        ]"#;
        let models = parse_models(body, "fr").unwrap();
        let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(ids, ["eleven_flash_v2_5", "eleven_multilingual_v2"]);
        assert_eq!(models[0].label, "Eleven Flash v2.5");
        assert_eq!(parse_models(body, "FR").unwrap(), models);
    }

    #[test]
    fn reads_voices_with_their_verified_languages() {
        let body = r#"{"voices":[
            {"voice_id":"v1","name":"Rachel","labels":{"language":"en","accent":"american"},
             "verified_languages":[{"language":"en"},{"language":"fr"}]},
            {"voice_id":"v2","verified_languages":null},
            {"voice_id":"v3","labels":{"language":3},"verified_languages":[{"language":"fr-FR"}]}
        ],"has_more":true,"next_page_token":"abc"}"#;
        let (voices, next) = parse_voices(body).unwrap();
        assert_eq!(voices[0].label, "Rachel");
        assert_eq!(voices[0].language, "en");
        assert_eq!(voices[0].languages, ["en", "fr"]);
        assert_eq!(voices[1].language, "");
        assert!(voices[1].languages.is_empty());
        assert_eq!(voices[2].language, "fr");
        assert_eq!(voices[2].languages, ["fr"]);
        assert_eq!(next, Some("abc".to_owned()));

        let last_page = r#"{"voices":[],"has_more":false,"next_page_token":"abc"}"#;
        assert_eq!(parse_voices(last_page).unwrap().1, None);
    }

    #[test]
    fn rejects_answers_that_are_not_the_documented_json() {
        assert_eq!(parse_models("{}", "fr"), Err(ApiError::BadResponse));
        assert_eq!(parse_voices("[]"), Err(ApiError::BadResponse));
    }

    #[test]
    fn builds_the_tts_request() {
        assert_eq!(
            tts_stream_url("JBFqnCBsd6RMkjVDRZzb"),
            "https://api.elevenlabs.io/v1/text-to-speech/JBFqnCBsd6RMkjVDRZzb/stream?output_format=pcm_24000"
        );
        let body: Value = serde_json::from_str(&tts_body("Bonjour.", "eleven_flash_v2_5")).unwrap();
        let object = body.as_object().unwrap();
        assert_eq!(object.len(), 2);
        assert_eq!(object["text"], "Bonjour.");
        assert_eq!(object["model_id"], "eleven_flash_v2_5");
    }

    #[test]
    fn voices_url_pages_with_the_token() {
        assert_eq!(
            voices_url(None),
            "https://api.elevenlabs.io/v2/voices?page_size=100"
        );
        assert!(voices_url(Some("a b")).ends_with("&next_page_token=a%20b"));
    }
}
