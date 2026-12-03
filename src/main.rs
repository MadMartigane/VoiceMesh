//! VoiceMesh, milestone 2: microphone to ElevenLabs Scribe, the committed text
//! to an OpenAI-compatible LLM, and the reply read aloud by a TTS engine.

// Temporary, removed later in this branch once the LLM, TTS and turn-taking are wired.
#![allow(dead_code)]

mod config;
mod conversation;
mod http;
mod llm;
mod mic;
mod resample;
mod scribe;
mod settings;
mod timer;
mod token;
mod tts;
mod ui;

fn main() {
    leptos::mount::mount_to_body(ui::App);
}
