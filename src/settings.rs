//! Persists the ElevenLabs API key in `localStorage`.
//!
//! Milestone 1 stores the key in plain text. Encryption at rest comes with the
//! admin page (see `BRIEF.md`, "Clés API"); until then the key is only as safe
//! as the browser profile that holds it.

use leptos::prelude::window;

/// The `localStorage` key holding the ElevenLabs API key.
pub const API_KEY_STORAGE_KEY: &str = "voicemesh.elevenlabs.api_key.v1";

fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}

/// Loads the saved API key, or an empty string when none is stored or
/// `localStorage` is unavailable.
pub fn load_api_key() -> String {
    storage()
        .and_then(|storage| storage.get_item(API_KEY_STORAGE_KEY).ok().flatten())
        .unwrap_or_default()
}

/// Saves the API key, or removes it when `key` is blank. Silently skips the
/// write when `localStorage` is unavailable.
pub fn save_api_key(key: &str) {
    let Some(storage) = storage() else {
        return;
    };
    let key = key.trim();
    let _ = if key.is_empty() {
        storage.remove_item(API_KEY_STORAGE_KEY)
    } else {
        storage.set_item(API_KEY_STORAGE_KEY, key)
    };
}
