//! Reads the LLM reply aloud with the selected TTS connector: Kyutai Pocket TTS
//! (`pocket-tts serve`, on Mad's machine) or ElevenLabs.
//!
//! Pocket TTS contract, checked in the `kyutai-labs/pocket-tts` repository on
//! 2026-12-03 (`pocket_tts/main.py`): `POST /tts` takes a multipart form with
//! `text` and an optional `voice_url` (a catalogue voice name such as `estelle`,
//! or a URL), and streams a WAV file (mono, signed 16-bit, the model's sample
//! rate, with a placeholder length because the stream is not seekable). The
//! server has no endpoint that lists its voices. Its CORS policy only allows
//! `http://localhost:3000` and kyutai.org, so the page reaches it through the
//! Trunk proxy `/pocket-tts` (see `Trunk.toml`).
//!
//! ElevenLabs contract: `POST
//! https://api.elevenlabs.io/v1/text-to-speech/{voice_id}/stream?output_format=pcm_24000`
//! with the `xi-api-key` header and the JSON body `{"text", "model_id"}`,
//! answered with headerless mono signed 16-bit little-endian PCM at 24 kHz, one
//! request per sentence like Pocket.
//!
//! The reply is cut into sentences as it streams from the LLM; each sentence is
//! synthesised in turn and its audio is scheduled as soon as it arrives.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use wasm_bindgen_futures::spawn_local;
use web_sys::{AudioBufferSourceNode, AudioContext, AudioScheduledSourceNode, FormData};

use crate::config::{DEFAULT_ELEVENLABS_MODEL, TtsProvider};
use crate::elevenlabs;
use crate::http::{self, Abort, Body};

/// Shortest piece cut at a sentence end; shorter ones wait for the next sentence.
const MIN_SENTENCE_CHARS: usize = 12;

/// Audio gathered before it is scheduled, in seconds (fewer, longer buffers).
const SCHEDULE_SECONDS: f64 = 0.2;

/// Margin before the first buffer of a reply starts, in seconds.
const START_MARGIN_SECONDS: f64 = 0.05;

/// Cuts streamed text into sentences.
#[derive(Default)]
pub struct SentenceSplitter {
    buffer: String,
    /// Bytes of `buffer` already searched for a sentence end: each push only
    /// reads the new text, so a long reply costs linear time.
    scanned: usize,
}

fn is_sentence_end(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…' | '\n')
}

impl SentenceSplitter {
    /// Adds text; returns the sentences that are complete.
    pub fn push(&mut self, text: &str) -> Vec<String> {
        self.buffer.push_str(text);
        let mut sentences = Vec::new();
        while let Some(end) = self.next_cut() {
            let sentence = clean_for_speech(&self.buffer[..end]);
            self.buffer.drain(..end);
            self.scanned = 0;
            if !sentence.is_empty() {
                sentences.push(sentence);
            }
        }
        sentences
    }

    /// The end of the first complete sentence after `scanned`, if any. A
    /// sentence ends at the punctuation followed by a space (so that "3.5" or
    /// "..." in progress is not cut), or at a newline.
    fn next_cut(&mut self) -> Option<usize> {
        let base = self.scanned;
        let mut chars = self.buffer[base..].char_indices().peekable();
        while let Some((offset, c)) = chars.next() {
            if !is_sentence_end(c) {
                continue;
            }
            let index = base + offset;
            let next = chars.peek().map(|(_, c)| *c);
            if c != '\n' && next.is_none() {
                // The character that decides has not arrived: look here again.
                self.scanned = index;
                return None;
            }
            let ends = c == '\n' || next.is_some_and(char::is_whitespace);
            let end = index + c.len_utf8();
            if ends && self.buffer[..end].trim().chars().count() >= MIN_SENTENCE_CHARS {
                return Some(end);
            }
        }
        self.scanned = self.buffer.len();
        None
    }

    /// The text left at the end of the reply.
    pub fn flush(&mut self) -> Option<String> {
        self.scanned = 0;
        let rest = clean_for_speech(&std::mem::take(&mut self.buffer));
        (!rest.is_empty()).then_some(rest)
    }
}

/// Removes Markdown marks that a voice would read out, and folds whitespace.
pub fn clean_for_speech(text: &str) -> String {
    let stripped: String = text
        .chars()
        .filter(|c| !matches!(c, '*' | '#' | '`' | '_' | '~' | '|'))
        .collect();
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Converts the whole frames (`2 * channels` bytes) at the start of `buffer` to
/// mono floats, drains them and leaves the incomplete remainder.
fn decode_pcm16(buffer: &mut Vec<u8>, channels: usize) -> Vec<f32> {
    let frame = 2 * channels;
    let usable = buffer.len() / frame * frame;
    let samples = buffer[..usable]
        .chunks_exact(frame)
        .map(|frame| {
            // Mono mix of the frame.
            let sum: f32 = frame
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0)
                .sum();
            #[allow(clippy::cast_precision_loss)]
            {
                sum / channels as f32
            }
        })
        .collect();
    buffer.drain(..usable);
    samples
}

/// Decodes a headerless mono 16-bit little-endian PCM stream (ElevenLabs `pcm_*`
/// formats), chunk by chunk; an odd byte waits for the next chunk.
pub struct PcmStream {
    sample_rate: u32,
    buffer: Vec<u8>,
}

impl PcmStream {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            buffer: Vec::new(),
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Feeds bytes; returns the samples (-1.0 to 1.0) decoded so far.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<f32> {
        self.buffer.extend_from_slice(bytes);
        decode_pcm16(&mut self.buffer, 1)
    }
}

/// What a sentence is synthesised with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TtsSettings {
    pub provider: TtsProvider,
    /// Pocket TTS base URL.
    pub base_url: String,
    /// The ElevenLabs key, empty when none.
    pub api_key: String,
    /// The TTS model id (ElevenLabs).
    pub model: Option<String>,
    /// The voice id (a Pocket catalogue name or an ElevenLabs `voice_id`).
    pub voice: Option<String>,
}

/// Format of the PCM in a WAV stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WavFormat {
    pub sample_rate: u32,
    pub channels: u16,
}

/// Decodes a streamed WAV file (16-bit PCM) into float samples, chunk by chunk.
#[derive(Default)]
pub struct WavStream {
    buffer: Vec<u8>,
    format: Option<WavFormat>,
    in_data: bool,
}

/// Why a WAV stream cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WavError(pub String);

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

impl WavStream {
    pub fn format(&self) -> Option<WavFormat> {
        self.format
    }

    /// Feeds bytes; returns the mono samples (-1.0 to 1.0) decoded so far.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<f32>, WavError> {
        self.buffer.extend_from_slice(bytes);
        if !self.in_data {
            self.parse_header()?;
            if !self.in_data {
                return Ok(Vec::new());
            }
        }
        let channels = usize::from(self.format.map_or(1, |f| f.channels.max(1)));
        Ok(decode_pcm16(&mut self.buffer, channels))
    }

    fn parse_header(&mut self) -> Result<(), WavError> {
        if self.buffer.len() < 12 {
            return Ok(());
        }
        if &self.buffer[0..4] != b"RIFF" || &self.buffer[8..12] != b"WAVE" {
            return Err(WavError("pas un fichier WAV".to_owned()));
        }
        let mut at = 12;
        loop {
            if self.buffer.len() < at + 8 {
                return Ok(());
            }
            let id = &self.buffer[at..at + 4];
            let size = u32_at(&self.buffer, at + 4) as usize;
            if id == b"data" {
                if self.format.is_none() {
                    return Err(WavError("bloc fmt manquant".to_owned()));
                }
                // The length is a placeholder in a streamed file: read to the end.
                self.buffer.drain(..at + 8);
                self.in_data = true;
                return Ok(());
            }
            if self.buffer.len() < at + 8 + size {
                return Ok(());
            }
            if id == b"fmt " {
                let body = at + 8;
                if size < 16 {
                    return Err(WavError("bloc fmt trop court".to_owned()));
                }
                let audio_format = u16_at(&self.buffer, body);
                let channels = u16_at(&self.buffer, body + 2);
                let sample_rate = u32_at(&self.buffer, body + 4);
                let bits = u16_at(&self.buffer, body + 14);
                if audio_format != 1 || bits != 16 || channels == 0 || sample_rate == 0 {
                    return Err(WavError(format!(
                        "format WAV non pris en charge ({audio_format}, {bits} bits)"
                    )));
                }
                self.format = Some(WavFormat {
                    sample_rate,
                    channels,
                });
            }
            // Chunks are padded to an even size.
            at += 8 + size + (size & 1);
        }
    }
}

/// Plays float buffers back to back on an output `AudioContext`.
pub struct Player {
    context: AudioContext,
    sources: RefCell<Vec<(AudioBufferSourceNode, f64)>>,
    next_start: Cell<f64>,
}

impl Player {
    /// Create it inside a click handler: the browser needs a user gesture to
    /// start audio.
    pub fn new() -> Option<Self> {
        let context = AudioContext::new().ok()?;
        let _ = context.resume();
        Some(Self {
            context,
            sources: RefCell::new(Vec::new()),
            next_start: Cell::new(0.0),
        })
    }

    /// Resumes the context (call it from a user gesture).
    pub fn resume(&self) {
        let _ = self.context.resume();
    }

    /// Schedules `samples` right after what is already scheduled.
    pub fn schedule(&self, samples: &[f32], sample_rate: u32) {
        if samples.is_empty() {
            return;
        }
        let now = self.context.current_time();
        self.sources.borrow_mut().retain(|(_, end)| *end > now);
        #[allow(clippy::cast_possible_truncation)]
        let Ok(buffer) = self
            .context
            .create_buffer(1, samples.len() as u32, sample_rate as f32)
        else {
            return;
        };
        if buffer.copy_to_channel(samples, 0).is_err() {
            return;
        }
        let Ok(source) = self.context.create_buffer_source() else {
            return;
        };
        source.set_buffer(Some(&buffer));
        if source
            .connect_with_audio_node(&self.context.destination())
            .is_err()
        {
            return;
        }
        let start = self.next_start.get().max(now + START_MARGIN_SECONDS);
        if source.start_with_when(start).is_err() {
            return;
        }
        let end = start + buffer.duration();
        self.next_start.set(end);
        self.sources.borrow_mut().push((source, end));
    }

    /// True while scheduled audio has not finished.
    pub fn is_playing(&self) -> bool {
        self.next_start.get() > self.context.current_time()
    }

    /// Cuts the sound at once (barge-in, Stop).
    pub fn stop(&self) {
        for (source, _) in self.sources.borrow_mut().drain(..) {
            let _ = AudioScheduledSourceNode::stop(&source);
            let _ = source.disconnect();
        }
        self.next_start.set(0.0);
    }
}

/// Receives a readable synthesis error.
type ErrorHandler = Box<dyn Fn(String)>;

/// Synthesises sentences one after the other and plays them.
pub struct Speaker {
    player: Player,
    queue: RefCell<VecDeque<String>>,
    busy: Cell<bool>,
    generation: Cell<u32>,
    abort: RefCell<Option<Abort>>,
    /// What the next sentence is synthesised with; the sentence being played
    /// keeps its settings.
    settings: RefCell<TtsSettings>,
    /// Reports a synthesis error (shown on the page).
    on_error: RefCell<Option<ErrorHandler>>,
}

impl Speaker {
    pub fn new(player: Player) -> Rc<Self> {
        Rc::new(Self {
            player,
            queue: RefCell::new(VecDeque::new()),
            busy: Cell::new(false),
            generation: Cell::new(0),
            abort: RefCell::new(None),
            settings: RefCell::new(TtsSettings::default()),
            on_error: RefCell::new(None),
        })
    }

    pub fn player(&self) -> &Player {
        &self.player
    }

    /// Sets the connector, key, model and voice of the next sentences.
    pub fn configure(&self, mut settings: TtsSettings) {
        settings.base_url = settings.base_url.trim_end_matches('/').to_owned();
        *self.settings.borrow_mut() = settings;
    }

    pub fn set_on_error(&self, on_error: impl Fn(String) + 'static) {
        *self.on_error.borrow_mut() = Some(Box::new(on_error));
    }

    /// True while a sentence is synthesised, waiting or playing.
    pub fn is_active(&self) -> bool {
        self.busy.get() || !self.queue.borrow().is_empty() || self.player.is_playing()
    }

    /// Queues a sentence and starts the synthesis if idle.
    pub fn say(self: &Rc<Self>, sentence: String) {
        self.queue.borrow_mut().push_back(sentence);
        if !self.busy.get() {
            self.busy.set(true);
            let speaker = Rc::clone(self);
            spawn_local(async move { speaker.run().await });
        }
    }

    /// Stops everything: queued sentences, the synthesis in flight, the sound.
    pub fn stop(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.queue.borrow_mut().clear();
        if let Some(abort) = self.abort.borrow_mut().take() {
            abort.abort();
        }
        self.player.stop();
    }

    async fn run(self: Rc<Self>) {
        let generation = self.generation.get();
        loop {
            if self.generation.get() != generation {
                break;
            }
            let Some(sentence) = self.queue.borrow_mut().pop_front() else {
                break;
            };
            if let Err(error) = self.synthesise(&sentence, generation).await
                && self.generation.get() == generation
            {
                self.stop();
                if let Some(on_error) = self.on_error.borrow().as_ref() {
                    on_error(error);
                }
                break;
            }
        }
        self.busy.set(false);
        // A sentence queued after a stop, while this loop was ending.
        if !self.queue.borrow().is_empty() {
            self.busy.set(true);
            let speaker = Rc::clone(&self);
            spawn_local(async move { speaker.run().await });
        }
    }

    async fn synthesise(&self, sentence: &str, generation: u32) -> Result<(), String> {
        let settings = self.settings.borrow().clone();
        let (url, headers, body, mut decoder) = match settings.provider {
            TtsProvider::Pocket => {
                let form = FormData::new().map_err(|_| "formulaire impossible".to_owned())?;
                form.append_with_str("text", sentence)
                    .map_err(|_| "formulaire impossible".to_owned())?;
                if let Some(voice) = settings.voice.as_deref() {
                    form.append_with_str("voice_url", voice)
                        .map_err(|_| "formulaire impossible".to_owned())?;
                }
                (
                    format!("{}/tts", settings.base_url),
                    Vec::new(),
                    Body::Form(form),
                    Decoder::Wav(WavStream::default()),
                )
            }
            TtsProvider::ElevenLabs => {
                let api_key = settings.api_key.trim();
                if api_key.is_empty() {
                    return Err("TTS ElevenLabs : aucune clé (providers.elevenlabs.api_key ou champ « Clé ElevenLabs »)".to_owned());
                }
                let voice = settings
                    .voice
                    .as_deref()
                    .ok_or_else(|| "TTS ElevenLabs : aucune voix choisie".to_owned())?;
                let model = settings
                    .model
                    .as_deref()
                    .unwrap_or(DEFAULT_ELEVENLABS_MODEL);
                (
                    elevenlabs::tts_stream_url(voice),
                    vec![(elevenlabs::API_KEY_HEADER, api_key)],
                    Body::Json(elevenlabs::tts_body(sentence, model)),
                    Decoder::Pcm(PcmStream::new(elevenlabs::TTS_SAMPLE_RATE)),
                )
            }
        };
        let abort = Abort::new().ok_or_else(|| "annulation indisponible".to_owned())?;
        let signal = abort.signal();
        *self.abort.borrow_mut() = Some(abort);
        let mut pending: Vec<f32> = Vec::new();
        let mut failure = None;
        let result = http::post_stream(&url, &headers, body, &signal, |bytes| {
            if self.generation.get() != generation {
                return false;
            }
            match decoder.feed(bytes) {
                Ok(samples) => {
                    pending.extend(samples);
                    if let Some(sample_rate) = decoder.sample_rate() {
                        let threshold = f64::from(sample_rate) * SCHEDULE_SECONDS;
                        #[allow(clippy::cast_precision_loss)]
                        if pending.len() as f64 >= threshold {
                            self.player.schedule(&pending, sample_rate);
                            pending.clear();
                        }
                    }
                    true
                }
                Err(error) => {
                    failure = Some(error.0);
                    false
                }
            }
        })
        .await;
        self.abort.borrow_mut().take();
        if self.generation.get() != generation {
            return Ok(());
        }
        if let Some(failure) = failure {
            return Err(format!("TTS : {failure}"));
        }
        match result {
            Ok(()) => {
                if let Some(sample_rate) = decoder.sample_rate() {
                    self.player.schedule(&pending, sample_rate);
                }
                Ok(())
            }
            Err(http::FetchError::Aborted) => Ok(()),
            Err(error) => Err(format!("TTS ({url}) : {error}")),
        }
    }
}

/// The decoder of the audio a connector streams back.
enum Decoder {
    Wav(WavStream),
    Pcm(PcmStream),
}

impl Decoder {
    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<f32>, WavError> {
        match self {
            Self::Wav(wav) => wav.feed(bytes),
            Self::Pcm(pcm) => Ok(pcm.feed(bytes)),
        }
    }

    fn sample_rate(&self) -> Option<u32> {
        match self {
            Self::Wav(wav) => wav.format().map(|format| format.sample_rate),
            Self::Pcm(pcm) => Some(pcm.sample_rate()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_header(sample_rate: u32, channels: u16, extra_chunk: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&channels.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&(sample_rate * 2 * u32::from(channels)).to_le_bytes());
        bytes.extend_from_slice(&(2 * channels).to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        if extra_chunk {
            bytes.extend_from_slice(b"LIST");
            bytes.extend_from_slice(&3u32.to_le_bytes());
            bytes.extend_from_slice(&[1, 2, 3, 0]);
        }
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes
    }

    #[test]
    fn decodes_a_streamed_wav_split_anywhere() {
        let mut bytes = wav_header(24_000, 1, true);
        for sample in [0i16, 16_384, -16_384, i16::MAX] {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let mut stream = WavStream::default();
        let mut samples = Vec::new();
        for chunk in bytes.chunks(3) {
            samples.extend(stream.feed(chunk).expect("valid"));
        }
        assert_eq!(
            stream.format(),
            Some(WavFormat {
                sample_rate: 24_000,
                channels: 1
            })
        );
        assert_eq!(samples.len(), 4);
        assert_eq!(samples[1], 0.5);
        assert_eq!(samples[2], -0.5);
    }

    #[test]
    fn mixes_stereo_to_mono() {
        let mut bytes = wav_header(16_000, 2, false);
        for sample in [16_384i16, 0] {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let samples = WavStream::default().feed(&bytes).expect("valid");
        assert_eq!(samples, [0.25]);
    }

    #[test]
    fn rejects_what_is_not_a_wav() {
        assert!(WavStream::default().feed(b"{\"detail\":\"oops\"}").is_err());
    }

    #[test]
    fn cuts_sentences_as_text_streams() {
        let mut splitter = SentenceSplitter::default();
        let mut sentences = Vec::new();
        for piece in [
            "Bonjour, je suis là. ",
            "Il fait 3",
            ".5 degrés",
            " dehors ! Et toi",
            " ?",
        ] {
            sentences.extend(splitter.push(piece));
        }
        assert_eq!(
            sentences,
            ["Bonjour, je suis là.", "Il fait 3.5 degrés dehors !"]
        );
        assert_eq!(splitter.flush(), Some("Et toi ?".into()));
        assert_eq!(splitter.flush(), None);
    }

    #[test]
    fn the_cuts_do_not_depend_on_how_the_text_arrives() {
        let text = "Première phrase assez longue. Ok. Puis une question ?\nUne liste\n\
                    sans point final, 3.5 et … encore ! Fin";
        let mut whole = SentenceSplitter::default();
        let mut expected = whole.push(text);
        expected.extend(whole.flush());
        for size in [1, 2, 3, 7] {
            let chars: Vec<char> = text.chars().collect();
            let mut splitter = SentenceSplitter::default();
            let mut sentences = Vec::new();
            for piece in chars.chunks(size) {
                sentences.extend(splitter.push(&piece.iter().collect::<String>()));
            }
            sentences.extend(splitter.flush());
            assert_eq!(sentences, expected, "pieces of {size} characters");
        }
        assert_eq!(
            expected,
            [
                "Première phrase assez longue.",
                "Ok. Puis une question ?",
                "Une liste sans point final, 3.5 et …",
                "encore ! Fin"
            ]
        );
    }

    #[test]
    fn short_sentences_wait_for_the_next_one() {
        let mut splitter = SentenceSplitter::default();
        assert!(splitter.push("Oui. ").is_empty());
        assert_eq!(
            splitter.push("Bien sûr, avec plaisir. "),
            ["Oui. Bien sûr, avec plaisir."]
        );
    }

    #[test]
    fn markdown_marks_are_not_read() {
        assert_eq!(
            clean_for_speech("**Gras** et `code`\n# Titre"),
            "Gras et code Titre"
        );
    }

    #[test]
    fn decodes_raw_pcm_split_anywhere() {
        let samples = [0_i16, 16_384, -16_384, i16::MAX, i16::MIN];
        let bytes: Vec<u8> = samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let expected = [0.0, 0.5, -0.5, 32767.0 / 32768.0, -1.0];
        for size in [1, 2, 3, 5, 7] {
            let mut stream = PcmStream::new(24_000);
            let decoded: Vec<f32> = bytes
                .chunks(size)
                .flat_map(|chunk| stream.feed(chunk))
                .collect();
            assert_eq!(decoded, expected, "pieces of {size} bytes");
        }
        let mut stream = PcmStream::new(24_000);
        assert_eq!(stream.sample_rate(), 24_000);
        assert!(stream.feed(&bytes[..1]).is_empty());
        assert_eq!(stream.feed(&bytes[1..2]), [0.0]);
    }
}
