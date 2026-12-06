//! Loads the configuration in the page: from the local dev proxy first, from the
//! static file otherwise; and saves it back through the proxy.
//!
//! The proxy (`proxy/`, started by `just dev`) is reached on the same origin
//! through the Trunk route `/api/` (`Trunk.toml`), so there is no CORS. Its
//! routes follow the ElevenLabs API conventions: a `/v1/` prefix, JSON bodies,
//! and errors shaped `{"detail": {"status": …, "message": …}}`.

use gloo_net::http::{Request, Response};

use crate::config::{Config, parse_config};

/// The proxy's configuration route, through the Trunk `/api/` route.
pub const PROXY_CONFIG_URL: &str = "/api/v1/voicemesh/config";

/// Where the page fetches the static configuration, relative to `index.html`,
/// when no proxy answers.
pub const CONFIG_URL: &str = "local/config.local.json";

/// What happened when the page loaded its configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigSource {
    /// Not loaded yet.
    Loading,
    /// Read from the dev proxy: it can be edited and saved from the page.
    Proxy,
    /// `local/config.local.json` was read from the bundle (no proxy).
    File,
    /// No proxy and no local file: built-in lists, no LLM engine.
    Missing,
    /// The configuration exists but could not be read.
    Invalid(String),
}

/// The result of loading: the parsed configuration, where it came from, and the
/// raw JSON text when the proxy served it (what the editor shows).
pub struct Loaded {
    pub config: Config,
    pub source: ConfigSource,
    pub text: Option<String>,
}

/// A usable answer: a success that is not Trunk's `index.html` fallback.
fn json_body_ok(response: &Response) -> bool {
    response.ok()
        && !response
            .headers()
            .get("content-type")
            .is_some_and(|value| value.contains("text/html"))
}

/// The message of an ElevenLabs-shaped error body, or the status, presented
/// in French for the page.
fn error_message(status: u16, body: &str) -> String {
    let message = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| {
            value["detail"]["message"]
                .as_str()
                .map(std::borrow::ToOwned::to_owned)
        })
        .unwrap_or_else(|| format!("erreur HTTP {status}"));
    present_error(&message)
}

/// Turns an English protocol error into the French text shown in the page.
pub fn present_error(message: &str) -> String {
    if let Some(rest) = message.strip_prefix("invalid JSON: ") {
        return format!("JSON invalide : {rest}");
    }
    if message == "the configuration must be a JSON object" {
        return "la configuration doit être un objet JSON".to_owned();
    }
    if let Some(rest) = message.strip_prefix("unreadable configuration: ") {
        return format!("configuration illisible : {rest}");
    }
    if let Some(id) = message
        .strip_prefix("unknown tts.provider: ")
        .and_then(|rest| rest.strip_suffix(" (expected: pocket or elevenlabs)"))
    {
        return format!("tts.provider inconnu : « {id} » (attendu : pocket ou elevenlabs)");
    }
    if let Some(rest) = message.strip_prefix("the configuration file could not be written: ") {
        return format!("le fichier de configuration n'a pas pu être écrit : {rest}");
    }
    if message == "the content type must be application/json" {
        return "le type de contenu doit être application/json".to_owned();
    }
    const FIELDS: [(&str, &str); 5] = [
        ("llm.engines", "llm.engines"),
        ("scribe.models", "scribe.models"),
        ("tts.voices", "tts.voices"),
        (
            "providers.elevenlabs.stt_models",
            "providers.elevenlabs.stt_models",
        ),
        ("providers.pocket.voices", "providers.pocket.voices"),
    ];
    for (english, french) in FIELDS {
        if message == format!("{english} has an entry with a blank id") {
            return format!("{french} contient une entrée sans id");
        }
        if let Some(id) = message.strip_prefix(&format!("{english} has a duplicate id: ")) {
            return format!("{french} a un id en double : {id}");
        }
    }
    if let Some(id) = message
        .strip_prefix("llm.engines entry \"")
        .and_then(|rest| rest.strip_suffix("\" is missing base_url"))
    {
        return format!("llm.engines « {id} » n'a pas de base_url");
    }
    if let Some(id) = message
        .strip_prefix("llm.engines entry \"")
        .and_then(|rest| rest.strip_suffix("\" is missing model"))
    {
        return format!("llm.engines « {id} » n'a pas de model");
    }
    message.to_owned()
}

/// Reads the configuration text from the proxy. `None` when no proxy answers.
async fn fetch_proxy_text() -> Option<String> {
    let response = Request::get(PROXY_CONFIG_URL)
        .cache(web_sys::RequestCache::NoStore)
        .send()
        .await
        .ok()?;
    if !json_body_ok(&response) {
        return None;
    }
    response.text().await.ok()
}

/// Sends `text` to the proxy, which validates and saves it. Returns the text
/// the proxy saved, or its error message.
pub async fn save(text: &str) -> Result<String, String> {
    let request = Request::put(PROXY_CONFIG_URL)
        .header("content-type", "application/json")
        .body(text.to_owned())
        .map_err(|error| error.to_string())?;
    let response = request
        .send()
        .await
        .map_err(|error| format!("proxy injoignable : {error}"))?;
    let status = response.status();
    let body = response.text().await.map_err(|error| error.to_string())?;
    if json_body_ok(&response) {
        Ok(body)
    } else {
        Err(error_message(status, &body))
    }
}

/// Parses `text` into a `Loaded` that came from the proxy.
pub fn from_proxy_text(text: String) -> Loaded {
    match parse_config(&text) {
        Ok(config) => Loaded {
            config,
            source: ConfigSource::Proxy,
            text: Some(text),
        },
        Err(error) => Loaded {
            config: Config::default(),
            source: ConfigSource::Invalid(error),
            text: Some(text),
        },
    }
}

/// Loads the configuration: the dev proxy if it answers, else the static
/// `local/config.local.json`. A missing file gives the default configuration.
pub async fn load() -> Loaded {
    if let Some(text) = fetch_proxy_text().await {
        return from_proxy_text(text);
    }
    let (config, source) = load_static().await;
    Loaded {
        config,
        source,
        text: None,
    }
}

/// Fetches and parses the static `local/config.local.json`.
async fn load_static() -> (Config, ConfigSource) {
    let response = Request::get(CONFIG_URL)
        .cache(web_sys::RequestCache::NoStore)
        .send()
        .await;
    // Trunk's dev server answers a missing file with `index.html`.
    let response = match response {
        Ok(response) if json_body_ok(&response) => response,
        Ok(_) | Err(_) => return (Config::default(), ConfigSource::Missing),
    };
    match response.text().await.map_err(|error| error.to_string()) {
        Ok(body) => match parse_config(&body) {
            Ok(config) => (config, ConfigSource::File),
            Err(error) => (Config::default(), ConfigSource::Invalid(error)),
        },
        Err(error) => (Config::default(), ConfigSource::Invalid(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::present_error;

    #[test]
    fn present_error_translates_protocol_messages() {
        assert_eq!(
            present_error("unreadable configuration: expected ident"),
            "configuration illisible : expected ident"
        );
        assert_eq!(
            present_error("unknown tts.provider: azure (expected: pocket or elevenlabs)"),
            "tts.provider inconnu : « azure » (attendu : pocket ou elevenlabs)"
        );
        assert_eq!(
            present_error("llm.engines entry \"x\" is missing base_url"),
            "llm.engines « x » n'a pas de base_url"
        );
        assert_eq!(
            present_error("llm.engines has a duplicate id: a"),
            "llm.engines a un id en double : a"
        );
        assert_eq!(
            present_error("providers.pocket.voices has a duplicate id: x"),
            "providers.pocket.voices a un id en double : x"
        );
        assert_eq!(
            present_error("the configuration must be a JSON object"),
            "la configuration doit être un objet JSON"
        );
        assert_eq!(present_error("erreur HTTP 500"), "erreur HTTP 500");
    }
}
