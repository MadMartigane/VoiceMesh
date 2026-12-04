//! Runtime configuration: LLM engines, Scribe models, TTS voices, endpoints and
//! keys.
//!
//! Mad decided that endpoints and keys stay in the configuration, not in the
//! interface. For a static browser app, the configuration is a JSON file that the
//! page fetches at start-up: `local/config.local.json`, git-ignored, copied into
//! the bundle by Trunk. `local/config.example.json` is the committed template,
//! with fake placeholders and no key. Without a local file the page still works
//! as in milestone 1 (ElevenLabs key typed in the page), with no LLM engine.

use serde::Deserialize;

/// Where the page fetches its configuration, relative to `index.html`.
pub const CONFIG_URL: &str = "local/config.local.json";

/// Default base URL of Pocket TTS: the Trunk proxy to `pocket-tts serve`
/// (see `Trunk.toml`), which avoids the CORS refusal of the server.
pub const DEFAULT_TTS_BASE_URL: &str = "/pocket-tts";

/// Default location of the Silero VAD model (`just models` downloads it).
pub const DEFAULT_VAD_MODEL: &str = "local/models/silero_vad_16k_op15.onnx";

/// Default location of the Smart Turn v3 model (`just models` downloads it).
pub const DEFAULT_SMART_TURN_MODEL: &str = "local/models/smart-turn-v3.2-gpu.onnx";

/// Default LLM timeout: the whole reply must arrive within this delay.
pub const DEFAULT_LLM_TIMEOUT_SECS: u32 = 30;

/// One LLM engine: an OpenAI-compatible API and a model.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LlmEngine {
    pub id: String,
    #[serde(default)]
    pub label: String,
    /// API base, for example `https://api.example.com/v1`; the page calls
    /// `{base_url}/chat/completions`.
    pub base_url: String,
    pub model: String,
    /// Sent as `Authorization: Bearer …` when present.
    #[serde(default)]
    pub api_key: Option<String>,
}

impl LlmEngine {
    /// The label shown in the menu (the id when no label is set).
    pub fn display_label(&self) -> String {
        if self.label.trim().is_empty() {
            self.id.clone()
        } else {
            self.label.clone()
        }
    }

    /// `{base_url}/chat/completions`, without a doubled slash.
    pub fn completions_url(&self) -> String {
        format!("{}/chat/completions", self.base_url.trim_end_matches('/'))
    }
}

/// A realtime Scribe model.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ScribeModel {
    pub id: String,
    #[serde(default)]
    pub label: String,
}

/// A TTS voice and its language (ISO 639-1, for example `fr`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Voice {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub language: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawElevenLabs {
    #[serde(default)]
    api_key: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawLlm {
    #[serde(default)]
    engines: Vec<LlmEngine>,
    #[serde(default)]
    system_prompt: Option<String>,
    #[serde(default)]
    timeout_secs: Option<u32>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawScribe {
    #[serde(default)]
    models: Option<Vec<ScribeModel>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawTts {
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    voices: Option<Vec<Voice>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawTurn {
    #[serde(default)]
    vad_model: Option<String>,
    #[serde(default)]
    smart_turn_model: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawConfig {
    #[serde(default)]
    elevenlabs: RawElevenLabs,
    #[serde(default)]
    llm: RawLlm,
    #[serde(default)]
    scribe: RawScribe,
    #[serde(default)]
    tts: RawTts,
    #[serde(default)]
    turn: RawTurn,
}

/// The validated configuration the page runs with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// ElevenLabs key from the file; when absent the key typed in the page is used.
    pub elevenlabs_api_key: Option<String>,
    pub llm_engines: Vec<LlmEngine>,
    pub system_prompt: Option<String>,
    pub llm_timeout_secs: u32,
    pub scribe_models: Vec<ScribeModel>,
    pub tts_base_url: String,
    pub voices: Vec<Voice>,
    pub vad_model: String,
    pub smart_turn_model: String,
}

impl Default for Config {
    fn default() -> Self {
        Self::from_raw(RawConfig::default())
    }
}

/// The realtime models documented as values of the `model_id` parameter of the
/// Scribe WebSocket (checked on 2026-12-03). No ElevenLabs endpoint lists the
/// realtime models (`GET /v1/models` is a TTS catalogue), so the list lives here
/// and in the configuration.
pub fn builtin_scribe_models() -> Vec<ScribeModel> {
    vec![
        ScribeModel {
            id: "scribe_v3_live".to_owned(),
            label: "Scribe v3 Live".to_owned(),
        },
        ScribeModel {
            id: "scribe_v2_realtime".to_owned(),
            label: "Scribe v2 Realtime".to_owned(),
        },
    ]
}

/// The voice catalogue of Pocket TTS, with the language of each speaker, from
/// the README of `kyutai-labs/pocket-tts` (checked on 2026-12-03). The server
/// has no endpoint that lists its voices, so the list lives here and in the
/// configuration. Every voice can speak with every language model; the
/// language is the speaker's own, which matters for the accent.
pub fn builtin_voices() -> Vec<Voice> {
    let voice = |id: &str, language: &str| Voice {
        id: id.to_owned(),
        label: String::new(),
        language: language.to_owned(),
    };
    let mut voices = vec![
        voice("estelle", "fr"),
        voice("giovanni", "it"),
        voice("lola", "es"),
        voice("juergen", "de"),
        voice("rafael", "pt"),
        voice("daan", "nl"),
    ];
    for id in [
        "alba",
        "anna",
        "azelma",
        "bill_boerst",
        "caro_davy",
        "charles",
        "cosette",
        "eponine",
        "eve",
        "fantine",
        "george",
        "jane",
        "jean",
        "javert",
        "marius",
        "mary",
        "michael",
        "paul",
        "peter_yearsley",
        "stuart_bell",
        "vera",
    ] {
        voices.push(voice(id, "en"));
    }
    voices
}

fn non_blank(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Keeps the entries whose id is not blank and not already seen.
fn dedup_by_id<T>(items: Vec<T>, id: impl Fn(&T) -> &str) -> Vec<T> {
    let mut seen = std::collections::HashSet::new();
    items
        .into_iter()
        .filter(|item| {
            let key = id(item).trim().to_owned();
            !key.is_empty() && seen.insert(key)
        })
        .collect()
}

impl Config {
    fn from_raw(raw: RawConfig) -> Self {
        let engines = raw
            .llm
            .engines
            .into_iter()
            .filter(|engine| !engine.base_url.trim().is_empty() && !engine.model.trim().is_empty())
            .map(|mut engine| {
                engine.api_key = non_blank(engine.api_key);
                engine
            })
            .collect();
        let scribe_models = raw
            .scribe
            .models
            .map(|models| dedup_by_id(models, |model| &model.id))
            .unwrap_or_else(builtin_scribe_models);
        let voices = raw
            .tts
            .voices
            .map(|voices| dedup_by_id(voices, |voice| &voice.id))
            .unwrap_or_else(builtin_voices);
        Self {
            elevenlabs_api_key: non_blank(raw.elevenlabs.api_key),
            llm_engines: dedup_by_id(engines, |engine| &engine.id),
            system_prompt: non_blank(raw.llm.system_prompt),
            llm_timeout_secs: raw
                .llm
                .timeout_secs
                .filter(|secs| *secs > 0)
                .unwrap_or(DEFAULT_LLM_TIMEOUT_SECS),
            scribe_models,
            tts_base_url: non_blank(raw.tts.base_url)
                .unwrap_or_else(|| DEFAULT_TTS_BASE_URL.to_owned()),
            voices,
            vad_model: non_blank(raw.turn.vad_model)
                .unwrap_or_else(|| DEFAULT_VAD_MODEL.to_owned()),
            smart_turn_model: non_blank(raw.turn.smart_turn_model)
                .unwrap_or_else(|| DEFAULT_SMART_TURN_MODEL.to_owned()),
        }
    }
}

/// Parses the configuration file. Unknown fields are ignored; invalid entries
/// (blank id, base URL or model, duplicate id) are dropped.
pub fn parse_config(json: &str) -> Result<Config, String> {
    serde_json::from_str::<RawConfig>(json)
        .map(Config::from_raw)
        .map_err(|error| format!("configuration illisible : {error}"))
}

/// What happened when the page loaded its configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigSource {
    /// Not loaded yet.
    Loading,
    /// `local/config.local.json` was read.
    File,
    /// No local file: built-in lists, no LLM engine.
    Missing,
    /// The file exists but could not be read.
    Invalid(String),
}

/// Fetches and parses `local/config.local.json`. A missing file gives the
/// default configuration.
pub async fn load() -> (Config, ConfigSource) {
    let response = gloo_net::http::Request::get(CONFIG_URL)
        .cache(web_sys::RequestCache::NoStore)
        .send()
        .await;
    // Trunk's dev server answers a missing file with `index.html`.
    let response = match response {
        Ok(response)
            if response.ok()
                && !response
                    .headers()
                    .get("content-type")
                    .is_some_and(|value| value.contains("text/html")) =>
        {
            response
        }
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
    use super::*;

    #[test]
    fn an_empty_file_gives_the_builtin_lists_and_no_engine() {
        let config = parse_config("{}").expect("valid");
        assert!(config.llm_engines.is_empty());
        assert_eq!(config.elevenlabs_api_key, None);
        assert_eq!(config.scribe_models[0].id, "scribe_v3_live");
        assert_eq!(config.voices[0].id, "estelle");
        assert_eq!(config.tts_base_url, DEFAULT_TTS_BASE_URL);
        assert_eq!(config.llm_timeout_secs, DEFAULT_LLM_TIMEOUT_SECS);
        assert_eq!(config, Config::default());
    }

    #[test]
    fn reads_engines_and_drops_invalid_ones() {
        let config = parse_config(
            r#"{"llm":{"engines":[
                {"id":"a","label":"A","base_url":"https://a.example/v1/","model":"m1","api_key":"  "},
                {"id":"a","base_url":"https://dup.example/v1","model":"m2"},
                {"id":"","base_url":"https://x.example/v1","model":"m3"},
                {"id":"b","base_url":"","model":"m4"},
                {"id":"c","base_url":"http://localhost:11434/v1","model":"m5","api_key":"fake"}
            ]}}"#,
        )
        .expect("valid");
        let ids: Vec<&str> = config.llm_engines.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["a", "c"]);
        assert_eq!(config.llm_engines[0].api_key, None);
        assert_eq!(
            config.llm_engines[0].completions_url(),
            "https://a.example/v1/chat/completions"
        );
        assert_eq!(config.llm_engines[1].display_label(), "c");
    }

    #[test]
    fn configured_lists_replace_the_builtin_ones() {
        let config = parse_config(
            r#"{"scribe":{"models":[{"id":"scribe_v2_realtime"}]},
                "tts":{"base_url":"http://localhost:8000","voices":[{"id":"x","language":"fr"}]},
                "elevenlabs":{"api_key":"placeholder"}}"#,
        )
        .expect("valid");
        assert_eq!(config.scribe_models.len(), 1);
        assert_eq!(config.voices.len(), 1);
        assert_eq!(config.tts_base_url, "http://localhost:8000");
        assert_eq!(config.elevenlabs_api_key.as_deref(), Some("placeholder"));
    }

    #[test]
    fn a_broken_file_is_an_error() {
        assert!(parse_config("{").is_err());
        assert!(parse_config(r#"{"llm":{"engines":"nope"}}"#).is_err());
    }

    #[test]
    fn the_committed_example_parses_and_holds_no_key() {
        let example = include_str!("../local/config.example.json");
        let config = parse_config(example).expect("the example must stay valid");
        assert!(!config.llm_engines.is_empty());
        assert_eq!(config.elevenlabs_api_key, None);
        assert!(config.llm_engines.iter().all(|e| e.api_key.is_none()));
    }
}
