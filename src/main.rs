//! VoiceMesh, milestone 2: the microphone to the selected speech-to-text
//! connector, the committed text to an OpenAI-compatible LLM, and the reply
//! read aloud by the selected text-to-speech connector.

mod config;
mod config_fetch;
mod conversation;
mod elevenlabs;
mod http;
mod llm;
mod mel;
mod mic;
mod resample;
mod scribe;
mod settings;
mod stt;
mod timer;
mod tts;
mod turn;
mod ui;

fn main() {
    leptos::mount::mount_to_body(ui::App);
}
