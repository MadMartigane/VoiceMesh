//! Persists the page's choices in `localStorage`, and resolves a saved choice
//! against the lists of the configuration.
//!
//! The ElevenLabs key typed in the page is stored in plain text (milestone 1,
//! `DECISIONS.md` D-2026-12-03-4); a key in `local/config.local.json` takes
//! precedence over it (D-2026-12-03-10). Encryption at rest comes with the admin
//! page (see `BRIEF.md`, "Clés API").

use leptos::prelude::window;

use crate::config::Voice;

/// The `localStorage` key holding the ElevenLabs API key typed in the page.
pub const API_KEY_STORAGE_KEY: &str = "voicemesh.elevenlabs.api_key.v1";

/// The selected LLM engine (its `id`).
pub const LLM_ENGINE_KEY: &str = "voicemesh.llm.engine.v1";

/// The selected Scribe model (its `model_id`).
pub const SCRIBE_MODEL_KEY: &str = "voicemesh.scribe.model.v1";

/// The selected TTS voice (its `id`).
pub const TTS_VOICE_KEY: &str = "voicemesh.tts.voice.v1";

/// The language filter of the voice menu.
pub const TTS_LANGUAGE_KEY: &str = "voicemesh.tts.language.v1";

/// The end-of-turn mode (`local` or `scribe`).
pub const TURN_MODE_KEY: &str = "voicemesh.turn.mode.v1";

/// The Scribe model used when the saved one has disappeared.
pub const FALLBACK_SCRIBE_MODEL: &str = "scribe_v3_live";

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

/// The languages present in `voices`, French first, then alphabetical.
pub fn voice_languages(voices: &[Voice]) -> Vec<String> {
    let mut languages: Vec<String> = voices
        .iter()
        .map(|voice| voice.language.trim().to_lowercase())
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
        .filter(|voice| {
            language == ALL_LANGUAGES || voice.language.trim().eq_ignore_ascii_case(language)
        })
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
    use super::*;

    fn voice(id: &str, language: &str) -> Voice {
        Voice {
            id: id.into(),
            label: String::new(),
            language: language.into(),
        }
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
            resolve(Some("gone"), ids, Some(FALLBACK_SCRIBE_MODEL)),
            Some("scribe_v3_live".into())
        );
        assert_eq!(resolve(Some("gone"), ["x", "y"], None), Some("x".into()));
        assert_eq!(
            resolve(None, ["x"], Some(FALLBACK_SCRIBE_MODEL)),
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
        let ids = |list: Vec<Voice>| list.into_iter().map(|v| v.id).collect::<Vec<_>>();
        assert_eq!(ids(filter_voices(&voices, "fr")), ["b", "c"]);
        assert_eq!(ids(filter_voices(&voices, ALL_LANGUAGES)), ["b", "c", "a"]);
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
}
