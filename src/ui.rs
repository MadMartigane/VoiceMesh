//! The page: configuration status, API key, Scribe model menu, Start/Stop,
//! connection status, level meter, partial and committed transcripts, and the
//! silence-to-text chrono.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use crate::config::{self, Config, ConfigSource};
use crate::mic::{self, Mic};
use crate::scribe::{CommitStrategy, ScribeEvent, ScribeSession};
use crate::settings;
use crate::timer::Timeout;
use crate::token::{self, TokenError};

/// Level (RMS, 0.0 to 1.0) above which a 100 ms chunk counts as speech for the chrono.
const VOICE_LEVEL: f32 = 0.02;

/// Audio chunks kept while the session starts (50 chunks = 5 s).
const MAX_BACKLOG: usize = 50;

/// Samples per chunk sent to Scribe: 100 ms at 16 kHz.
const CHUNK_SAMPLES: usize = 1_600;

/// How long Stop waits for the `committed_transcript` of the last segment.
const STOP_TIMEOUT_MS: u32 = 3_000;

/// Where the connection stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    Idle,
    OpeningMic,
    GettingToken,
    Connecting,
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
            Self::GettingToken => "Demande du jeton à ElevenLabs…".to_owned(),
            Self::Connecting => "Connexion à Scribe…".to_owned(),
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

/// The reactive state of the page.
#[derive(Clone, Copy)]
struct UiState {
    config: RwSignal<Config>,
    config_source: RwSignal<ConfigSource>,
    scribe_model: RwSignal<Option<String>>,
    api_key: RwSignal<String>,
    notice: RwSignal<Option<Notice>>,
    testing: RwSignal<bool>,
    status: RwSignal<Status>,
    level: RwSignal<f32>,
    partial: RwSignal<String>,
    committed: RwSignal<Vec<String>>,
    chrono_ms: RwSignal<Option<u32>>,
}

impl UiState {
    fn new() -> Self {
        Self {
            config: RwSignal::new(Config::default()),
            config_source: RwSignal::new(ConfigSource::Loading),
            scribe_model: RwSignal::new(None),
            api_key: RwSignal::new(settings::load_api_key()),
            notice: RwSignal::new(None),
            testing: RwSignal::new(false),
            status: RwSignal::new(Status::Idle),
            level: RwSignal::new(0.0),
            partial: RwSignal::new(String::new()),
            committed: RwSignal::new(Vec::new()),
            chrono_ms: RwSignal::new(None),
        }
    }

    /// Applies a freshly loaded configuration and restores the saved choices.
    fn apply_config(&self, config: Config, source: ConfigSource) {
        let models = config.scribe_models.iter().map(|model| model.id.as_str());
        self.scribe_model.set(settings::resolve(
            settings::load(settings::SCRIBE_MODEL_KEY).as_deref(),
            models,
            Some(settings::FALLBACK_SCRIBE_MODEL),
        ));
        self.config.set(config);
        self.config_source.set(source);
    }

    /// The ElevenLabs key to use: the configuration's, else the one typed in the page.
    fn effective_api_key(&self) -> String {
        self.config
            .with_untracked(|config| config.elevenlabs_api_key.clone())
            .unwrap_or_else(|| self.api_key.get_untracked())
    }

    fn reset_run(&self) {
        self.level.set(0.0);
        self.partial.set(String::new());
        self.committed.set(Vec::new());
        self.chrono_ms.set(None);
    }
}

/// Everything a running session owns. Browser handles live here, outside the
/// signals, because they are not thread-safe.
struct Session {
    active: Cell<bool>,
    ready: Cell<bool>,
    mic: RefCell<Option<Mic>>,
    scribe: RefCell<Option<ScribeSession>>,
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
}

impl Session {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            active: Cell::new(true),
            ready: Cell::new(false),
            mic: RefCell::new(None),
            scribe: RefCell::new(None),
            backlog: RefCell::new(VecDeque::new()),
            pending: RefCell::new(Vec::new()),
            last_voice_ms: Cell::new(None),
            uncommitted: Cell::new(false),
            voiced: Cell::new(false),
            stop_timeout: RefCell::new(None),
        })
    }

    /// Sends a chunk now, or keeps it until `session_started`.
    fn push_audio(&self, chunk: Vec<u8>) {
        if self.ready.get()
            && let Some(scribe) = self.scribe.borrow().as_ref()
        {
            scribe.send_audio(&chunk);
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
        if let Some(scribe) = self.scribe.borrow().as_ref() {
            for chunk in self.backlog.borrow_mut().drain(..) {
                scribe.send_audio(&chunk);
            }
        }
    }

    /// Releases the microphone only; the socket stays open.
    fn stop_mic(&self) {
        if let Some(mic) = self.mic.borrow_mut().take() {
            mic.stop();
        }
    }

    /// Commits what is left of the segment (the samples of the last, incomplete chunk).
    fn commit_pending(&self) -> bool {
        let pending: Vec<f32> = self.pending.borrow_mut().drain(..).collect();
        self.ready.get()
            && self
                .scribe
                .borrow()
                .as_ref()
                .is_some_and(|scribe| scribe.send_commit(&mic::to_pcm16(&pending)))
    }

    /// Releases the microphone and the socket. Safe to call twice.
    fn shutdown(&self) {
        self.active.set(false);
        self.ready.set(false);
        if let Some(timeout) = self.stop_timeout.borrow_mut().take() {
            timeout.cancel();
        }
        self.stop_mic();
        if let Some(scribe) = self.scribe.borrow_mut().take() {
            scribe.close();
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

/// Handles 16 kHz samples from the microphone: groups them into 100 ms chunks.
fn on_samples(state: UiState, session: &Session, samples: &[f32]) {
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

/// Handles one event from Scribe.
fn on_scribe_event(state: UiState, session: &Rc<Session>, event: ScribeEvent) {
    if !session.active.get() {
        return;
    }
    match event {
        ScribeEvent::Opened => state.status.set(Status::WaitingSession),
        ScribeEvent::Started { session_id } => {
            state.status.set(Status::Connected { session_id });
            session.mark_ready();
        }
        ScribeEvent::Partial { text } => {
            session.uncommitted.set(!text.trim().is_empty());
            state.partial.set(text);
        }
        ScribeEvent::Committed { text } => {
            session.uncommitted.set(false);
            session.voiced.set(false);
            state.partial.set(String::new());
            let stopping = state.status.get_untracked() == Status::Stopping;
            if !text.trim().is_empty() {
                if let Some(last_voice) = session.last_voice_ms.take() {
                    state.chrono_ms.set(Some(elapsed_ms(last_voice, now_ms())));
                }
                state.committed.update(|lines| lines.push(text));
            }
            if stopping {
                state.status.set(Status::Idle);
                session.shutdown_later();
            }
        }
        ScribeEvent::ServerError { kind, message } => {
            state
                .status
                .set(Status::Failed(format!("{kind} : {message}")));
            session.shutdown_later();
        }
        ScribeEvent::SocketError => {
            state
                .status
                .set(Status::Failed("erreur de connexion WebSocket".to_owned()));
            // Release the microphone even if the browser never sends a `close` afterwards.
            session.shutdown_later();
        }
        ScribeEvent::Closed { code, reason } => {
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

/// Opens the microphone, gets a token, connects to Scribe and streams the audio.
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

    state.status.set(Status::GettingToken);
    let fetched = token::fetch_single_use_token(&state.effective_api_key()).await;
    if !session.active.get() {
        return;
    }
    let token = match fetched {
        Ok(token) => token,
        Err(error) => return fail(state, &session, error.to_string()),
    };

    state.status.set(Status::Connecting);
    let model_id = state
        .scribe_model
        .get_untracked()
        .unwrap_or_else(|| settings::FALLBACK_SCRIBE_MODEL.to_owned());
    let weak = Rc::downgrade(&session);
    match ScribeSession::connect(&token, &model_id, CommitStrategy::Vad, move |event| {
        if let Some(session) = weak.upgrade() {
            on_scribe_event(state, &session, event);
        }
    }) {
        Ok(scribe) => *session.scribe.borrow_mut() = Some(scribe),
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
    let notice = match token::fetch_single_use_token(&state.effective_api_key()).await {
        Ok(token) => Notice {
            ok: true,
            text: format!("Clé valide. Jeton reçu : {}", token::truncate_token(&token)),
        },
        Err(error @ TokenError::MissingKey) => Notice {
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

/// The whole page.
#[component]
pub fn App() -> impl IntoView {
    let state = UiState::new();
    let current: Rc<RefCell<Option<Rc<Session>>>> = Rc::default();
    spawn_local(async move {
        let (config, source) = config::load().await;
        state.apply_config(config, source);
    });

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
    let on_start = move |_| {
        if state.status.get_untracked().is_active() {
            return;
        }
        settings::save_api_key(&state.api_key.get_untracked());
        let session = Session::new();
        if let Some(previous) = start_current.borrow_mut().replace(Rc::clone(&session)) {
            previous.shutdown();
        }
        spawn_local(start_session(state, session));
    };

    let stop_current = Rc::clone(&current);
    let on_stop = move |_| {
        if state.status.get_untracked() == Status::Stopping {
            return;
        }
        match stop_current.borrow().as_ref() {
            Some(session) => stop_session(state, session),
            None => state.status.set(Status::Idle),
        }
    };
    let on_scribe_model = move |event| {
        let id = event_target_value(&event);
        settings::save(settings::SCRIBE_MODEL_KEY, &id);
        state.scribe_model.set(Some(id));
    };
    let key_from_config = move || {
        state
            .config
            .with(|config| config.elevenlabs_api_key.is_some())
    };

    view! {
        <main class="app">
            <h1>"VoiceMesh"</h1>
            <p class="subtitle">"Jalon 2 : du micro à Scribe, puis au LLM, et la réponse lue à voix haute."</p>

            <section class="panel">
                <h2>"Configuration"</h2>
                <p class="hint">
                    {move || match state.config_source.get() {
                        ConfigSource::Loading => "Lecture de local/config.local.json…".to_owned(),
                        ConfigSource::File => "Configuration lue depuis local/config.local.json.".to_owned(),
                        ConfigSource::Missing => "Pas de local/config.local.json : copie local/config.example.json et remplis-le (voir README).".to_owned(),
                        ConfigSource::Invalid(error) => format!("local/config.local.json ignoré : {error}"),
                    }}
                </p>
                <label class="select">
                    "Modèle Scribe"
                    <select
                        on:change=on_scribe_model
                        disabled=move || state.config.with(|config| config.scribe_models.is_empty())
                    >
                        {move || {
                            let selected = state.scribe_model.get();
                            state
                                .config
                                .get()
                                .scribe_models
                                .into_iter()
                                .map(|model| {
                                    let label = if model.label.is_empty() { model.id.clone() } else { model.label.clone() };
                                    let is_selected = selected.as_deref() == Some(model.id.as_str());
                                    view! { <option value=model.id selected=is_selected>{label}</option> }
                                })
                                .collect_view()
                        }}
                    </select>
                </label>
                <p class="hint">"Un changement de modèle pendant une session s'applique à la session suivante."</p>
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
                    <button
                        type="button"
                        disabled=move || {
                            let status = state.status.get();
                            !status.is_active() || status == Status::Stopping
                        }
                        on:click=on_stop
                    >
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
                <p class="partial" aria-live="polite">{move || state.partial.get()}</p>
                <ul class="committed">
                    {move || {
                        state
                            .committed
                            .get()
                            .into_iter()
                            .map(|text| view! { <li>{text}</li> })
                            .collect_view()
                    }}
                </ul>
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
