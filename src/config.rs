//! Runtime configuration schema: LLM engines, Scribe models, TTS provider and
//! voices, endpoints and keys. Pure parsing, no browser API.
//!
//! Mad decided that endpoints and keys stay in the configuration, not in the
//! interface. The configuration is the JSON file `local/config.local.json`,
//! git-ignored; `local/config.example.json` is the committed template, with fake
//! placeholders and no key. The page gets it from the local dev proxy
//! (`GET /v1/voicemesh/config`, see `config_fetch.rs`), or from the file copied
//! into the bundle by Trunk. Without a file the page still works as in
//! milestone 1 (ElevenLabs key typed in the page), with no LLM engine.
//!
//! The TTS and STT connectors are declared here (`TtsProvider`,
//! `SttProvider`): each declares its id, label, authentication, models and
//! voices. The providers are defined in code; the configuration only holds
//! their settings (`providers.<id>`).
//!
//! This file is shared: the page compiles it, and the dev proxy (`proxy/`)
//! includes it to validate a configuration before saving it, so the schema has
//! one definition.

use serde::Deserialize;

/// Default base URL of Pocket TTS: the Trunk proxy to `pocket-tts serve`
/// (see `Trunk.toml`), which avoids the CORS refusal of the server.
pub const DEFAULT_TTS_BASE_URL: &str = "/pocket-tts";

/// Default location of the Silero VAD model (`just models` downloads it).
pub const DEFAULT_VAD_MODEL: &str = "local/models/silero_vad_16k_op15.onnx";

/// Default location of the Smart Turn v3 model (`just models` downloads it).
pub const DEFAULT_SMART_TURN_MODEL: &str = "local/models/smart-turn-v3.2-gpu.onnx";

/// Default ElevenLabs TTS model: low latency, multilingual.
pub const DEFAULT_ELEVENLABS_MODEL: &str = "eleven_flash_v2_5";

/// The Scribe model used when the saved one has disappeared.
pub const DEFAULT_SCRIBE_MODEL: &str = "scribe_v3_live";

/// Default LLM timeout: the whole reply must arrive within this delay.
pub const DEFAULT_LLM_TIMEOUT_SECS: u32 = 30;

/// How a connector authenticates the browser's requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    /// No credential: a local development server.
    None,
    /// The provider's API key, sent by the browser as a header on each HTTP
    /// request.
    ApiKeyHeader,
    /// A single-use token minted with the API key, for a WebSocket (a browser
    /// cannot set WebSocket headers).
    SingleUseToken,
}

/// Which text-to-speech engine reads the reply. Each variant is a connector
/// declaration: the `match` of every method below is exhaustive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TtsProvider {
    /// Pocket TTS on Mad's machine, through the dev proxy (development
    /// connector).
    #[default]
    Pocket,
    /// ElevenLabs text to speech, the test TTS provider of the target
    /// architecture (see `AGENTS.md`), called from the browser.
    ElevenLabs,
}

impl TtsProvider {
    pub const ALL: [Self; 2] = [Self::Pocket, Self::ElevenLabs];

    /// The value used in the configuration file.
    pub fn id(self) -> &'static str {
        match self {
            Self::Pocket => "pocket",
            Self::ElevenLabs => "elevenlabs",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "pocket" => Some(Self::Pocket),
            "elevenlabs" => Some(Self::ElevenLabs),
            _ => None,
        }
    }

    /// The name shown in the provider menu.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pocket => "Pocket TTS",
            Self::ElevenLabs => "ElevenLabs",
        }
    }

    pub fn auth(self) -> Auth {
        match self {
            Self::Pocket => Auth::None,
            Self::ElevenLabs => Auth::ApiKeyHeader,
        }
    }

    /// Whether the models and voices come from the provider's API.
    pub fn discovers_lists(self) -> bool {
        match self {
            Self::Pocket => false,
            Self::ElevenLabs => true,
        }
    }

    /// The models of the connector; Pocket has none (the server fixes it).
    pub fn models(self, catalog: Option<&Catalog>) -> Vec<Model> {
        match self {
            Self::Pocket => Vec::new(),
            Self::ElevenLabs => catalog
                .map(|catalog| catalog.models.clone())
                .unwrap_or_default(),
        }
    }

    pub fn voices(self, config: &Config, catalog: Option<&Catalog>) -> Vec<Voice> {
        match self {
            Self::Pocket => config.pocket_voices.clone(),
            Self::ElevenLabs => catalog
                .map(|catalog| catalog.voices.clone())
                .unwrap_or_default(),
        }
    }

    pub fn default_model(self, config: &Config) -> Option<&str> {
        match self {
            Self::Pocket => None,
            Self::ElevenLabs => Some(&config.elevenlabs_model_id),
        }
    }

    pub fn default_voice(self, config: &Config) -> Option<&str> {
        match self {
            Self::Pocket => None,
            Self::ElevenLabs => config.elevenlabs_voice_id.as_deref(),
        }
    }
}

/// Which speech-to-text connector transcribes the microphone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SttProvider {
    #[default]
    ElevenLabs,
}

impl SttProvider {
    pub const ALL: [Self; 1] = [Self::ElevenLabs];

    pub fn id(self) -> &'static str {
        match self {
            Self::ElevenLabs => "elevenlabs",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "elevenlabs" => Some(Self::ElevenLabs),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ElevenLabs => "ElevenLabs Scribe",
        }
    }

    pub fn auth(self) -> Auth {
        match self {
            Self::ElevenLabs => Auth::SingleUseToken,
        }
    }

    pub fn models(self, config: &Config) -> &[Model] {
        match self {
            Self::ElevenLabs => &config.scribe_models,
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::ElevenLabs => DEFAULT_SCRIBE_MODEL,
        }
    }
}

/// The lists a connector's API returned, kept for the page session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    pub models: Vec<Model>,
    pub voices: Vec<Voice>,
}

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

/// A model of a connector (speech to text or text to speech).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Model {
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
    /// The speaker's own language.
    #[serde(default)]
    pub language: String,
    /// Other languages the voice is verified for (ElevenLabs
    /// `verified_languages`); the language filter matches `language` or any of
    /// these.
    #[serde(default)]
    pub languages: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawElevenLabs {
    #[serde(default)]
    api_key: Option<String>,
    /// ElevenLabs names: `voice_id` and `model_id` of the text-to-speech API.
    #[serde(default)]
    voice_id: Option<String>,
    #[serde(default)]
    model_id: Option<String>,
    #[serde(default)]
    stt_models: Option<Vec<Model>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawPocket {
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    voices: Option<Vec<Voice>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawProviders {
    #[serde(default)]
    elevenlabs: RawElevenLabs,
    #[serde(default)]
    pocket: RawPocket,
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
    models: Option<Vec<Model>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawTts {
    #[serde(default)]
    provider: Option<String>,
    /// Old location, read when the `providers` one is absent.
    #[serde(default)]
    base_url: Option<String>,
    /// Old location, read when the `providers` one is absent.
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
    /// Old location, read when the `providers` one is absent.
    #[serde(default)]
    elevenlabs: RawElevenLabs,
    #[serde(default)]
    providers: RawProviders,
    #[serde(default)]
    llm: RawLlm,
    /// Old location, read when the `providers` one is absent.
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
    /// `providers.elevenlabs.api_key`, else the old `elevenlabs.api_key`, else
    /// `None` (the page field is then used).
    pub elevenlabs_api_key: Option<String>,
    /// Default ElevenLabs voice.
    pub elevenlabs_voice_id: Option<String>,
    /// Default ElevenLabs TTS model.
    pub elevenlabs_model_id: String,
    /// The provider selected when the page has no saved choice.
    pub tts_provider: TtsProvider,
    pub llm_engines: Vec<LlmEngine>,
    pub system_prompt: Option<String>,
    pub llm_timeout_secs: u32,
    /// The ElevenLabs Scribe models.
    pub scribe_models: Vec<Model>,
    pub tts_base_url: String,
    pub pocket_voices: Vec<Voice>,
    pub vad_model: String,
    pub smart_turn_model: String,
}

impl Default for Config {
    fn default() -> Self {
        Self::from_raw(RawConfig::default()).expect("the default configuration is valid")
    }
}

/// The realtime models documented as values of the `model_id` parameter of the
/// Scribe WebSocket (checked on 2026-12-03). No ElevenLabs endpoint lists the
/// realtime models (`GET /v1/models` is a TTS catalogue), so the list lives
/// here; the configuration completes it.
pub fn builtin_scribe_models() -> Vec<Model> {
    vec![
        Model {
            id: DEFAULT_SCRIBE_MODEL.to_owned(),
            label: "Scribe v3 Live".to_owned(),
        },
        Model {
            id: "scribe_v2_realtime".to_owned(),
            label: "Scribe v2 Realtime".to_owned(),
        },
    ]
}

/// The voice catalogue of Pocket TTS, with the language of each speaker, from
/// the README of `kyutai-labs/pocket-tts` (checked on 2026-12-03). The server
/// has no endpoint that lists its voices, so the list lives here; the
/// configuration completes it. Every voice can speak with every language
/// model; the language is the speaker's own, which matters for the accent.
pub fn builtin_voices() -> Vec<Voice> {
    let voice = |id: &str, language: &str| Voice {
        id: id.to_owned(),
        label: String::new(),
        language: language.to_owned(),
        languages: Vec::new(),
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

/// The configured entries (a configured entry overrides the built-in entry
/// with the same id and comes first), then the built-in entries not
/// configured, in code order.
fn complete<T>(configured: Option<Vec<T>>, builtin: Vec<T>, id: impl Fn(&T) -> &str) -> Vec<T> {
    let combined = configured.into_iter().flatten().chain(builtin).collect();
    dedup_by_id(combined, id)
}

impl Config {
    fn from_raw(raw: RawConfig) -> Result<Self, String> {
        let tts_provider = match non_blank(raw.tts.provider) {
            None => TtsProvider::default(),
            Some(id) => TtsProvider::from_id(&id).ok_or_else(|| {
                format!("unknown tts.provider: {id} (expected: pocket or elevenlabs)")
            })?,
        };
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
        let providers = raw.providers;
        let elevenlabs = raw.elevenlabs;
        let scribe_models = complete(
            providers.elevenlabs.stt_models.or(raw.scribe.models),
            builtin_scribe_models(),
            |model| &model.id,
        );
        let pocket_voices = complete(
            providers.pocket.voices.or(raw.tts.voices),
            builtin_voices(),
            |voice| &voice.id,
        );
        Ok(Self {
            elevenlabs_api_key: non_blank(providers.elevenlabs.api_key)
                .or_else(|| non_blank(elevenlabs.api_key)),
            elevenlabs_voice_id: non_blank(providers.elevenlabs.voice_id)
                .or_else(|| non_blank(elevenlabs.voice_id)),
            elevenlabs_model_id: non_blank(providers.elevenlabs.model_id)
                .or_else(|| non_blank(elevenlabs.model_id))
                .unwrap_or_else(|| DEFAULT_ELEVENLABS_MODEL.to_owned()),
            tts_provider,
            llm_engines: dedup_by_id(engines, |engine| &engine.id),
            system_prompt: non_blank(raw.llm.system_prompt),
            llm_timeout_secs: raw
                .llm
                .timeout_secs
                .filter(|secs| *secs > 0)
                .unwrap_or(DEFAULT_LLM_TIMEOUT_SECS),
            scribe_models,
            tts_base_url: non_blank(providers.pocket.base_url)
                .or_else(|| non_blank(raw.tts.base_url))
                .unwrap_or_else(|| DEFAULT_TTS_BASE_URL.to_owned()),
            pocket_voices,
            vad_model: non_blank(raw.turn.vad_model)
                .unwrap_or_else(|| DEFAULT_VAD_MODEL.to_owned()),
            smart_turn_model: non_blank(raw.turn.smart_turn_model)
                .unwrap_or_else(|| DEFAULT_SMART_TURN_MODEL.to_owned()),
        })
    }
}

/// Parses the configuration file. Unknown fields are ignored; invalid entries
/// (blank id, base URL or model, duplicate id) are dropped; configured Scribe
/// models and voices complete the built-in lists; an unknown `tts.provider` is
/// an error. Protocol messages are in English; the page presents them in
/// French.
pub fn parse_config(json: &str) -> Result<Config, String> {
    serde_json::from_str::<RawConfig>(json)
        .map_err(|error| format!("unreadable configuration: {error}"))
        .and_then(Config::from_raw)
}

/// Like `parse_config`, but refuses entries that `parse_config` would drop.
/// The proxy uses this before it writes the file, so a save cannot silently
/// remove an engine, a voice or a Scribe model.
#[allow(dead_code)] // used by the proxy and the tests
pub fn validate_config(json: &str) -> Result<Config, String> {
    let raw: RawConfig =
        serde_json::from_str(json).map_err(|error| format!("unreadable configuration: {error}"))?;
    reject_unusable_entries(&raw)?;
    Config::from_raw(raw)
}

#[allow(dead_code)] // used by validate_config in the proxy and the tests
fn reject_unusable_entries(raw: &RawConfig) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for engine in &raw.llm.engines {
        let id = engine.id.trim();
        if id.is_empty() {
            return Err("llm.engines has an entry with a blank id".to_owned());
        }
        if !seen.insert(id.to_owned()) {
            return Err(format!("llm.engines has a duplicate id: {id}"));
        }
        if engine.base_url.trim().is_empty() {
            return Err(format!("llm.engines entry \"{id}\" is missing base_url"));
        }
        if engine.model.trim().is_empty() {
            return Err(format!("llm.engines entry \"{id}\" is missing model"));
        }
    }
    let model_lists = [
        ("scribe.models", &raw.scribe.models),
        (
            "providers.elevenlabs.stt_models",
            &raw.providers.elevenlabs.stt_models,
        ),
    ];
    for (field, models) in model_lists {
        if let Some(models) = models {
            reject_blank_or_duplicate_ids(models.iter().map(|model| model.id.as_str()), field)?;
        }
    }
    let voice_lists = [
        ("tts.voices", &raw.tts.voices),
        ("providers.pocket.voices", &raw.providers.pocket.voices),
    ];
    for (field, voices) in voice_lists {
        if let Some(voices) = voices {
            reject_blank_or_duplicate_ids(voices.iter().map(|voice| voice.id.as_str()), field)?;
        }
    }
    Ok(())
}

#[allow(dead_code)] // used by validate_config in the proxy and the tests
fn reject_blank_or_duplicate_ids<'a>(
    ids: impl IntoIterator<Item = &'a str>,
    field: &str,
) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        let id = id.trim();
        if id.is_empty() {
            return Err(format!("{field} has an entry with a blank id"));
        }
        if !seen.insert(id) {
            return Err(format!("{field} has a duplicate id: {id}"));
        }
    }
    Ok(())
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
        assert_eq!(config.pocket_voices[0].id, "estelle");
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
    fn configured_lists_complete_the_builtin_ones() {
        let config = parse_config(
            r#"{"providers":{
                "elevenlabs":{"stt_models":[{"id":"scribe_v2_realtime","label":"Mine"}]},
                "pocket":{"base_url":"http://localhost:8000","voices":[
                    {"id":"x","language":"fr"},
                    {"id":"estelle","label":"Estelle","language":"fr"}
                ]}
            }}"#,
        )
        .expect("valid");
        let scribe_ids: Vec<&str> = config.scribe_models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(scribe_ids, ["scribe_v2_realtime", "scribe_v3_live"]);
        assert_eq!(config.scribe_models[0].label, "Mine");
        assert_eq!(config.pocket_voices[0].id, "x");
        assert_eq!(config.pocket_voices[1].id, "estelle");
        assert_eq!(config.pocket_voices[1].label, "Estelle");
        let estelle_count = config
            .pocket_voices
            .iter()
            .filter(|voice| voice.id == "estelle")
            .count();
        assert_eq!(estelle_count, 1);
        assert_eq!(config.pocket_voices.len(), builtin_voices().len() + 1);
        assert_eq!(config.tts_base_url, "http://localhost:8000");
    }

    #[test]
    fn reads_the_settings_of_each_provider() {
        let config = parse_config(
            r#"{"providers":{"elevenlabs":{"api_key":"placeholder","voice_id":" abc ","model_id":"eleven_v3"}},
                "tts":{"provider":"ElevenLabs"}}"#,
        )
        .expect("valid");
        assert_eq!(config.elevenlabs_api_key.as_deref(), Some("placeholder"));
        assert_eq!(config.tts_provider, TtsProvider::ElevenLabs);
        assert_eq!(config.tts_provider.id(), "elevenlabs");
        assert_eq!(config.elevenlabs_voice_id.as_deref(), Some("abc"));
        assert_eq!(config.elevenlabs_model_id, "eleven_v3");
        let default = Config::default();
        assert_eq!(default.tts_provider, TtsProvider::Pocket);
        assert_eq!(default.elevenlabs_voice_id, None);
        assert_eq!(default.elevenlabs_model_id, DEFAULT_ELEVENLABS_MODEL);
    }

    #[test]
    fn an_old_file_is_still_read() {
        let config = parse_config(
            r#"{"elevenlabs":{"api_key":"placeholder","voice_id":"abc","model_id":"eleven_v3"},
                "scribe":{"models":[{"id":"scribe_v2_realtime"}]},
                "tts":{"provider":"pocket","base_url":"http://localhost:8000",
                       "voices":[{"id":"x","language":"fr"}]}}"#,
        )
        .expect("valid");
        assert_eq!(config.elevenlabs_api_key.as_deref(), Some("placeholder"));
        assert_eq!(config.elevenlabs_voice_id.as_deref(), Some("abc"));
        assert_eq!(config.elevenlabs_model_id, "eleven_v3");
        assert_eq!(config.scribe_models[0].id, "scribe_v2_realtime");
        assert_eq!(config.tts_base_url, "http://localhost:8000");
        assert_eq!(config.pocket_voices[0].id, "x");
    }

    #[test]
    fn the_new_location_wins_over_the_old_one() {
        let config = parse_config(
            r#"{"elevenlabs":{"api_key":"old-placeholder","voice_id":"old","model_id":"old_model"},
                "providers":{"elevenlabs":{"api_key":"new-placeholder","voice_id":"new","model_id":"new_model"},
                             "pocket":{"base_url":"http://new.example"}},
                "tts":{"base_url":"http://old.example"}}"#,
        )
        .expect("valid");
        assert_eq!(
            config.elevenlabs_api_key.as_deref(),
            Some("new-placeholder")
        );
        assert_eq!(config.elevenlabs_voice_id.as_deref(), Some("new"));
        assert_eq!(config.elevenlabs_model_id, "new_model");
        assert_eq!(config.tts_base_url, "http://new.example");
    }

    #[test]
    fn an_unknown_provider_is_an_error() {
        let error = parse_config(r#"{"tts":{"provider":"azure"}}"#).expect_err("unknown");
        assert!(error.contains("tts.provider"), "{error}");
    }

    #[test]
    fn a_broken_file_is_an_error() {
        assert!(parse_config("{").is_err());
        assert!(parse_config(r#"{"llm":{"engines":"nope"}}"#).is_err());
        let error = parse_config("{").expect_err("broken");
        assert!(error.contains("unreadable configuration"), "{error}");
    }

    #[test]
    fn validate_config_refuses_entries_that_parse_config_would_drop() {
        let dropped = r#"{"llm":{"engines":[
            {"id":"x","model":"m","base_url":""}
        ]}}"#;
        assert!(parse_config(dropped).is_ok());
        let error = validate_config(dropped).expect_err("blank base_url");
        assert!(error.contains("base_url"), "{error}");

        let duplicate = r#"{"llm":{"engines":[
            {"id":"a","base_url":"https://a.example/v1","model":"m1"},
            {"id":"a","base_url":"https://b.example/v1","model":"m2"}
        ]}}"#;
        assert_eq!(parse_config(duplicate).unwrap().llm_engines.len(), 1);
        let error = validate_config(duplicate).expect_err("duplicate");
        assert!(error.contains("duplicate id"), "{error}");

        let blank_scribe = r#"{"scribe":{"models":[{"id":""}]}}"#;
        assert!(parse_config(blank_scribe).is_ok());
        let error = validate_config(blank_scribe).expect_err("blank scribe id");
        assert!(error.contains("scribe.models"), "{error}");

        let ok =
            r#"{"llm":{"engines":[{"id":"a","base_url":"https://a.example/v1","model":"m"}]}}"#;
        assert!(validate_config(ok).is_ok());
        assert!(validate_config("{}").is_ok());

        let duplicate_pocket_voice =
            r#"{"providers":{"pocket":{"voices":[{"id":"a"},{"id":"a"}]}}}"#;
        assert!(parse_config(duplicate_pocket_voice).is_ok());
        let error = validate_config(duplicate_pocket_voice).expect_err("duplicate voice id");
        assert!(error.contains("providers.pocket.voices"), "{error}");
    }

    #[test]
    fn the_committed_example_parses_and_holds_no_key() {
        let example = include_str!("../local/config.example.json");
        let config = parse_config(example).expect("the example must stay valid");
        assert!(!config.llm_engines.is_empty());
        assert_eq!(config.elevenlabs_api_key, None);
        assert_eq!(config.pocket_voices[0].id, "estelle");
        assert!(config.llm_engines.iter().all(|e| e.api_key.is_none()));
    }

    #[test]
    fn every_connector_declares_its_lists_and_auth() {
        for provider in TtsProvider::ALL {
            assert_eq!(TtsProvider::from_id(provider.id()), Some(provider));
        }
        for provider in SttProvider::ALL {
            assert_eq!(SttProvider::from_id(provider.id()), Some(provider));
        }
        let config = Config::default();
        let catalog = Catalog {
            models: vec![Model {
                id: "m".to_owned(),
                label: "M".to_owned(),
            }],
            voices: vec![Voice {
                id: "v".to_owned(),
                label: "V".to_owned(),
                language: "fr".to_owned(),
                languages: vec!["en".to_owned()],
            }],
        };

        let pocket = TtsProvider::Pocket;
        assert_eq!(pocket.auth(), Auth::None);
        assert!(!pocket.discovers_lists());
        assert!(pocket.models(None).is_empty());
        assert_eq!(pocket.voices(&config, None), config.pocket_voices);

        let elevenlabs = TtsProvider::ElevenLabs;
        assert_eq!(elevenlabs.auth(), Auth::ApiKeyHeader);
        assert!(elevenlabs.discovers_lists());
        assert_eq!(elevenlabs.models(Some(&catalog)), catalog.models);
        assert_eq!(elevenlabs.voices(&config, Some(&catalog)), catalog.voices);
        assert!(elevenlabs.models(None).is_empty());
        assert!(elevenlabs.voices(&config, None).is_empty());

        let stt = SttProvider::ElevenLabs;
        assert_eq!(stt.id(), "elevenlabs");
        assert_eq!(stt.auth(), Auth::SingleUseToken);
        assert_eq!(stt.models(&config), config.scribe_models.as_slice());
        assert_eq!(stt.default_model(), "scribe_v3_live");
    }
}
