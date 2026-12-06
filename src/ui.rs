//! The page: configuration status, menus (LLM engine, STT provider and model,
//! TTS provider, model, voice language and voice), API key, Start/Stop,
//! connection status, level meter, the live subtitle, the conversation, and
//! the silence-to-text chrono.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use crate::config::{Auth, Catalog, Config, Model, SttProvider, TtsProvider, Voice};
use crate::config_fetch::{self, ConfigSource};
use crate::conversation::{Conversation, ConversationSignals, TurnRequest, Who};
use crate::elevenlabs::{self, ApiError};
use crate::llm;
use crate::mic::{self, Mic};
use crate::settings::{self, SttChoice, TtsChoice};
use crate::stt::{CommitStrategy, SttEvent, SttSession};
use crate::timer::{self, Timeout};
use crate::tts::{Player, Speaker, TtsSettings};
use crate::turn::{EndReason, FRAME_SAMPLES, TurnAction, TurnDetector, TurnModels, TurnParams};

/// Level (RMS, 0.0 to 1.0) above which a 100 ms chunk counts as speech for the chrono.
const VOICE_LEVEL: f32 = 0.02;

/// Audio chunks kept while the session starts (50 chunks = 5 s).
const MAX_BACKLOG: usize = 50;

/// Samples per chunk sent to Scribe: 100 ms at 16 kHz.
const CHUNK_SAMPLES: usize = 1_600;

/// How long Stop waits for the `committed_transcript` of the last segment.
const STOP_TIMEOUT_MS: u32 = 3_000;

/// Who decides the end of a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TurnMode {
    /// Local VAD (Silero) and Pipecat Smart Turn v3; Scribe commits manually.
    Local,
    /// Scribe's server VAD (milestone 1, the fallback).
    Scribe,
}

impl TurnMode {
    fn id(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Scribe => "scribe",
        }
    }

    fn from_id(id: &str) -> Self {
        if id == "scribe" {
            Self::Scribe
        } else {
            Self::Local
        }
    }
}

/// Where the local turn-taking models stand.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ModelsStatus {
    NotLoaded,
    Loading,
    Ready,
    Failed(String),
}

/// The loaded models, shared by the sessions.
type SharedModels = Rc<RefCell<Option<Rc<RefCell<TurnModels>>>>>;

/// Where the connection stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    Idle,
    OpeningMic,
    Connecting {
        provider: &'static str,
    },
    WaitingSession,
    Connected {
        session_id: String,
    },
    /// Stop was pressed: the last segment is committed, waiting for its text.
    Stopping,
    Closed(String),
    Failed(String),
}

impl Status {
    /// True while a session is starting or running.
    fn is_active(&self) -> bool {
        !matches!(self, Self::Idle | Self::Closed(_) | Self::Failed(_))
    }

    fn label(&self) -> String {
        match self {
            Self::Idle => "Inactif".to_owned(),
            Self::OpeningMic => "Ouverture du micro…".to_owned(),
            Self::Connecting { provider } => format!("Connexion à {provider}…"),
            Self::WaitingSession => "Connexion ouverte, attente de la session…".to_owned(),
            Self::Connected { session_id } => format!("Connecté (session {session_id})"),
            Self::Stopping => "Arrêt : validation du dernier segment…".to_owned(),
            Self::Closed(reason) => format!("Connexion fermée : {reason}"),
            Self::Failed(reason) => format!("Erreur : {reason}"),
        }
    }
}

/// A message about the API key, shown under the key field.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Notice {
    ok: bool,
    text: String,
}

/// The API lists of a connector, loaded on demand and kept for the page session.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Listing {
    Loading,
    Ready(Catalog),
    Failed(String),
}

/// The catalog of `provider`, once its lists are loaded.
fn ready(catalogs: &HashMap<TtsProvider, Listing>, provider: TtsProvider) -> Option<&Catalog> {
    match catalogs.get(&provider) {
        Some(Listing::Ready(catalog)) => Some(catalog),
        _ => None,
    }
}

/// The reactive state of the page.
#[derive(Clone, Copy)]
struct UiState {
    config: RwSignal<Config>,
    config_source: RwSignal<ConfigSource>,
    /// The raw JSON the proxy served, edited in the configuration editor.
    config_text: RwSignal<String>,
    /// The last text loaded from or saved to the proxy, used to detect unsaved edits.
    config_baseline: RwSignal<String>,
    config_notice: RwSignal<Option<Notice>>,
    config_saving: RwSignal<bool>,
    stt: RwSignal<SttChoice>,
    llm_engine: RwSignal<Option<String>>,
    tts: RwSignal<TtsChoice>,
    /// The API lists of the TTS connectors that discover them.
    catalogs: RwSignal<HashMap<TtsProvider, Listing>>,
    turn_mode: RwSignal<TurnMode>,
    models_status: RwSignal<ModelsStatus>,
    /// The end-of-turn mode of the running session, and the last Smart Turn result.
    turn_info: RwSignal<String>,
    api_key: RwSignal<String>,
    notice: RwSignal<Option<Notice>>,
    testing: RwSignal<bool>,
    status: RwSignal<Status>,
    level: RwSignal<f32>,
    partial: RwSignal<String>,
    conversation: ConversationSignals,
    chrono_ms: RwSignal<Option<u32>>,
}

impl UiState {
    fn new() -> Self {
        Self {
            config: RwSignal::new(Config::default()),
            config_source: RwSignal::new(ConfigSource::Loading),
            config_text: RwSignal::new(String::new()),
            config_baseline: RwSignal::new(String::new()),
            config_notice: RwSignal::new(None),
            config_saving: RwSignal::new(false),
            stt: RwSignal::new(SttChoice::default()),
            llm_engine: RwSignal::new(None),
            tts: RwSignal::new(TtsChoice::default()),
            catalogs: RwSignal::new(HashMap::new()),
            turn_mode: RwSignal::new(TurnMode::from_id(
                &settings::load(settings::TURN_MODE_KEY).unwrap_or_default(),
            )),
            models_status: RwSignal::new(ModelsStatus::NotLoaded),
            turn_info: RwSignal::new(String::new()),
            api_key: RwSignal::new(settings::load_api_key()),
            notice: RwSignal::new(None),
            testing: RwSignal::new(false),
            status: RwSignal::new(Status::Idle),
            level: RwSignal::new(0.0),
            partial: RwSignal::new(String::new()),
            conversation: ConversationSignals::new(),
            chrono_ms: RwSignal::new(None),
        }
    }

    /// Applies a freshly loaded configuration and restores the saved choices.
    fn apply_config(&self, config: Config, source: ConfigSource) {
        let engines = config.llm_engines.iter().map(|engine| engine.id.as_str());
        self.llm_engine.set(settings::resolve(
            settings::load(settings::LLM_ENGINE_KEY).as_deref(),
            engines,
            None,
        ));
        self.config.set(config);
        self.config_source.set(source);
        self.resolve_stt();
        self.resolve_tts();
    }

    /// Resolves the STT provider and model from the saved choices.
    fn resolve_stt(&self) {
        let choice = self
            .config
            .with_untracked(|config| settings::resolve_stt(config, settings::load));
        self.stt.set(choice);
    }

    /// Resolves the TTS provider, model, language and voice from the saved
    /// choices, and starts the discovery of the provider's lists when needed.
    fn resolve_tts(&self) {
        let provider = self.config.with_untracked(|config| {
            settings::resolve_tts_provider(
                config,
                settings::load(settings::TTS_PROVIDER_KEY).as_deref(),
            )
        });
        let choice = self.config.with_untracked(|config| {
            self.catalogs.with_untracked(|catalogs| {
                settings::resolve_tts(config, provider, ready(catalogs, provider), settings::load)
            })
        });
        self.tts.set(choice);
        let discovered = self
            .catalogs
            .with_untracked(|catalogs| catalogs.contains_key(&provider));
        if provider.discovers_lists() && !discovered {
            spawn_local(load_catalog(*self, provider, false));
        }
    }

    /// What the speaker synthesises with now; reads the signals it depends on.
    fn tts_settings(&self) -> TtsSettings {
        let choice = self.tts.get();
        let provider = choice.provider;
        let (base_url, default_model) = self.config.with(|config| {
            (
                config.tts_base_url.clone(),
                provider.default_model(config).map(str::to_owned),
            )
        });
        let api_key = match provider.auth() {
            Auth::None => String::new(),
            Auth::ApiKeyHeader | Auth::SingleUseToken => self.effective_api_key(),
        };
        TtsSettings {
            provider,
            base_url,
            api_key,
            model: choice.model.or(default_model),
            voice: choice.voice,
        }
    }

    /// The ElevenLabs key to use: the configuration's, else the one typed in the page;
    /// reads the signals it depends on.
    fn effective_api_key(&self) -> String {
        self.config
            .with(|config| config.elevenlabs_api_key.clone())
            .unwrap_or_else(|| self.api_key.get())
    }

    /// What the next LLM turn needs: the selected engine and the configured prompt.
    fn turn_request(&self) -> TurnRequest {
        self.config.with_untracked(|config| {
            let selected = self.llm_engine.get_untracked();
            TurnRequest {
                engine: config
                    .llm_engines
                    .iter()
                    .find(|engine| Some(&engine.id) == selected.as_ref())
                    .cloned(),
                system_prompt: config
                    .system_prompt
                    .clone()
                    .unwrap_or_else(|| llm::DEFAULT_SYSTEM_PROMPT.to_owned()),
                timeout_secs: config.llm_timeout_secs,
            }
        })
    }

    fn reset_run(&self) {
        self.level.set(0.0);
        self.partial.set(String::new());
        self.chrono_ms.set(None);
    }
}

/// The voices of the selected TTS provider, from the code or its catalog.
fn tts_voices(state: UiState) -> Vec<Voice> {
    let provider = state.tts.with(|tts| tts.provider);
    state.config.with(|config| {
        state
            .catalogs
            .with(|catalogs| provider.voices(config, ready(catalogs, provider)))
    })
}

/// The models of the selected TTS provider.
fn tts_models(state: UiState) -> Vec<Model> {
    let provider = state.tts.with(|tts| tts.provider);
    state
        .catalogs
        .with(|catalogs| provider.models(ready(catalogs, provider)))
}

/// Reads the discovery state of the selected TTS provider without copying it.
fn with_tts_listing<R>(state: UiState, read: impl FnOnce(Option<&Listing>) -> R) -> R {
    let provider = state.tts.with(|tts| tts.provider);
    state
        .catalogs
        .with(|catalogs| read(catalogs.get(&provider)))
}

/// Everything a running session owns. Browser handles live here, outside the
/// signals, because they are not thread-safe.
struct Session {
    conversation: Rc<Conversation>,
    active: Cell<bool>,
    ready: Cell<bool>,
    mic: RefCell<Option<Mic>>,
    stt: RefCell<Option<SttSession>>,
    backlog: RefCell<VecDeque<Vec<u8>>>,
    /// 16 kHz samples not yet sent, less than one chunk.
    pending: RefCell<Vec<f32>>,
    last_voice_ms: Cell<Option<f64>>,
    /// True when Scribe has shown partial text that is not committed yet.
    uncommitted: Cell<bool>,
    /// True when the microphone heard something since the last commit.
    voiced: Cell<bool>,
    /// The delay of Stop, while it waits for the last `committed_transcript`.
    stop_timeout: RefCell<Option<Timeout>>,
    /// The local turn-taking, when this session uses it.
    local_turn: RefCell<Option<LocalTurn>>,
}

/// The local turn-taking of a session.
struct LocalTurn {
    models: Rc<RefCell<TurnModels>>,
    detector: TurnDetector,
    /// Samples waiting for a full VAD frame.
    frame: Vec<f32>,
}

impl Session {
    fn new(conversation: Rc<Conversation>) -> Rc<Self> {
        Rc::new(Self {
            conversation,
            active: Cell::new(true),
            ready: Cell::new(false),
            mic: RefCell::new(None),
            stt: RefCell::new(None),
            backlog: RefCell::new(VecDeque::new()),
            pending: RefCell::new(Vec::new()),
            last_voice_ms: Cell::new(None),
            uncommitted: Cell::new(false),
            voiced: Cell::new(false),
            stop_timeout: RefCell::new(None),
            local_turn: RefCell::new(None),
        })
    }

    /// Sends a chunk now, or keeps it until `session_started`.
    fn push_audio(&self, chunk: Vec<u8>) {
        if self.ready.get()
            && let Some(stt) = self.stt.borrow().as_ref()
        {
            stt.send_audio(&chunk);
            return;
        }
        let mut backlog = self.backlog.borrow_mut();
        if backlog.len() >= MAX_BACKLOG {
            backlog.pop_front();
        }
        backlog.push_back(chunk);
    }

    /// Marks the session ready and sends the chunks captured meanwhile.
    fn mark_ready(&self) {
        self.ready.set(true);
        if let Some(stt) = self.stt.borrow().as_ref() {
            for chunk in self.backlog.borrow_mut().drain(..) {
                stt.send_audio(&chunk);
            }
        }
    }

    /// Releases the microphone only; the socket stays open.
    fn stop_mic(&self) {
        if let Some(mic) = self.mic.borrow_mut().take() {
            mic.stop();
        }
    }

    /// Ends the segment with what is left (the samples of the last, incomplete
    /// chunk): `commit: true` in a manual session, trailing silence for the
    /// server's VAD in a vad session (`scribe::final_messages`).
    fn commit_pending(&self) -> bool {
        let pending: Vec<f32> = self.pending.borrow_mut().drain(..).collect();
        self.ready.get()
            && self
                .stt
                .borrow()
                .as_ref()
                .is_some_and(|stt| stt.finish_segment(&mic::to_pcm16(&pending)))
    }

    /// Releases the microphone and the socket. Safe to call twice.
    fn shutdown(&self) {
        self.active.set(false);
        self.ready.set(false);
        if let Some(timeout) = self.stop_timeout.borrow_mut().take() {
            timeout.cancel();
        }
        self.stop_mic();
        if let Some(stt) = self.stt.borrow_mut().take() {
            stt.close();
        }
        self.backlog.borrow_mut().clear();
        self.pending.borrow_mut().clear();
    }

    /// Shuts down once the current JavaScript callback has returned: a browser
    /// closure must not be dropped while it is running.
    fn shutdown_later(self: &Rc<Self>) {
        let session = Rc::clone(self);
        spawn_local(async move { session.shutdown() });
    }
}

fn now_ms() -> f64 {
    window()
        .performance()
        .map_or(0.0, |performance| performance.now())
}

/// Handles 16 kHz samples from the microphone: groups them into 100 ms chunks
/// for Scribe, and feeds the local turn-taking.
fn on_samples(state: UiState, session: &Rc<Session>, samples: &[f32]) {
    {
        let mut pending = session.pending.borrow_mut();
        pending.extend_from_slice(samples);
        while pending.len() >= CHUNK_SAMPLES {
            let chunk: Vec<f32> = pending.drain(..CHUNK_SAMPLES).collect();
            let level = mic::rms_level(&chunk);
            state.level.set(level.min(1.0));
            if level > VOICE_LEVEL {
                session.last_voice_ms.set(Some(now_ms()));
                session.voiced.set(true);
            }
            session.push_audio(mic::to_pcm16(&chunk));
        }
    }
    match run_local_turn(session, samples) {
        Ok(actions) => {
            for action in actions {
                on_turn_action(state, session, action);
            }
        }
        Err(error) => {
            // Without the VAD no turn would ever start or end: stop the session
            // and say how to go on, rather than go on deaf.
            session.local_turn.borrow_mut().take();
            let session = Rc::clone(session);
            // Out of the audio callback: shutting down drops its closure.
            spawn_local(async move {
                fail(
                    state,
                    &session,
                    format!(
                        "VAD local en erreur ({error}) ; choisis « Repli : VAD de Scribe » puis Démarrer"
                    ),
                );
            });
        }
    }
}

/// Runs the VAD on every full frame; returns what the detector asks for, or
/// the VAD's error.
fn run_local_turn(session: &Session, samples: &[f32]) -> Result<Vec<TurnAction>, String> {
    let mut local = session.local_turn.borrow_mut();
    let Some(local) = local.as_mut() else {
        return Ok(Vec::new());
    };
    local.frame.extend_from_slice(samples);
    let mut actions = Vec::new();
    while local.frame.len() >= FRAME_SAMPLES {
        let frame: Vec<f32> = local.frame.drain(..FRAME_SAMPLES).collect();
        let probability = local
            .models
            .borrow_mut()
            .vad
            .probability(&frame)
            .map_err(|error| error.to_string())?;
        if let Some(action) = local.detector.push(&frame, probability) {
            actions.push(action);
        }
    }
    Ok(actions)
}

/// Acts on the local turn-taking: barge-in, Smart Turn, commit.
fn on_turn_action(state: UiState, session: &Rc<Session>, action: TurnAction) {
    match action {
        TurnAction::SpeechStarted => {
            // Barge-in: the user speaks during a reply.
            if session.conversation.is_busy() {
                session.conversation.interrupt();
            }
        }
        TurnAction::CheckTurn => {
            let session = Rc::clone(session);
            // Out of the audio callback; Smart Turn runs on the main thread.
            spawn_local(async move { check_turn(state, &session) });
        }
        TurnAction::EndTurn(reason) => {
            if reason == EndReason::Silence {
                state.turn_info.set(
                    "Fin de tour : silence prolongé (Smart Turn disait « pas fini »).".to_owned(),
                );
            }
            if session.active.get() && state.status.get_untracked() != Status::Stopping {
                session.commit_pending();
            }
        }
    }
}

/// Runs Smart Turn on the audio of the turn and hands the answer to the detector.
fn check_turn(state: UiState, session: &Rc<Session>) {
    let follow_up = {
        let mut local = session.local_turn.borrow_mut();
        let Some(local) = local.as_mut() else {
            return;
        };
        let started = now_ms();
        let result = local
            .models
            .borrow()
            .smart_turn
            .probability(local.detector.turn_audio());
        let elapsed = elapsed_ms(started, now_ms());
        match result {
            Ok(probability) => {
                let verdict = if probability >= TurnParams::default().complete_threshold {
                    "fini"
                } else {
                    "pas fini"
                };
                state.turn_info.set(format!(
                    "Smart Turn : {verdict} (probabilité {probability:.2}, calcul {elapsed} ms)."
                ));
                local.detector.smart_turn_result(probability)
            }
            Err(error) => {
                state
                    .turn_info
                    .set(format!("Smart Turn en erreur : {error}"));
                // Without an answer the turn ends on the long silence.
                local.detector.smart_turn_result(0.0)
            }
        }
    };
    if let Some(action) = follow_up {
        on_turn_action(state, session, action);
    }
}

/// Handles one event from the speech-to-text connector.
fn on_stt_event(state: UiState, session: &Rc<Session>, event: SttEvent) {
    if !session.active.get() {
        return;
    }
    match event {
        SttEvent::Opened => state.status.set(Status::WaitingSession),
        SttEvent::Started { session_id } => {
            state.status.set(Status::Connected { session_id });
            session.mark_ready();
        }
        SttEvent::Partial { text } => {
            let speaking = !text.trim().is_empty();
            session.uncommitted.set(speaking);
            // Barge-in with Scribe's VAD: the user speaks again during a reply.
            if speaking && session.conversation.is_busy() {
                session.conversation.interrupt();
            }
            state.partial.set(text);
        }
        SttEvent::Committed { text } => {
            session.uncommitted.set(false);
            session.voiced.set(false);
            state.partial.set(String::new());
            let stopping = state.status.get_untracked() == Status::Stopping;
            if !text.trim().is_empty() {
                if let Some(last_voice) = session.last_voice_ms.take() {
                    state.chrono_ms.set(Some(elapsed_ms(last_voice, now_ms())));
                }
                session.conversation.user_said(text, state.turn_request());
            }
            if stopping {
                state.status.set(Status::Idle);
                session.shutdown_later();
            }
        }
        SttEvent::ServerError { kind, message } => {
            state
                .status
                .set(Status::Failed(format!("{kind} : {message}")));
            session.shutdown_later();
        }
        SttEvent::SocketError => {
            state
                .status
                .set(Status::Failed("erreur de connexion WebSocket".to_owned()));
            // Release the microphone even if the browser never sends a `close` afterwards.
            session.shutdown_later();
        }
        SttEvent::Closed { code, reason } => {
            if state.status.get_untracked() == Status::Stopping {
                state.status.set(Status::Idle);
            } else if !matches!(state.status.get_untracked(), Status::Failed(_)) {
                let detail = if reason.is_empty() {
                    format!("code {code}")
                } else {
                    format!("code {code}, {reason}")
                };
                state.status.set(Status::Closed(detail));
            }
            session.shutdown_later();
        }
    }
}

/// Milliseconds between two `performance.now()` readings, rounded and never negative.
fn elapsed_ms(from: f64, to: f64) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        (to - from).max(0.0).round() as u32
    }
}

/// Opens the microphone, connects the speech-to-text connector and streams the audio.
async fn start_session(state: UiState, session: Rc<Session>) {
    state.reset_run();
    state.status.set(Status::OpeningMic);

    let weak = Rc::downgrade(&session);
    let opened = Mic::open(move |samples| {
        if let Some(session) = weak.upgrade() {
            on_samples(state, &session, &samples);
        }
    })
    .await;
    if !session.active.get() {
        if let Ok(mic) = opened {
            mic.stop();
        }
        return;
    }
    match opened {
        Ok(mic) => *session.mic.borrow_mut() = Some(mic),
        Err(error) => return fail(state, &session, format!("micro, {error}")),
    }

    let choice = state.stt.get_untracked();
    state.status.set(Status::Connecting {
        provider: choice.provider.label(),
    });
    let strategy = if session.local_turn.borrow().is_some() {
        CommitStrategy::Manual
    } else {
        CommitStrategy::Vad
    };
    let model_id = choice
        .model
        .unwrap_or_else(|| choice.provider.default_model().to_owned());
    let weak = Rc::downgrade(&session);
    let opened = SttSession::open(
        choice.provider,
        &untrack(|| state.effective_api_key()),
        &model_id,
        strategy,
        move |event| {
            if let Some(session) = weak.upgrade() {
                on_stt_event(state, &session, event);
            }
        },
    )
    .await;
    if !session.active.get() {
        if let Ok(stt) = opened {
            stt.close();
        }
        return;
    }
    match opened {
        Ok(stt) => *session.stt.borrow_mut() = Some(stt),
        Err(error) => fail(state, &session, error),
    }
}

fn fail(state: UiState, session: &Session, reason: String) {
    session.shutdown();
    state.status.set(Status::Failed(reason));
}

/// Stop: commits the last segment and waits for its text (at most
/// `STOP_TIMEOUT_MS`), then closes the microphone and the socket. Without
/// uncommitted text, or before the session is ready, it closes at once.
fn stop_session(state: UiState, session: &Rc<Session>) {
    session.stop_mic();
    if let Some(local) = session.local_turn.borrow_mut().as_mut() {
        local.detector.reset();
    }
    state.level.set(0.0);
    let needs_commit = session.uncommitted.get() || session.voiced.get();
    if !needs_commit || !session.commit_pending() {
        session.shutdown();
        state.partial.set(String::new());
        state.status.set(Status::Idle);
        return;
    }
    state.status.set(Status::Stopping);
    let weak = Rc::downgrade(session);
    let timeout = Timeout::new(STOP_TIMEOUT_MS, move || {
        if let Some(session) = weak.upgrade()
            && session.active.get()
        {
            session.stop_timeout.borrow_mut().take();
            session.shutdown();
            state.partial.set(String::new());
            state.status.set(Status::Failed(
                "arrêt : le dernier segment n'a pas été validé à temps (délai dépassé)".to_owned(),
            ));
        }
    });
    *session.stop_timeout.borrow_mut() = timeout;
}

/// Asks for a token to check the key, and shows the truncated token.
async fn test_key(state: UiState) {
    state.testing.set(true);
    state.notice.set(None);
    settings::save_api_key(&state.api_key.get_untracked());
    let notice =
        match elevenlabs::fetch_single_use_token(&untrack(|| state.effective_api_key())).await {
            Ok(token) => Notice {
                ok: true,
                text: format!(
                    "Clé valide. Jeton reçu : {}",
                    elevenlabs::truncate_token(&token)
                ),
            },
            Err(error @ ApiError::MissingKey) => Notice {
                ok: false,
                text: error.to_string(),
            },
            Err(error) => Notice {
                ok: false,
                text: format!("Échec : {error}"),
            },
        };
    state.notice.set(Some(notice));
    state.testing.set(false);
}

/// Downloads a model file next to the page. Trunk's dev server answers a
/// missing file with `index.html`, so an HTML answer counts as missing.
async fn fetch_model(url: &str) -> Result<Vec<u8>, String> {
    let missing = || format!("{url} introuvable : lance `just models`");
    let response = gloo_net::http::Request::get(url)
        .send()
        .await
        .map_err(|error| format!("{url} : {error}"))?;
    let html = response
        .headers()
        .get("content-type")
        .is_some_and(|value| value.contains("text/html"));
    if !response.ok() || html {
        return Err(missing());
    }
    response
        .binary()
        .await
        .map_err(|error| format!("{url} : {error}"))
}

/// Loads Silero VAD and Smart Turn once (a few seconds: download, then
/// optimisation of the graphs by tract).
async fn load_models(state: UiState, shared: SharedModels) {
    if matches!(
        state.models_status.get_untracked(),
        ModelsStatus::Loading | ModelsStatus::Ready
    ) {
        return;
    }
    state.models_status.set(ModelsStatus::Loading);
    let (vad_url, smart_turn_url) = state
        .config
        .with_untracked(|config| (config.vad_model.clone(), config.smart_turn_model.clone()));
    let vad = fetch_model(&vad_url).await;
    let smart_turn = fetch_model(&smart_turn_url).await;
    let status = match (vad, smart_turn) {
        (Ok(vad), Ok(smart_turn)) => {
            // Let the page show "loading" before the heavy, blocking work.
            timer::sleep(20).await;
            match TurnModels::load(&vad, &smart_turn) {
                Ok(models) => {
                    *shared.borrow_mut() = Some(Rc::new(RefCell::new(models)));
                    ModelsStatus::Ready
                }
                Err(error) => ModelsStatus::Failed(error),
            }
        }
        (Err(error), _) | (_, Err(error)) => ModelsStatus::Failed(error),
    };
    state.models_status.set(status);
}

/// Creates the TTS speaker on the first Start (a user gesture), or resumes it.
fn ensure_speaker(state: UiState, conversation: &Rc<Conversation>) {
    if let Some(speaker) = conversation.speaker() {
        speaker.player().resume();
        return;
    }
    let Some(player) = Player::new() else {
        state.conversation.lines.update(|lines| {
            lines.push(crate::conversation::Line {
                who: Who::Error,
                text: "Sortie audio indisponible : les réponses ne seront pas lues.".to_owned(),
                detail: String::new(),
            });
        });
        return;
    };
    let speaker = Speaker::new(player);
    speaker.configure(untrack(|| state.tts_settings()));
    let lines = state.conversation.lines;
    speaker.set_on_error(move |message| {
        lines.update(|lines| {
            lines.push(crate::conversation::Line {
                who: Who::Error,
                text: message,
                detail: String::new(),
            });
        });
    });
    conversation.set_speaker(speaker);
}

/// Loads the API lists of `provider` once per page, again with `refresh`, then
/// re-resolves the TTS menus.
async fn load_catalog(state: UiState, provider: TtsProvider, refresh: bool) {
    let skip = state
        .catalogs
        .with_untracked(|catalogs| match catalogs.get(&provider) {
            Some(Listing::Loading) => true,
            Some(_) => !refresh,
            None => false,
        });
    if skip {
        return;
    }
    let key = untrack(|| state.effective_api_key());
    let request = match provider {
        TtsProvider::Pocket => return,
        TtsProvider::ElevenLabs => elevenlabs::fetch_catalog(&key, settings::PREFERRED_LANGUAGE),
    };
    state
        .catalogs
        .update(|catalogs| _ = catalogs.insert(provider, Listing::Loading));
    let listing = match request.await {
        Ok(catalog) => Listing::Ready(catalog),
        Err(error) => Listing::Failed(error.to_string()),
    };
    state
        .catalogs
        .update(|catalogs| _ = catalogs.insert(provider, listing));
    state.resolve_tts();
}

/// The text of a menu without entries.
fn empty_list_text(
    provider: TtsProvider,
    listing: Option<&Listing>,
    fixed_text: &'static str,
    ready_text: &'static str,
) -> &'static str {
    if !provider.discovers_lists() {
        return fixed_text;
    }
    match listing {
        None | Some(Listing::Loading) => "Chargement…",
        Some(Listing::Failed(_)) => "Liste indisponible",
        Some(Listing::Ready(_)) => ready_text,
    }
}

/// How a connector authenticates, as a hint under its menu.
fn auth_hint(auth: Auth) -> &'static str {
    match auth {
        Auth::None => "Sans clé : serveur local de développement.",
        Auth::ApiKeyHeader => "Clé API envoyée par le navigateur à chaque requête.",
        Auth::SingleUseToken => {
            "Jeton à usage unique demandé avec la clé API à chaque « Démarrer »."
        }
    }
}

/// The name of a list entry: its label, else its id.
fn display_name(id: &str, label: &str) -> String {
    if label.is_empty() { id } else { label }.to_owned()
}

/// An `<option>` list from `(value, label)` pairs, with `selected` marked.
fn options(items: Vec<(String, String)>, selected: Option<String>) -> impl IntoView {
    items
        .into_iter()
        .map(|(value, label)| {
            let is_selected = selected.as_deref() == Some(value.as_str());
            view! { <option value=value selected=is_selected>{label}</option> }
        })
        .collect_view()
}

/// The whole page.
#[component]
pub fn App() -> impl IntoView {
    let state = UiState::new();
    let current: Rc<RefCell<Option<Rc<Session>>>> = Rc::default();
    let conversation = Conversation::new(state.conversation);
    {
        // The single place that keeps the speaker in step with the config,
        // the TTS choice and the key.
        let conversation = Rc::clone(&conversation);
        Effect::new(move || {
            let settings = state.tts_settings();
            if let Some(speaker) = conversation.speaker() {
                speaker.configure(settings);
            }
        });
    }
    let models: SharedModels = Rc::default();
    {
        let models = Rc::clone(&models);
        spawn_local(async move {
            let loaded = config_fetch::load().await;
            let text = loaded.text.clone().unwrap_or_default();
            state.config_text.set(text.clone());
            state.config_baseline.set(text);
            state.apply_config(loaded.config, loaded.source);
            if state.turn_mode.get_untracked() == TurnMode::Local {
                load_models(state, models).await;
            }
        });
    }

    let on_config_save = {
        move |_| {
            if state.config_saving.get_untracked() {
                return;
            }
            spawn_local(async move {
                state.config_saving.set(true);
                state.config_notice.set(None);
                let notice = match config_fetch::save(&state.config_text.get_untracked()).await {
                    Ok(saved) => {
                        let loaded = config_fetch::from_proxy_text(saved);
                        let text = loaded.text.clone().unwrap_or_default();
                        state.config_text.set(text.clone());
                        state.config_baseline.set(text);
                        state.apply_config(loaded.config, loaded.source);
                        Notice {
                            ok: true,
                            text: "Configuration enregistrée par le proxy et appliquée (STT : au prochain Démarrer).".to_owned(),
                        }
                    }
                    Err(error) => Notice {
                        ok: false,
                        text: format!("Configuration refusée : {error}"),
                    },
                };
                state.config_notice.set(Some(notice));
                state.config_saving.set(false);
            });
        }
    };
    let on_config_reload = {
        move |_| {
            if state.config_text.get_untracked() != state.config_baseline.get_untracked() {
                let confirmed = web_sys::window()
                    .and_then(|window| {
                        window
                            .confirm_with_message(
                                "Les modifications non enregistrées seront perdues. Continuer ?",
                            )
                            .ok()
                    })
                    .unwrap_or(false);
                if !confirmed {
                    return;
                }
            }
            spawn_local(async move {
                state.config_notice.set(None);
                let loaded = config_fetch::load().await;
                let from_proxy = loaded.text.is_some()
                    && matches!(
                        loaded.source,
                        ConfigSource::Proxy | ConfigSource::Invalid(_)
                    );
                if !from_proxy {
                    state.config_notice.set(Some(Notice {
                        ok: false,
                        text: "Le proxy ne répond pas : l'éditeur est inchangé.".to_owned(),
                    }));
                    return;
                }
                let text = loaded.text.clone().unwrap_or_default();
                state.config_text.set(text.clone());
                state.config_baseline.set(text);
                state.apply_config(loaded.config, loaded.source);
            });
        }
    };

    let on_save = move |_| {
        settings::save_api_key(&state.api_key.get_untracked());
        state.notice.set(Some(Notice {
            ok: true,
            text: "Clé enregistrée dans ce navigateur.".to_owned(),
        }));
    };
    let on_test = move |_| {
        spawn_local(test_key(state));
    };

    let start_current = Rc::clone(&current);
    let start_conversation = Rc::clone(&conversation);
    let start_models = Rc::clone(&models);
    let on_start = move |_| {
        if state.status.get_untracked().is_active() {
            return;
        }
        settings::save_api_key(&state.api_key.get_untracked());
        // Inside the click: the browser only starts audio after a user gesture.
        ensure_speaker(state, &start_conversation);
        start_conversation.reset();
        let session = Session::new(Rc::clone(&start_conversation));
        let loaded = start_models.borrow().clone();
        let info = match (state.turn_mode.get_untracked(), loaded) {
            (TurnMode::Local, Some(models)) => {
                *session.local_turn.borrow_mut() = Some(LocalTurn {
                    models,
                    detector: TurnDetector::new(TurnParams::default()),
                    frame: Vec::new(),
                });
                "Fin de tour : locale (VAD Silero + Smart Turn v3), Scribe en validation manuelle."
                    .to_owned()
            }
            (TurnMode::Local, None) => format!(
                "Fin de tour : VAD de Scribe, car les modèles locaux ne sont pas prêts ({}).",
                match state.models_status.get_untracked() {
                    ModelsStatus::Failed(error) => error,
                    ModelsStatus::Loading => "chargement en cours".to_owned(),
                    _ => "non chargés".to_owned(),
                }
            ),
            (TurnMode::Scribe, _) => "Fin de tour : VAD de Scribe (repli).".to_owned(),
        };
        state.turn_info.set(info);
        if let Some(previous) = start_current.borrow_mut().replace(Rc::clone(&session)) {
            previous.shutdown();
        }
        spawn_local(start_session(state, session));
    };

    let stop_current = Rc::clone(&current);
    let stop_conversation = Rc::clone(&conversation);
    let on_stop = move |_| {
        // Stop during a reply cuts the sound and abandons the request.
        stop_conversation.interrupt();
        if state.status.get_untracked() == Status::Stopping {
            return;
        }
        match stop_current.borrow().as_ref() {
            Some(session) if state.status.get_untracked().is_active() => {
                stop_session(state, session);
            }
            _ => {}
        }
    };
    let on_stt_provider = move |event| {
        settings::save(settings::STT_PROVIDER_KEY, &event_target_value(&event));
        state.resolve_stt();
    };
    let on_stt_model = move |event| {
        let provider = state.stt.get_untracked().provider;
        settings::save(
            &settings::stt_model_key(provider),
            &event_target_value(&event),
        );
        state.resolve_stt();
    };
    let on_tts_provider = move |event| {
        settings::save(settings::TTS_PROVIDER_KEY, &event_target_value(&event));
        state.resolve_tts();
    };
    let on_tts_model = move |event| {
        let provider = state.tts.get_untracked().provider;
        settings::save(
            &settings::tts_model_key(provider),
            &event_target_value(&event),
        );
        state.resolve_tts();
    };
    let on_refresh_lists = move |_| {
        spawn_local(load_catalog(
            state,
            state.tts.get_untracked().provider,
            true,
        ));
    };
    let on_llm_engine = move |event| {
        let id = event_target_value(&event);
        settings::save(settings::LLM_ENGINE_KEY, &id);
        state.llm_engine.set(Some(id));
    };
    let on_voice_language = move |event| {
        let provider = state.tts.get_untracked().provider;
        settings::save(
            &settings::tts_language_key(provider),
            &event_target_value(&event),
        );
        state.resolve_tts();
    };
    let on_voice = move |event| {
        let provider = state.tts.get_untracked().provider;
        settings::save(
            &settings::tts_voice_key(provider),
            &event_target_value(&event),
        );
        state.resolve_tts();
    };
    let mode_models = Rc::clone(&models);
    let on_turn_mode = move |event| {
        let mode = TurnMode::from_id(&event_target_value(&event));
        settings::save(settings::TURN_MODE_KEY, mode.id());
        state.turn_mode.set(mode);
        if mode == TurnMode::Local {
            spawn_local(load_models(state, Rc::clone(&mode_models)));
        }
    };
    let key_from_config = move || {
        state
            .config
            .with(|config| config.elevenlabs_api_key.is_some())
    };
    let stop_disabled = move || {
        let status = state.status.get();
        let session_stoppable = status.is_active() && status != Status::Stopping;
        !session_stoppable && !state.conversation.busy.get()
    };

    view! {
        <main class="app">
            <h1>"VoiceMesh"</h1>
            <p class="subtitle">"Jalon 2 : du micro à Scribe, puis au LLM, et la réponse lue à voix haute."</p>

            <section class="panel">
                <h2>"Configuration"</h2>
                <p class="hint">
                    {move || match state.config_source.get() {
                        ConfigSource::Loading => "Lecture de la configuration…".to_owned(),
                        ConfigSource::Proxy => "Configuration lue depuis le proxy de dev (local/config.local.json), modifiable ci-dessous.".to_owned(),
                        ConfigSource::File => "Configuration lue depuis local/config.local.json (pas de proxy : lance « just dev » pour pouvoir la modifier ici).".to_owned(),
                        ConfigSource::Missing => "Pas de proxy ni de local/config.local.json : lance « just dev », ou copie local/config.example.json (voir README).".to_owned(),
                        ConfigSource::Invalid(error) => format!(
                            "Configuration ignorée : {}",
                            config_fetch::present_error(&error)
                        ),
                    }}
                </p>
                <details class="config-editor" class:hidden=move || !matches!(state.config_source.get(), ConfigSource::Proxy | ConfigSource::Invalid(_)) || state.config_text.with(String::is_empty)>
                    <summary>"Modifier la configuration (JSON)"</summary>
                    <textarea
                        rows="14"
                        spellcheck="false"
                        autocomplete="off"
                        prop:value=move || state.config_text.get()
                        on:input=move |event| state.config_text.set(event_target_value(&event))
                    ></textarea>
                    <div class="row">
                        <button
                            type="button"
                            disabled=move || state.config_saving.get()
                            on:click=on_config_save
                        >
                            "Enregistrer"
                        </button>
                        <button type="button" on:click=on_config_reload>"Recharger"</button>
                    </div>
                    <p class="hint">
                        "Le proxy local vérifie le JSON, l'écrit dans local/config.local.json puis la page l'applique. Le proxy renvoie les clés en clair : il n'écoute que sur 127.0.0.1, pour le développement."
                    </p>
                    <p
                        role="status"
                        class="notice"
                        class:ok=move || state.config_notice.get().is_some_and(|notice| notice.ok)
                        class:error=move || state.config_notice.get().is_some_and(|notice| !notice.ok)
                    >
                        {move || state.config_notice.get().map(|notice| notice.text).unwrap_or_default()}
                    </p>
                </details>
                <label class="select">
                    "Moteur LLM"
                    <select
                        on:change=on_llm_engine
                        disabled=move || state.config.with(|config| config.llm_engines.is_empty())
                    >
                        {move || {
                            let items = state.config.with(|config| {
                                config
                                    .llm_engines
                                    .iter()
                                    .map(|engine| (engine.id.clone(), format!("{} ({})", engine.display_label(), engine.model)))
                                    .collect::<Vec<_>>()
                            });
                            if items.is_empty() {
                                view! { <option>"Aucun moteur configuré"</option> }.into_any()
                            } else {
                                options(items, state.llm_engine.get()).into_any()
                            }
                        }}
                    </select>
                </label>
                <label class="select">
                    "Provider STT"
                    <select on:change=on_stt_provider>
                        {move || {
                            let items = SttProvider::ALL
                                .iter()
                                .map(|provider| (provider.id().to_owned(), provider.label().to_owned()))
                                .collect();
                            options(items, Some(state.stt.with(|stt| stt.provider.id().to_owned())))
                        }}
                    </select>
                </label>
                <p class="hint">{move || auth_hint(state.stt.with(|stt| stt.provider.auth()))}</p>
                <label class="select">
                    "Modèle STT"
                    <select
                        on:change=on_stt_model
                        disabled=move || {
                            let provider = state.stt.with(|stt| stt.provider);
                            state.config.with(|config| provider.models(config).is_empty())
                        }
                    >
                        {move || {
                            let provider = state.stt.with(|stt| stt.provider);
                            let items = state.config.with(|config| {
                                provider
                                    .models(config)
                                    .iter()
                                    .map(|model| (model.id.clone(), display_name(&model.id, &model.label)))
                                    .collect::<Vec<_>>()
                            });
                            options(items, state.stt.with(|stt| stt.model.clone()))
                        }}
                    </select>
                </label>
                <label class="select">
                    "Provider TTS"
                    <select on:change=on_tts_provider>
                        {move || {
                            let items = TtsProvider::ALL
                                .iter()
                                .map(|provider| (provider.id().to_owned(), provider.label().to_owned()))
                                .collect();
                            options(items, Some(state.tts.with(|tts| tts.provider.id().to_owned())))
                        }}
                    </select>
                </label>
                <p class="hint">{move || auth_hint(state.tts.with(|tts| tts.provider.auth()))}</p>
                <label class="select">
                    "Modèle TTS"
                    <select on:change=on_tts_model disabled=move || tts_models(state).is_empty()>
                        {move || {
                            let items: Vec<(String, String)> = tts_models(state)
                                .into_iter()
                                .map(|model| {
                                    let name = display_name(&model.id, &model.label);
                                    (model.id, name)
                                })
                                .collect();
                            if items.is_empty() {
                                let provider = state.tts.with(|tts| tts.provider);
                                let text = with_tts_listing(state, |listing| {
                                    empty_list_text(provider, listing, "Pas de choix de modèle", "Aucun modèle")
                                });
                                view! { <option>{text}</option> }.into_any()
                            } else {
                                options(items, state.tts.with(|tts| tts.model.clone())).into_any()
                            }
                        }}
                    </select>
                </label>
                <div class="row" class:hidden=move || !state.tts.with(|tts| tts.provider.discovers_lists())>
                    <button
                        type="button"
                        disabled=move || with_tts_listing(state, |listing| matches!(listing, Some(Listing::Loading)))
                        on:click=on_refresh_lists
                    >
                        "Actualiser"
                    </button>
                    <p
                        role="status"
                        class="notice"
                        class:error=move || with_tts_listing(state, |listing| matches!(listing, Some(Listing::Failed(_))))
                    >
                        {move || {
                            let label = state.tts.with(|tts| tts.provider.label());
                            with_tts_listing(state, |listing| match listing {
                                Some(Listing::Loading) => format!("Chargement des modèles et des voix {label}…"),
                                Some(Listing::Ready(catalog)) => format!(
                                    "{label} : {} modèles et {} voix chargés.",
                                    catalog.models.len(),
                                    catalog.voices.len()
                                ),
                                Some(Listing::Failed(error)) => format!("Listes {label} indisponibles : {error}"),
                                None => String::new(),
                            })
                        }}
                    </p>
                </div>
                <label class="select">
                    {move || {
                        if state.tts.with(|tts| tts.provider) == TtsProvider::Pocket {
                            "Voix par langue d'origine"
                        } else {
                            "Voix par langue"
                        }
                    }}
                    <select on:change=on_voice_language>
                        {move || {
                            let mut items: Vec<(String, String)> = settings::voice_languages(&tts_voices(state))
                                .into_iter()
                                .map(|code| (code.clone(), settings::language_label(&code)))
                                .collect();
                            items.push((settings::ALL_LANGUAGES.to_owned(), settings::language_label(settings::ALL_LANGUAGES)));
                            options(items, Some(state.tts.with(|tts| tts.language.clone())))
                        }}
                    </select>
                </label>
                <label class="select">
                    "Voix TTS"
                    <select
                        on:change=on_voice
                        disabled=move || state.tts.with(|tts| tts.voice.is_none())
                    >
                        {move || {
                            let language = state.tts.with(|tts| tts.language.clone());
                            let items: Vec<(String, String)> = settings::filter_voices(&tts_voices(state), &language)
                                .into_iter()
                                .map(|voice| {
                                    let name = display_name(&voice.id, &voice.label);
                                    let text = if voice.language.is_empty() {
                                        name
                                    } else {
                                        format!("{name} ({})", voice.language)
                                    };
                                    (voice.id, text)
                                })
                                .collect();
                            if items.is_empty() {
                                let provider = state.tts.with(|tts| tts.provider);
                                let text = with_tts_listing(state, |listing| {
                                    empty_list_text(provider, listing, "Aucune voix", "Aucune voix")
                                });
                                view! { <option>{text}</option> }.into_any()
                            } else {
                                options(items, state.tts.with(|tts| tts.voice.clone())).into_any()
                            }
                        }}
                    </select>
                </label>
                <label class="select">
                    "Fin de tour"
                    <select on:change=on_turn_mode>
                        {move || {
                            let items = vec![
                                (TurnMode::Local.id().to_owned(), "Locale : VAD Silero + Smart Turn v3".to_owned()),
                                (TurnMode::Scribe.id().to_owned(), "Repli : VAD de Scribe".to_owned()),
                            ];
                            options(items, Some(state.turn_mode.get().id().to_owned()))
                        }}
                    </select>
                </label>
                <p class="hint">
                    {move || match state.models_status.get() {
                        ModelsStatus::NotLoaded => "Modèles locaux : non chargés.".to_owned(),
                        ModelsStatus::Loading => "Modèles locaux : chargement (quelques secondes, la page peut se figer)…".to_owned(),
                        ModelsStatus::Ready => "Modèles locaux : prêts (Silero VAD, Smart Turn v3).".to_owned(),
                        ModelsStatus::Failed(error) => format!("Modèles locaux indisponibles : {error}"),
                    }}
                </p>
                <p class="hint">
                    "Le moteur LLM et les choix TTS (provider, modèle, voix) s'appliquent à la phrase suivante ; un changement de provider ou de modèle STT, ou de fin de tour, au prochain « Démarrer ». Avec Pocket TTS, le filtre trie les voix par langue d'origine du locuteur et la langue parlée reste celle de « pocket-tts serve --language » ; avec ElevenLabs, il garde les voix vérifiées dans la langue choisie."
                </p>
            </section>

            <section class="panel">
                <h2>"Clé ElevenLabs"</h2>
                <p class="hint" class:hidden=move || !key_from_config()>
                    "La clé vient de local/config.local.json ; le champ ci-dessous n'est pas utilisé."
                </p>
                <input
                    type="password"
                    autocomplete="off"
                    spellcheck="false"
                    placeholder="Colle ta clé API ElevenLabs"
                    disabled=key_from_config
                    prop:value=move || state.api_key.get()
                    on:input=move |event| state.api_key.set(event_target_value(&event))
                />
                <div class="row">
                    <button type="button" on:click=on_save>"Enregistrer"</button>
                    <button
                        type="button"
                        disabled=move || state.testing.get()
                        on:click=on_test
                    >
                        "Tester la clé"
                    </button>
                </div>
                <p class="hint">
                    "Sans clé dans la config, la clé saisie ici est gardée en clair dans le stockage local de ce navigateur ; le chiffrement viendra avec la page d'admin."
                </p>
                <p
                    role="status"
                    class="notice"
                    class:ok=move || state.notice.get().is_some_and(|notice| notice.ok)
                    class:error=move || state.notice.get().is_some_and(|notice| !notice.ok)
                >
                    {move || state.notice.get().map(|notice| notice.text).unwrap_or_default()}
                </p>
            </section>

            <section class="panel">
                <h2>"Conversation"</h2>
                <div class="row">
                    <button
                        type="button"
                        class="primary"
                        disabled=move || state.status.get().is_active()
                        on:click=on_start
                    >
                        "Démarrer"
                    </button>
                    <button type="button" disabled=stop_disabled on:click=on_stop>
                        "Arrêter"
                    </button>
                </div>
                <p
                    role="status"
                    class="status"
                    class:error=move || matches!(state.status.get(), Status::Failed(_))
                >
                    {move || state.status.get().label()}
                </p>
                <label class="meter">
                    "Niveau du micro"
                    <progress max="100" value=move || (state.level.get() * 400.0).min(100.0)></progress>
                </label>
                <p class="hint">{move || state.turn_info.get()}</p>
                <p class="partial" aria-live="polite">{move || state.partial.get()}</p>
                <ul class="committed">
                    {move || {
                        state
                            .conversation
                            .lines
                            .get()
                            .into_iter()
                            .map(|line| {
                                let (class, who) = match line.who {
                                    Who::User => ("user", "Toi".to_owned()),
                                    Who::Assistant => ("assistant", format!("LLM ({})", line.detail)),
                                    Who::Error => ("error", "Erreur".to_owned()),
                                };
                                view! {
                                    <li class=class>
                                        <span class="who">{who}" : "</span>
                                        {line.text}
                                    </li>
                                }
                            })
                            .collect_view()
                    }}
                </ul>
                <p class="hint" class:hidden=move || !state.conversation.thinking.get()>
                    "Le LLM répond…"
                </p>
                <p class="chrono">
                    {move || match state.chrono_ms.get() {
                        Some(ms) => format!("Dernier son → texte validé : {ms} ms"),
                        None => "Dernier son → texte validé : pas encore de mesure".to_owned(),
                    }}
                </p>
            </section>
        </main>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_closed_and_failed_are_not_active() {
        assert!(!Status::Idle.is_active());
        assert!(!Status::Closed("x".into()).is_active());
        assert!(!Status::Failed("x".into()).is_active());
        assert!(Status::OpeningMic.is_active());
        assert!(
            Status::Connected {
                session_id: "s".into()
            }
            .is_active()
        );
    }

    #[test]
    fn elapsed_is_rounded_and_never_negative() {
        assert_eq!(elapsed_ms(100.0, 745.4), 645);
        assert_eq!(elapsed_ms(200.0, 100.0), 0);
    }

    #[test]
    fn connected_label_shows_the_session_id() {
        let status = Status::Connected {
            session_id: "sess_1".into(),
        };
        assert!(status.label().contains("sess_1"));
    }
}
