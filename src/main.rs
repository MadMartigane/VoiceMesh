//! VoiceMesh, milestone 2: microphone to ElevenLabs Scribe, the committed text
//! to an OpenAI-compatible LLM, and the reply read aloud by a TTS engine.

mod config;
mod config_fetch;
mod conversation;
mod http;
mod llm;
mod mel;
mod mic;
mod resample;
mod scribe;
mod settings;
mod timer;
mod token;
mod tts;
mod turn;
mod ui;

fn main() {
    leptos::mount::mount_to_body(ui::App);
}
