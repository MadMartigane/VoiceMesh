//! Persists the page's choices in `localStorage`, and resolves a saved choice
//! against the lists of the configuration.
//!
//! The ElevenLabs key typed in the page is stored in plain text (milestone 1,
//! `DECISIONS.md` D-2026-12-03-4); a key in `local/config.local.json` takes
//! precedence over it (D-2026-12-03-10). Encryption at rest comes with the admin
//! page (see `BRIEF.md`, "Clés API").
//!
//! The TTS and STT choices are saved per provider under version-2 keys (the
//! provider, then its model, language and voice). The version-1 keys of the
//! Scribe model, voice and language are no longer read.

use leptos::prelude::window;

use crate::config::{Catalog, Config, SttProvider, TtsProvider, Voice};

/// The `localStorage` key holding the ElevenLabs API key typed in the page.
pub const API_KEY_STORAGE_KEY: &str = "voicemesh.elevenlabs.api_key.v1";

/// The selected LLM engine (its `id`).
pub const LLM_ENGINE_KEY: &str = "voicemesh.llm.engine.v1";

/// The selected speech-to-text provider (its `id`).
pub const STT_PROVIDER_KEY: &str = "voicemesh.stt.provider.v2";

/// The selected text-to-speech provider (its `id`).
pub const TTS_PROVIDER_KEY: &str = "voicemesh.tts.provider.v2";

/// The end-of-turn mode (`local` or `scribe`).
pub const TURN_MODE_KEY: &str = "voicemesh.turn.mode.v1";

/// The key of the model selected for a speech-to-text provider.
pub fn stt_model_key(provider: SttProvider) -> String {
    format!("voicemesh.stt.{}.model.v2", provider.id())
}

/// The key of the model selected for a text-to-speech provider.
pub fn tts_model_key(provider: TtsProvider) -> String {
    format!("voicemesh.tts.{}.model.v2", provider.id())
}

/// The key of the voice language filter of a text-to-speech provider.
pub fn tts_language_key(provider: TtsProvider) -> String {
    format!("voicemesh.tts.{}.language.v2", provider.id())
}

/// The key of the voice selected for a text-to-speech provider.
pub fn tts_voice_key(provider: TtsProvider) -> String {
    format!("voicemesh.tts.{}.voice.v2", provider.id())
}

/// The language listed first in the voice menu.
pub const PREFERRED_LANGUAGE: &str = "fr";

/// Value of the language filter that shows every voice.
pub const ALL_LANGUAGES: &str = "*";

fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}

/// Reads a saved value; `None` when nothing is stored or `localStorage` is unavailable.
pub fn load(key: &str) -> Option<String> {
    storage()
        .and_then(|storage| storage.get_item(key).ok().flatten())
        .filter(|value| !value.is_empty())
}

/// Saves a value, or removes it when `value` is blank. Silently skips the
/// write when `localStorage` is unavailable.
pub fn save(key: &str, value: &str) {
    let Some(storage) = storage() else {
        return;
    };
    let value = value.trim();
    let _ = if value.is_empty() {
        storage.remove_item(key)
    } else {
        storage.set_item(key, value)
    };
}

/// Loads the saved API key, or an empty string.
pub fn load_api_key() -> String {
    load(API_KEY_STORAGE_KEY).unwrap_or_default()
}

/// Saves the API key, or removes it when `key` is blank.
pub fn save_api_key(key: &str) {
    save(API_KEY_STORAGE_KEY, key);
}

/// Picks the entry to select: the saved one if it is still listed, else
/// `fallback` if listed, else the first entry; `None` for an empty list.
pub fn resolve<'a>(
    saved: Option<&str>,
    ids: impl IntoIterator<Item = &'a str> + Clone,
    fallback: Option<&str>,
) -> Option<String> {
    let listed = |wanted: &str| ids.clone().into_iter().any(|id| id == wanted);
    saved
        .filter(|id| listed(id))
        .or_else(|| fallback.filter(|id| listed(id)))
        .map(str::to_owned)
        .or_else(|| ids.into_iter().next().map(str::to_owned))
}

/// Whether `voice` speaks `language`: its own language or a verified one.
fn speaks(voice: &Voice, language: &str) -> bool {
    std::iter::once(&voice.language)
        .chain(&voice.languages)
        .any(|spoken| spoken.trim().eq_ignore_ascii_case(language))
}

/// The languages present in `voices`, French first, then alphabetical.
pub fn voice_languages(voices: &[Voice]) -> Vec<String> {
    let mut languages: Vec<String> = voices
        .iter()
        .flat_map(|voice| std::iter::once(&voice.language).chain(&voice.languages))
        .map(|language| language.trim().to_lowercase())
        .filter(|language| !language.is_empty())
        .collect();
    languages.sort();
    languages.dedup();
    if let Some(index) = languages.iter().position(|l| l == PREFERRED_LANGUAGE) {
        let french = languages.remove(index);
        languages.insert(0, french);
    }
    languages
}

/// The voices of `language` (every voice for [`ALL_LANGUAGES`]), French voices
/// first, the configuration order kept otherwise.
pub fn filter_voices(voices: &[Voice], language: &str) -> Vec<Voice> {
    let mut selected: Vec<Voice> = voices
        .iter()
        .filter(|voice| language == ALL_LANGUAGES || speaks(voice, language))
        .cloned()
        .collect();
    selected.sort_by_key(|voice| {
        !voice
            .language
            .trim()
            .eq_ignore_ascii_case(PREFERRED_LANGUAGE)
    });
    selected
}

/// The language filter to apply: the saved one if still present, else French,
/// else every language.
pub fn resolve_language(saved: Option<&str>, voices: &[Voice]) -> String {
    let languages = voice_languages(voices);
    if let Some(saved) = saved
        && (saved == ALL_LANGUAGES || languages.iter().any(|l| l == saved))
    {
        return saved.to_owned();
    }
    if languages.iter().any(|l| l == PREFERRED_LANGUAGE) {
        PREFERRED_LANGUAGE.to_owned()
    } else {
        ALL_LANGUAGES.to_owned()
    }
}

/// The voice to select among those speaking `language`: the saved one, else
/// the default one, else the first.
pub fn resolve_voice(
    voices: &[Voice],
    language: &str,
    saved: Option<&str>,
    default: Option<&str>,
) -> Option<String> {
    let listed = filter_voices(voices, language);
    resolve(saved, listed.iter().map(|voice| voice.id.as_str()), default)
}

/// The speech-to-text choice resolved against the configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SttChoice {
    pub provider: SttProvider,
    pub model: Option<String>,
}

/// The text-to-speech choice resolved against the configuration and, for a
/// provider with discovery, its catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TtsChoice {
    pub provider: TtsProvider,
    pub model: Option<String>,
    pub language: String,
    pub voice: Option<String>,
}

/// Resolves the speech-to-text provider, then its model; `load` reads a saved
/// value by key.
pub fn resolve_stt(config: &Config, load: impl Fn(&str) -> Option<String>) -> SttChoice {
    let provider = resolve(
        load(STT_PROVIDER_KEY).as_deref(),
        SttProvider::ALL.iter().map(|provider| provider.id()),
        None,
    )
    .and_then(|id| SttProvider::from_id(&id))
    .unwrap_or_default();
    let model = resolve(
        load(&stt_model_key(provider)).as_deref(),
        provider
            .models(config)
            .iter()
            .map(|model| model.id.as_str()),
        Some(provider.default_model()),
    );
    SttChoice { provider, model }
}

/// The text-to-speech provider to select: the saved one, else the configured
/// one.
pub fn resolve_tts_provider(config: &Config, saved: Option<&str>) -> TtsProvider {
    resolve(
        saved,
        TtsProvider::ALL.iter().map(|provider| provider.id()),
        Some(config.tts_provider.id()),
    )
    .and_then(|id| TtsProvider::from_id(&id))
    .unwrap_or(config.tts_provider)
}

/// Resolves the model, language and voice of `provider`; `load` reads a saved
/// value by key.
pub fn resolve_tts(
    config: &Config,
    provider: TtsProvider,
    catalog: Option<&Catalog>,
    load: impl Fn(&str) -> Option<String>,
) -> TtsChoice {
    let models = provider.models(catalog);
    let model = resolve(
        load(&tts_model_key(provider)).as_deref(),
        models.iter().map(|model| model.id.as_str()),
        provider.default_model(config),
    );
    let voices = provider.voices(config, catalog);
    let language = resolve_language(load(&tts_language_key(provider)).as_deref(), &voices);
    let voice = resolve_voice(
        &voices,
        &language,
        load(&tts_voice_key(provider)).as_deref(),
        provider.default_voice(config),
    );
    TtsChoice {
        provider,
        model,
        language,
        voice,
    }
}

/// The French name of a language code, for the filter menu.
pub fn language_label(code: &str) -> String {
    match code {
        ALL_LANGUAGES => "Toutes les langues".to_owned(),
        "fr" => "Français".to_owned(),
        "en" => "Anglais".to_owned(),
        "es" => "Espagnol".to_owned(),
        "it" => "Italien".to_owned(),
        "de" => "Allemand".to_owned(),
        "pt" => "Portugais".to_owned(),
        "nl" => "Néerlandais".to_owned(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::config::{DEFAULT_SCRIBE_MODEL, Model, parse_config};

    fn voice(id: &str, language: &str) -> Voice {
        Voice {
            id: id.into(),
            label: String::new(),
            language: language.into(),
            languages: Vec::new(),
        }
    }

    fn model(id: &str) -> Model {
        Model {
            id: id.into(),
            label: String::new(),
        }
    }

    fn voice_ids(list: Vec<Voice>) -> Vec<String> {
        list.into_iter().map(|v| v.id).collect()
    }

    fn saved(entries: &[(String, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
        let map: HashMap<String, String> = entries
            .iter()
            .map(|(key, value)| (key.clone(), (*value).to_owned()))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn keeps_the_saved_entry_while_it_is_listed() {
        let ids = ["a", "b"];
        assert_eq!(resolve(Some("b"), ids, None), Some("b".into()));
    }

    #[test]
    fn falls_back_when_the_saved_entry_disappeared() {
        let ids = ["scribe_v2_realtime", "scribe_v3_live"];
        assert_eq!(
            resolve(Some("gone"), ids, Some(DEFAULT_SCRIBE_MODEL)),
            Some("scribe_v3_live".into())
        );
        assert_eq!(resolve(Some("gone"), ["x", "y"], None), Some("x".into()));
        assert_eq!(
            resolve(None, ["x"], Some(DEFAULT_SCRIBE_MODEL)),
            Some("x".into())
        );
        assert_eq!(resolve(Some("a"), [], None), None);
    }

    #[test]
    fn french_comes_first_among_languages() {
        let voices = [
            voice("a", "en"),
            voice("b", "fr"),
            voice("c", "de"),
            voice("d", ""),
        ];
        assert_eq!(voice_languages(&voices), ["fr", "de", "en"]);
    }

    #[test]
    fn filters_voices_by_language() {
        let voices = [voice("a", "en"), voice("b", "fr"), voice("c", "FR")];
        assert_eq!(voice_ids(filter_voices(&voices, "fr")), ["b", "c"]);
        assert_eq!(
            voice_ids(filter_voices(&voices, ALL_LANGUAGES)),
            ["b", "c", "a"]
        );
        assert!(filter_voices(&voices, "it").is_empty());
    }

    #[test]
    fn the_language_filter_defaults_to_french() {
        let voices = [voice("a", "en"), voice("b", "fr")];
        assert_eq!(resolve_language(None, &voices), "fr");
        assert_eq!(resolve_language(Some("en"), &voices), "en");
        assert_eq!(resolve_language(Some("it"), &voices), "fr");
        assert_eq!(resolve_language(None, &[voice("a", "en")]), ALL_LANGUAGES);
    }

    #[test]
    fn keys_are_per_provider_and_versioned() {
        assert_eq!(
            stt_model_key(SttProvider::ElevenLabs),
            "voicemesh.stt.elevenlabs.model.v2"
        );
        assert_eq!(
            tts_model_key(TtsProvider::ElevenLabs),
            "voicemesh.tts.elevenlabs.model.v2"
        );
        assert_eq!(
            tts_language_key(TtsProvider::ElevenLabs),
            "voicemesh.tts.elevenlabs.language.v2"
        );
        assert_eq!(
            tts_voice_key(TtsProvider::Pocket),
            "voicemesh.tts.pocket.voice.v2"
        );
    }

    #[test]
    fn verified_languages_count_for_the_filter() {
        let mut bilingual = voice("a", "en");
        bilingual.languages = vec!["en".into(), "fr".into()];
        let voices = [bilingual, voice("b", "fr"), voice("c", "de")];
        assert_eq!(voice_languages(&voices), ["fr", "de", "en"]);
        assert_eq!(voice_ids(filter_voices(&voices, "fr")), ["b", "a"]);
        assert_eq!(voice_ids(filter_voices(&voices, "en")), ["a"]);
    }

    #[test]
    fn a_vanished_choice_falls_back_provider_then_model_then_voice() {
        let elevenlabs_config = |json: &str| parse_config(json).expect("valid configuration");
        let config = elevenlabs_config(
            r#"{"providers":{"elevenlabs":{"voice_id":"v2"}},"tts":{"provider":"elevenlabs"}}"#,
        );
        let mut bilingual = voice("v2", "en");
        bilingual.languages = vec!["en".into(), "fr".into()];
        let catalog = Catalog {
            models: vec![model("eleven_multilingual_v2"), model("eleven_flash_v2_5")],
            voices: vec![voice("v1", "fr"), bilingual, voice("v3", "de")],
        };
        let elevenlabs = TtsProvider::ElevenLabs;
        let load = saved(&[
            (TTS_PROVIDER_KEY.to_owned(), "azure"),
            (tts_model_key(elevenlabs), "gone"),
            (tts_voice_key(elevenlabs), "gone"),
        ]);

        let provider = resolve_tts_provider(&config, load(TTS_PROVIDER_KEY).as_deref());
        assert_eq!(provider, elevenlabs);
        let choice = resolve_tts(&config, provider, Some(&catalog), &load);
        assert_eq!(choice.model.as_deref(), Some("eleven_flash_v2_5"));
        assert_eq!(choice.language, "fr");
        assert_eq!(choice.voice.as_deref(), Some("v2"));

        let choice = resolve_tts(&config, provider, None, &load);
        assert_eq!(choice.model, None);
        assert_eq!(choice.language, ALL_LANGUAGES);
        assert_eq!(choice.voice, None);

        let config = elevenlabs_config(
            r#"{"providers":{"elevenlabs":{"model_id":"gone_too"}},"tts":{"provider":"elevenlabs"}}"#,
        );
        let choice = resolve_tts(&config, provider, Some(&catalog), &load);
        assert_eq!(choice.model.as_deref(), Some("eleven_multilingual_v2"));

        let pocket = TtsProvider::Pocket;
        let load = saved(&[
            (TTS_PROVIDER_KEY.to_owned(), "pocket"),
            (tts_voice_key(pocket), "gone"),
        ]);
        let provider = resolve_tts_provider(&config, load(TTS_PROVIDER_KEY).as_deref());
        assert_eq!(provider, pocket);
        let choice = resolve_tts(&config, provider, None, &load);
        assert_eq!(choice.model, None);
        assert_eq!(choice.language, "fr");
        assert_eq!(choice.voice.as_deref(), Some("estelle"));

        let load = saved(&[
            (STT_PROVIDER_KEY.to_owned(), "gone"),
            (stt_model_key(SttProvider::ElevenLabs), "gone"),
        ]);
        let choice = resolve_stt(&config, &load);
        assert_eq!(choice.provider, SttProvider::ElevenLabs);
        assert_eq!(choice.model.as_deref(), Some("scribe_v3_live"));
        let load = saved(&[(stt_model_key(SttProvider::ElevenLabs), "scribe_v2_realtime")]);
        let choice = resolve_stt(&config, &load);
        assert_eq!(choice.model.as_deref(), Some("scribe_v2_realtime"));
    }
}
