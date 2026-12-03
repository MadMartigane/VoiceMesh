# Decisions

The project memory: every structuring decision or refusal, with its date, its reason and its source. Newest first. The functional decisions come from [`BRIEF.md`](BRIEF.md) (in French); this file records them in short, with the technical choices made while building.

Format: `D-<date>-<n>`, title, then Decision, Why, Alternatives rejected, Source.

---

## 2026-12-03: Milestone 1 skeleton

### D-2026-12-03-8. Scribe session verified against the ElevenLabs documentation

- **Decision.** The WebSocket URL is `wss://api.elevenlabs.io/v1/speech-to-text/realtime?model_id=scribe_v3_live&audio_format=pcm_16000&language_code=fr&commit_strategy=vad&vad_silence_threshold_secs=0.3&token=<sutkn_…>`. Each audio message is `{"message_type":"input_audio_chunk","audio_base_64":"<base64 PCM>","commit":false,"sample_rate":16000}`. The page reads `session_started` (`session_id`), `partial_transcript` (`text`), `committed_transcript` (`text`) and error messages (`message_type` = the error type, plus an `error` field).
- **Verified on 2026-12-03** (reading the pages, not running the API):
  - Realtime API reference and its AsyncAPI specification: `model_id` accepts `scribe_v3_live`; `token` is the single-use token query parameter and replaces `xi-api-key`; `audio_format` accepts `pcm_8000` to `pcm_48000` and `ulaw_8000`; `commit_strategy` accepts `manual` (default), `vad` and `turn_prediction`; `vad_silence_threshold_secs` is the silence that triggers a commit.
  - The `InputAudioChunk` schema lists `message_type` (`input_audio_chunk`), `audio_base_64`, `commit` and `sample_rate` as required, and `previous_text` as optional (first chunk only).
  - Guide "Transcripts and commit strategies": VAD is the recommended strategy for microphone input on the client side; `vad_silence_threshold_secs` accepts 0.192 to 3.0 s (the JavaScript and React SDKs 0.3 to 3.0); transcript processing starts after the first 2 s of audio.
  - Event reference: `committed_transcript` is the stable final event ("the public API does not emit a separate `final_transcript`"); its `text` can be empty; error types are listed (`auth_error`, `quota_exceeded`, `input_error`, `rate_limited`, …) and the server sends one before closing.
  - Token endpoint: `POST /v1/single-use-token/realtime_scribe`, optional `xi-api-key` header, answer `{"token": "…"}`, valid 15 minutes, consumed on use.
- **Why.** VAD commit gives the "silence, then ~300 ms grace" end of turn of the brief without client-side detection. 0.3 s is the brief's grace period and the lowest value the official JavaScript SDK accepts.
- **Uncertain (not testable without a microphone and a key).** Whether the browser may call the token endpoint directly (CORS); whether `language_code=fr` is accepted with `scribe_v3_live` (drop it from `connection_url` if the server answers `invalid_request`); the real silence-to-commit latency of Scribe v3 Live; the exact fields of `session_started` beyond `session_id`.
- **Source.** [Realtime reference](https://elevenlabs.io/docs/api-reference/speech-to-text/v-1-speech-to-text-realtime), [event reference](https://elevenlabs.io/docs/eleven-api/guides/how-to/speech-to-text/realtime/event-reference), [commit strategies](https://elevenlabs.io/docs/eleven-api/guides/how-to/speech-to-text/realtime/transcripts-and-commit-strategies), [single-use token](https://elevenlabs.io/docs/api-reference/tokens/create).

### D-2026-12-03-7. Audio chunks wait for `session_started`

- **Decision.** Chunks captured before `session_started` are kept (at most 50, 5 s, oldest dropped first) and sent when the session is ready.
- **Why.** The microphone opens before the token round-trip and the WebSocket handshake, so the first words are not lost; the documentation's examples send audio only once the session has started.
- **Alternatives rejected.** Opening the microphone only after the session starts: the user would speak into the void for a moment after pressing Start. Dropping the early chunks: loses the first words.
- **Source.** Server-side streaming guide; `src/ui.rs` (`Session`).

### D-2026-12-03-6. The silence chrono is an approximation

- **Decision.** The on-screen chrono shows the time between the last 100 ms chunk whose level is above a small threshold (RMS 0.02) and the arrival of the committed text.
- **Why.** The brief asks for a free chrono "silence to text arrival" (success is the human feel, not a number). It includes the 300 ms VAD silence, so it is an upper bound on the transcription delay.
- **Alternatives rejected.** A client-side voice detector: more code for a number that is only a guide. Server timestamps: not part of this milestone.
- **Source.** `BRIEF.md`, "Critère de réussite du POC".

### D-2026-12-03-5. Audio capture: one worklet, 16 kHz PCM

- **Decision.** `pcm-worklet.js` runs at the browser's sample rate, mixes to mono, averages the input samples that fall in each 16 kHz output sample (a box filter) and posts 100 ms buffers of signed 16-bit little-endian PCM (3 200 bytes). The microphone is requested with echo cancellation and noise suppression on, and routed through a muted gain node to the destination so that the worklet keeps running in every browser.
- **Why.** The brief asks for the worklet as the only JavaScript file. Downsampling in the worklet avoids requiring a 16 kHz `AudioContext`, which not every browser honours. Echo cancellation prepares the barge-in of later milestones (the TTS voice must not be heard again by the microphone).
- **Alternatives rejected.** `AudioContext({ sampleRate: 16000 })` alone: browser support differs. A `ScriptProcessorNode`: deprecated. Sending 48 kHz audio with `audio_format=pcm_48000`: more bandwidth for no gain in recognition.
- **Source.** `BRIEF.md`, "Structure du projet"; `JALON_1.md`.

### D-2026-12-03-4. The API key is stored in plain text in `localStorage` for milestone 1

- **Decision.** The ElevenLabs key is pasted in the page and saved in `localStorage` (`voicemesh.elevenlabs.api_key.v1`) in plain text. Encryption at rest comes with the admin page.
- **Why.** The brief says keys live in the browser, encrypted at rest, through an admin page; milestone 1 has no admin page. This is a POC where physical access to the device already breaks the security model (Mad's decision).
- **Alternatives rejected.** A local Rust server that keeps the keys: abandoned in the brief.
- **Source.** `BRIEF.md`, "Décision clés API"; `JALON_1.md`.

### D-2026-12-03-3. Scribe is opened with a single-use token

- **Decision.** The page calls the single-use token endpoint with the `xi-api-key` header, then opens the WebSocket with the token in the URL. The key is never put in a WebSocket URL.
- **Why.** A browser cannot set headers on a WebSocket, and the throw-away token keeps the long-lived key out of every connection.
- **Source.** `BRIEF.md`, "Décision clés API".

### D-2026-12-03-2. Crate layout and dependency pins follow coach-tools

- **Decision.** One crate `voicemesh` at the repository root, edition 2024, `unsafe_code = "forbid"`, the toolchain, `rustfmt.toml`, `deny.toml`, `.editorconfig`, `.githooks/pre-commit` and `justfile` copied from coach-tools and adapted. `leptos`, `js-sys`, `wasm-bindgen`, `wasm-bindgen-futures` and `web-sys` are pinned to the same exact versions as coach-tools (Leptos 0.8.22); `gloo-net` (HTTP only) does the token request; the WebSocket uses `web-sys` directly.
- **Why.** The brief says to follow coach-tools exactly, one crate for milestone 1, and split later if it grows. Exact pins keep the `wasm-bindgen` CLI that Trunk downloads in step with the library.
- **Alternatives rejected.** A workspace with a core crate: later, if it grows. `gloo-net` WebSocket: it needs the `futures` crate for little benefit here. Copying `scripts/deploy.sh`, the PWA files and the design system: out of scope, nothing is deployed by BB8.
- **Source.** `BRIEF.md`, "Structure du projet"; coach-tools `AGENTS.md`, `Cargo.toml`, `deny.toml`.

### D-2026-12-03-1. Repository set-up

- **Decision.** `main` holds the initial commit (a short README and `.gitignore`); everything else arrives through the pull request from `feat/jalon-1-squelette`. BB8 never merges, deploys or force-pushes; blocking undecided points are decided by a subagent and logged here; the version in `Cargo.toml` is never edited by hand. The rules are in `AGENTS.md`.
- **Why.** Working principle fixed by Mad on 2026-12-03: BB8 is autonomous after the brief is validated and Mad reviews at the pull request stage. It is a POC: mistakes are allowed and expected.
- **Source.** `BRIEF.md`, "Principe de travail et repo".

---

## Functional decisions of the brief (summary)

All dated 2026-12-03; the reasons are in `BRIEF.md`.

- **Name:** VoiceMesh.
- **Form:** small web app in the browser, hosted on Mad's machine; Rust + WebAssembly; Leptos with Trunk, like coach-tools.
- **Loop:** microphone, speech detection, LLM through an OpenAI-compatible API, TTS reply. The LLM triggers no action: it is a conversational partner, not an agent. Provider and model are deliberately not chosen yet.
- **ASR:** ElevenLabs Scribe v3 Live over a WebSocket (no WebRTC). **TTS:** ElevenLabs Eleven v4 Turbo, same key.
- **End of turn:** automatic send after silence plus a grace period of about 300 ms, with a live subtitle; barge-in cuts the TTS voice immediately.
- **Success criterion:** human feel (does the conversation feel natural), no numeric latency target; the on-screen chrono of milestone 1 is enough for now.
- **Hand-off layer** (small fast model plus keyword delegation to the LLM): removed from the POC to keep it simple; everything goes to the LLM.
- **Keys:** stored in the browser through an admin page, encrypted at rest; no local key server.
- **Language:** French first.
