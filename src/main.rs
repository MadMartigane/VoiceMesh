//! VoiceMesh, milestone 1: microphone to ElevenLabs Scribe v3 Live, with the
//! partial and committed transcripts on screen. No LLM and no TTS yet.

mod mic;
mod resample;
mod scribe;
mod settings;
mod token;
mod ui;

fn main() {
    leptos::mount::mount_to_body(ui::App);
}
