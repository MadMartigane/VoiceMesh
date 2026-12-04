# Decisions

The project memory: every structuring decision or refusal, with its date, its reason and its source. Newest first. The functional decisions come from [`BRIEF.md`](BRIEF.md) (in French); this file records them in short, with the technical choices made while building.

Format: `D-<date>-<n>`, title, then Decision, Why, Alternatives rejected, Source.

---

## 2026-12-04: Provider, model and voice for TTS and STT

The `/spec-it` brief of Mad (2026-12-04), and `AGENTS.md` ("Target architecture"), which asks for ElevenLabs TTS behind a swappable connector interface.

### D-2026-12-04-12. Choices are remembered per provider under version-2 keys

- Decision: the `localStorage` keys are `voicemesh.stt.provider.v2`, `voicemesh.tts.provider.v2`, `voicemesh.stt.<provider>.model.v2`, `voicemesh.tts.<provider>.model.v2`, `voicemesh.tts.<provider>.language.v2` and `voicemesh.tts.<provider>.voice.v2`. The page resolves the provider, then the model, then the language, then the voice. A vanished value falls back to the default (`tts.provider`, `providers.elevenlabs.model_id` / `voice_id`, `scribe_v3_live`), then to the first entry. The version-1 Scribe model, voice and language keys are no longer read. STT changes apply at the next « Démarrer », TTS changes at the next sentence. This replaces the key list of D-2026-12-03-11 for these menus.
- Why: each provider has its own models and voices, so one saved value per menu would be wrong after a provider switch.
- Alternatives rejected: migrating the v1 keys (a one-time reset is enough for a POC).
- Source: `src/settings.rs`, `src/ui.rs`.

### D-2026-12-04-11. Keys and settings per provider: providers.<id> in the configuration

- Decision: the configuration holds the settings of each provider under `providers.<id>` (`providers.elevenlabs`: `api_key`, `voice_id`, `model_id`, `stt_models`; `providers.pocket`: `base_url`, `voices`; see `local/README.md`). The old fields (`elevenlabs.*`, `scribe.models`, `tts.base_url`, `tts.voices`) are still read when the new location is absent. The ElevenLabs key is shared by Scribe and TTS, and the page field stays the fallback. Configured lists now complete the code lists instead of replacing them (amends D-2026-12-03-12 and D-2026-12-03-15). An unknown `tts.provider` stays an error. The schema stays defined once in `src/config.rs` (D-2026-12-04-3).
- Why: a key and its lists belong to one provider; existing files must keep working.
- Alternatives rejected: providers declared in the configuration (the page can only drive APIs it has code for); dropping the old fields (breaks existing files).
- Source: `src/config.rs`, `local/README.md`, `local/config.example.json`.

### D-2026-12-04-10. ElevenLabs TTS models and voices come from its API; Scribe models and Pocket voices stay in code

- Decision: `GET /v1/models` keeps the `can_do_text_to_speech` models that list French, minus `eleven_turbo_v2` and `eleven_turbo_v2_5` (deprecated) and `eleven_v4` and `eleven_v4_turbo` (documented as Text to Dialogue only; not tried with a key). `GET /v2/voices` reads "My voices", all pages of 100, filtered by `verified_languages`. The lists load when ElevenLabs is selected and stay for the page session; « Actualiser » reloads them. A failure shows a French error and Pocket TTS stays usable.
- Why: the `JALON_2.md` rule (the API when it exists, else a list, no invented endpoint); D-2026-12-03-12 and D-2026-12-03-15 still hold for Scribe and Pocket.
- Alternatives rejected: the shared voice library (out of scope); keeping the lists in `localStorage` (stale).
- Source: `src/elevenlabs.rs`, `src/ui.rs`.

### D-2026-12-04-9. ElevenLabs TTS streams raw PCM over HTTP, one request per sentence

- Decision: `POST /v1/text-to-speech/{voice_id}/stream?output_format=pcm_24000`, with the `xi-api-key` header sent by the browser (CORS `*`) and the JSON body `{text, model_id}`, no `language_code`. A `PcmStream` decoder sits next to `WavStream`; the `Speaker` queue, interruption and `Player` are unchanged. Consequence: like the LLM keys (D-2026-12-03-10), the ElevenLabs key reaches the browser.
- Why: no new dependency and incremental playback.
- Alternatives rejected: MP3 with a decoder crate (symphonia is MPL-2.0, refused by `deny.toml`); the `stream-input` WebSocket with a `tts_websocket` token (another protocol and queue, later); `decodeAudioData` (not incremental).
- Source: `src/tts.rs`, `src/elevenlabs.rs`.

### D-2026-12-04-8. TTS and STT providers are connectors behind one interface each

- Decision: `TtsProvider` (Pocket TTS, ElevenLabs) and `SttProvider` (ElevenLabs Scribe) in `src/config.rs` declare id, label, authentication mode (`None`, `ApiKeyHeader`, `SingleUseToken`), models, voices and defaults through exhaustive matches, so a new provider (OpenAI, xAI) must declare them all. `src/stt.rs` (`SttSession`, `SttEvent`, `CommitStrategy`) hides Scribe from the page; `Speaker` dispatches the request per connector; the provider menu shows only connectors the page can drive.
- Why: `AGENTS.md` "Target architecture"; providers expose lists and authentication differently (ElevenLabs single-use tokens, server-minted tokens elsewhere).
- Alternatives rejected: trait objects (async methods need boxing; one implementation per direction today); providers declared in the configuration.
- Source: `src/config.rs`, `src/stt.rs`, `src/tts.rs`.

---

## 2026-12-04: Local dev proxy and configuration API

Mad gave BB8 full autonomy on this work (2026-12-04, 10:20): every point below was decided by BB8 and is listed in the commit message. Context: the browser-only principle, the dev-only proxy and the ElevenLabs-shaped protocol recorded in `AGENTS.md` ("Target architecture").

### D-2026-12-04-7. Protocol error messages are in English; the page presents them in French

- **Decision.** Messages that travel in the browser-to-proxy contract — including `detail.message` of the ElevenLabs-shaped envelope and the errors of the shared parser in `config.rs` — are in English. The page translates them for the French interface.
- **Why.** The protocol, the proxy's other errors and the documentation are already in English. A French `detail.message` mixed the contract with the UI. The app itself stays French-first.
- **Alternatives rejected.** Leaving the shared parser in French and documenting the exception. Translating the whole error envelope, including `detail.status`, into French.
- **Source.** Butler review of pull request #5, decided by BB8 on 2026-12-04.

### D-2026-12-04-6. The page reads the configuration from the proxy, and falls back to the static file

- **Decision.** The page first calls `GET /api/v1/voicemesh/config`. Trunk forwards `/api/` to the proxy (`Trunk.toml`), so the call is same-origin. If no proxy answers (or Trunk answers with `index.html`), it reads `local/config.local.json` from the bundle as before. The "Configuration" panel shows an editor (a JSON text area with "Enregistrer" and "Recharger") only when the proxy served the configuration; a saved configuration is applied at once for the engines, the voices and the TTS base URL. A change to the Scribe model takes effect at the next « Démarrer », because the WebSocket URL is built when the session starts. « Recharger » asks for confirmation when the editor has unsaved changes, and keeps the editor if the proxy no longer answers.
- **Why.** `just serve` and a static `dist/` keep working without the proxy; the page needs no CORS because the proxy is reached through Trunk, so no other website can read the keys that `GET` returns.
- **Alternatives rejected.** The page calling `http://127.0.0.1:8787` directly: needs CORS headers on a route that returns keys. Dropping the static file: breaks `just serve` and the milestone 1 behaviour.
- **Source.** `src/config_fetch.rs`, `src/ui.rs`, `Trunk.toml`.

### D-2026-12-04-5. The dev proxy listens on loopback only and returns keys in clear

- **Decision.** The proxy refuses a non-loopback `--listen`; every request must carry a local `Host` (DNS rebinding) and, if present, a local `Origin`; `PUT` needs `Content-Type: application/json` (a browser then preflights it); the file is written with mode 600. `GET` returns the file as saved, **keys included**, and the page needs them (it mints the Scribe token and calls the LLM with them).
- **Why.** The proxy is local and dev-only (Mad, 2026-12-04), so a masked `GET` would only make the editor and the page more complex: a masked key would have to be merged back on `PUT`. The checks are a few lines and close the cheap attacks from a web page in the same browser.
- **Alternatives rejected.** Masking keys in `GET` (needs merge logic, the page needs the real key anyway). An authentication token (nothing to protect it with in a dev setup).
- **Source.** `proxy/src/lib.rs`.

### D-2026-12-04-4. The configuration loads at startup; a `PUT` applies at once; a hand edit needs a restart

- **Decision.** The proxy loads and validates the file at start-up and keeps it in memory (a missing file is `{}`; an invalid file stops the proxy with a clear message). `PUT` validates, writes the file atomically (temporary file, then rename), then updates the memory. There is no file watcher: after editing `local/config.local.json` by hand, restart `just dev`, or reload the page after a `PUT` from the editor.
- **Why.** The simplest approach that is consistent: one writer (the proxy), no watcher dependency, no half-read file. Editing from the page, which is the new way, is instant anyway.
- **Alternatives rejected.** Hot reload with a file watcher (a dependency and races with the proxy's own writes for no gain). Reading the file on every request (simple too, but an invalid hand edit would then break a running session instead of failing at start).
- **Source.** `proxy/src/lib.rs` (`ConfigStore`).

### D-2026-12-04-3. The schema has one definition: the page's `config.rs`, included by the proxy

- **Decision.** `src/config.rs` is pure (no browser API; the fetching moved to `src/config_fetch.rs`) and the proxy includes it with `#[path]` to validate a `PUT` body with the page's own parser. A body is accepted if it is a JSON object that `parse_config` accepts; an unknown `tts.provider` is an error, as is a wrongly typed field. Unknown fields are kept and ignored, and the text is saved exactly as sent (no re-serialisation, so formatting and key order stay). The schema gains `tts.provider` (`pocket` or `elevenlabs`, default `pocket`) and `elevenlabs.voice_id` / `elevenlabs.model_id` (default `eleven_flash_v2_5`); they are parsed and validated but the page still speaks with Pocket TTS until the ElevenLabs connector exists.
- **Why.** A second schema in the proxy would drift from the page's. The ElevenLabs field names (`voice_id`, `model_id`) are those of its text-to-speech API. A common crate would be cleaner but is more than this step needs.
- **Alternatives rejected.** TOML (a second parser in the page, and the existing `local/config.local.json` convention, the `just secrets` check and the example would all change). A JSON Schema file (another tool for the same checks). Validating in the page only (the proxy could then save a file that fails at the next start).
- **Source.** `src/config.rs`, `proxy/src/lib.rs`, `local/config.example.json`.

### D-2026-12-04-2. The configuration route follows the ElevenLabs conventions: `/v1/voicemesh/config`

- **Decision.** `GET` and `PUT /v1/voicemesh/config`, JSON bodies, and errors shaped like ElevenLabs': `{"detail": {"status": "invalid_configuration", "message": "…"}}`, with 422 for an invalid body (415 for a wrong content type, 403 for a non-local caller, 500 if the file cannot be written). ElevenLabs has no configuration route, so only the conventions apply here: the `/v1/` prefix, the `detail` envelope and the status codes. The ElevenLabs routes themselves (`/v1/text-to-speech/{voice_id}/stream`, `/v1/single-use-token/realtime_scribe`, the Scribe WebSocket) are not proxied yet.
- **Why.** Mad's decision: no custom protocol; the rest of the proxy API will sit under the same `/v1/` prefix.
- **Source.** `proxy/src/lib.rs`; ElevenLabs API reference.

### D-2026-12-04-1. The dev proxy is a Rust workspace member, `proxy/`, built with axum

- **Decision.** A second crate, `voicemesh-proxy` (axum 0.8 on tokio, `http1` and `json` features only), a workspace member next to the page crate, so it never goes through the WASM target. `just proxy` runs it (default `127.0.0.1:8787`, file `local/config.local.json`, overridable with `--listen`, `--config` or `VOICEMESH_CONFIG`); `just dev` builds it, starts it with Pocket TTS and Trunk, and stops it on Ctrl+C. `just check` and `just test` now cover the whole workspace (host lints and tests), while the browser lint stays on the page crate. `local/config.local.json` stays the one configuration file, git-ignored as before.
- **Why.** The ElevenLabs-shaped API routes still to come (streaming TTS, token minting, a WebSocket relay) need an async streaming server, which axum gives; a synchronous micro server would be replaced soon. It stays small and local.
- **Alternatives rejected.** Extending Trunk's `[[proxy]]` (cannot save a file). A script in another language (the project is Rust, with `pcm-worklet.js` as the only JavaScript file).
- **Source.** `proxy/`, `justfile`, `Cargo.toml`.

---

## 2026-12-03: Milestone 2 conversation loop

Points marked **(Mad to confirm)** were left open by `JALON_2.md` and decided by BB8 with the smallest reasonable choice; they are listed in the pull request.

### D-2026-12-03-23. Smart Turn runs on the fp32 graph, in WebAssembly, on the main thread (Mad to confirm)

- **Decision.** Smart Turn v3.2 runs with tract 0.23.11 in the page, from `smart-turn-v3.2-gpu.onnx` (fp32, 32 MB), not the int8 `smart-turn-v3.2-cpu.onnx` (8 MB). Inference runs on the main thread, once per pause. `simd128` is enabled for the wasm target (`.cargo/config.toml`).
- **Why.** Once optimized by tract, the int8 graph gives wrong probabilities (0.28 instead of 0.97 from onnxruntime on the same input); the unoptimized int8 graph is right but slower than the optimized fp32 one. The fp32 graph matches onnxruntime (0.8497 vs 0.8497). Measured on BB8's machine in headless Chrome (release build): model load 0.24 s, one Smart Turn inference 260 to 290 ms, features 4 ms, one VAD frame (32 ms of audio) 0.35 ms. So Smart Turn adds about 0.3 s after the 200 ms pause, far from the 12 ms announced for onnxruntime on CPU; the page freezes during that time.
- **Alternatives rejected.** The int8 graph: wrong results. onnxruntime-web: a JavaScript dependency, against the single-JS-file rule. A Web Worker: possible next step if the freeze is felt, but it needs a second wasm entry point and more code.
- **Source.** `src/turn.rs`, test `models_match_onnxruntime` (`just test-models`); reference values from the official onnxruntime and transformers feature extractor.

### D-2026-12-03-22. Turn-taking parameters follow Pipecat's defaults

- **Decision.** Silero VAD threshold 0.7 on 32 ms frames; speech starts after 6 voiced frames (~0.2 s) and a pause after 6 silent frames (~0.2 s); at each pause Smart Turn gets the last 8 s of the turn (with ~0.2 s before speech start), and the turn ends if its probability is at least 0.5; otherwise the turn ends anyway after ~3 s of silence. The VAD state is reset every 5 s of audio, as in Silero's reference code.
- **Why.** These are the values of Pipecat's `SileroVADAnalyzer` and `LocalSmartTurnAnalyzerV3`; tuning comes after Mad's listening tests.
- **Source.** `src/turn.rs` (`TurnParams`), Pipecat and Smart Turn repositories.

### D-2026-12-03-21. Local turn-taking drives Scribe in manual commit; Scribe's VAD is the fallback (Mad to confirm)

- **Decision.** In the "Locale" mode the Scribe session opens with `commit_strategy=manual`, and the page sends `commit: true` when the local detector ends the turn. A menu switches to "Repli : VAD de Scribe" (`commit_strategy=vad`, as in milestone 1); the page also falls back to it at start, with the reason shown, when the models are missing or fail to load. Barge-in: in local mode, speech detected by the VAD while the reply plays; in fallback mode, a non-empty partial transcript. A mode change applies at the next session.
- **Why.** The documentation says manual commit is the strategy for an external turn detector; manual mode still auto-commits after about 36 s of uncommitted audio. Keeping the fallback lets milestone 2 work without the models.
- **Arrêter in fallback mode.** The documentation describes `commit: true` only for manual sessions, and whether a `vad` session accepts it cannot be tried without a key. So in a `vad` session Arrêter never sends `commit: true`: it sends the audio left followed by 0.6 s of silence (twice the 0.3 s threshold), which the server's VAD commits by its documented behaviour; the 3 s limit of Arrêter still applies (review of PR #3).
- **Uncertain.** Whether the server's VAD commits on silence sent faster than real time; whether a commit on a segment shorter than 2 s returns text. Not testable without a key.
- **Source.** Scribe guide "Transcripts and commit strategies"; `src/scribe.rs`, `src/ui.rs`.

### D-2026-12-03-20. The models are downloaded, pinned and checked, never committed

- **Decision.** `just models` downloads `silero_vad_16k_op15.onnx` (Silero VAD, commit `446da2a`, MIT) and `smart-turn-v3.2-gpu.onnx` (Smart Turn v3, Hugging Face revision `f766f81`, BSD-2-Clause) into `local/models/` and checks their SHA-256. The op15 Silero graph is used because it has no `If` operator.
- **Why.** Licenses checked on 2026-12-03 (Silero `LICENSE` file: MIT; Smart Turn model card and repository: BSD-2-Clause). Large binary files do not belong in the repository.
- **Source.** `justfile`, `local/README.md`.

### D-2026-12-03-19. Whisper features computed in Rust

- **Decision.** `src/mel.rs` reproduces the transformers `WhisperFeatureExtractor` used by Smart Turn: 8 s window (left-padded with zeros), normalization, 400-point FFT, hop 160, 80 Slaney mel bands, log10, clamp at max − 8, then (x + 4) / 4.
- **Why.** Smart Turn expects exactly these features; tests compare them with the Python values to 1e-3.
- **Source.** `src/mel.rs` tests; Smart Turn `inference.py`.

### D-2026-12-03-18. The interrupted reply stays in the history; history restarts at each Start

- **Decision.** On barge-in, the voice stops, the LLM stream is aborted, and the partial reply is kept in the history with "[…interrompu]". The same applies when the stream fails or times out midway (error line shown, then the cut reply kept), so that the history matches what was shown and heard. Pressing Démarrer starts a new conversation.
- **Why.** The model then knows what the user heard. A new session is a new conversation for a POC.
- **Source.** `src/conversation.rs`.

### D-2026-12-03-17. Timeouts: LLM 30 s, Arrêter 3 s

- **Decision.** An LLM call without an answer after `llm.timeout_secs` (30 s by default) is aborted and an error line is shown. Arrêter waits for the last `committed_transcript` at most 3 s, then closes the microphone and the socket.
- **Why.** `JALON_2.md` asks for a maximum delay, without a value; these keep a slow reasoning model usable and a stop that feels immediate.
- **Source.** `src/config.rs`, `src/ui.rs`.

### D-2026-12-03-16. Streaming LLM reply, read sentence by sentence (Mad to confirm)

- **Decision.** The LLM is called with `stream: true` (server-sent events; a non-streamed JSON answer is also accepted). The text is cut into sentences as it arrives (at least 12 characters, cut after `.`, `!`, `?`, `…` or a newline), Markdown marks are removed, and each sentence is sent to Pocket TTS in turn while the previous one plays. Only the LLM reply is read, never the user's transcript. A default French system prompt asks for short spoken answers without Markdown; `llm.system_prompt` in the config replaces it.
- **Why.** The first sound comes after the first sentence, not after the whole reply. `JALON_2.md` leaves streaming open and says the transcript is "probably" not read any more.
- **Source.** `src/llm.rs`, `src/tts.rs`.

### D-2026-12-03-15. Voice list in the configuration, filtered by language (Mad to confirm)

- **Decision.** The voices come from `tts.voices` in the config, or a built-in list of the Pocket TTS catalogue (estelle first, French). Each voice has a language (the speaker's own); the language menu lists French first, then the others, then "Toutes les langues". A voice change applies at the next sentence. Pocket TTS loads one language model at a time, so with `--language french` every voice speaks French with its own timbre; the language filter only sorts the voices by the speaker's language. The menu is therefore labelled « Voix par langue d'origine », with a hint that the spoken language is the server's `--language` (review of PR #3).
- **Why.** `pocket-tts serve` has no endpoint that lists voices (checked in its source on 2026-12-03).
- **Source.** `src/config.rs`, `src/settings.rs`.

### D-2026-12-03-14. Pocket TTS is reached through a Trunk proxy

- **Decision.** `Trunk.toml` proxies `/pocket-tts/` to `http://localhost:8000/`; the page posts `text` and `voice_url` (a catalogue voice name) as multipart form data to `/pocket-tts/tts` and plays the streamed WAV (mono, 16-bit, 24 kHz) as it arrives.
- **Why.** The server's CORS only allows `http://localhost:3000` and kyutai.org; the proxy makes it same-origin. Contract read in the Pocket TTS source (`POST /tts`, `GET /health`) and checked against a fake server, not against the real model.
- **Alternatives rejected.** Running Pocket TTS on port 3000: blocks that port and couples two servers. Patching Pocket TTS: not ours.
- **Source.** `Trunk.toml`, `src/tts.rs`.

### D-2026-12-03-13. TTS engine: Kyutai Pocket TTS on Mad's machine (Mad to confirm)

- **Decision.** Replies are read by Pocket TTS (`pocket-tts serve --language french`), not by Eleven v4 Turbo.
- **Why.** `JALON_2.md` reopened the TTS choice and recommended Pocket TTS (open weights, official French, streaming, audio stays on the machine); Mad's instruction for this milestone was to go with it. `BRIEF.md` keeps its original decision with an update note. Weights are CC BY 4.0, with a no-voice-cloning-without-consent clause; only catalogue voices are used.
- **Source.** `JALON_2.md`, "Choix du moteur TTS".

### D-2026-12-03-12. Scribe model from a list in the configuration

- **Decision.** The Scribe model menu lists `scribe.models` from the config, or `scribe_v3_live` and `scribe_v2_realtime` built in. A change applies at the next session (no reconnection during a session).
- **Why.** No ElevenLabs endpoint lists the realtime transcription models (checked by `JALON_2.md`). `JALON_2.md` allows "the next session".
- **Source.** `src/config.rs`, `src/scribe.rs`.

### D-2026-12-03-11. Every menu switches immediately, persists, and falls back

- **Decision.** The LLM engine, Scribe model, voice language, voice and end-of-turn mode menus save their choice in `localStorage` (`voicemesh.llm.engine.v1`, `voicemesh.scribe.model.v1`, `voicemesh.tts.language.v1`, `voicemesh.tts.voice.v1`, `voicemesh.turn.mode.v1`). A saved value that is no longer in the list is replaced by the first entry. The next LLM turn uses the engine selected at that moment. There is no fixed default engine: the first engine of the config is selected.
- **Source.** `src/settings.rs`, `src/ui.rs`.

### D-2026-12-03-10. Runtime configuration in `local/config.local.json`; keys live there (Mad to confirm)

- **Decision.** The page reads `local/config.local.json` at start-up (copied by Trunk with the `local/` folder). It holds the LLM engines (`id`, `label`, `base_url`, `model`, optional `api_key`, sent as `Authorization: Bearer`), the optional ElevenLabs key, the Scribe models, the TTS URL and voices, and the model paths. The file and `local/models/` are git-ignored; `local/config.example.json` holds placeholders only; `just secrets` (run by `just check`) fails if a local file is tracked or a tracked file looks like it holds a key. When the config has an ElevenLabs key it wins and the page field is disabled; otherwise the page field of milestone 1 (D-2026-12-03-4) still works.
- **Why.** `JALON_2.md` says endpoints and keys stay in the config, not in the interface, without rewriting D-2026-12-03-4; the admin page and encryption remain out of scope. Keeping the page field avoids breaking milestone 1.
- **Consequence.** The keys are served in clear to the browser and copied into `dist/local/` (git-ignored): `dist/` must never be published. This is no worse than the plain `localStorage` of D-2026-12-03-4, but the admin page with encryption is still to come.
- **Source.** `src/config.rs`, `local/README.md`, `JALON_2.md` "À vérifier".

### D-2026-12-03-9. The anti-aliasing filter is in Rust, not in the worklet (Mad to confirm)

- **Decision.** `pcm-worklet.js` now only mixes to mono and posts 1 024-sample float blocks at the device rate. `src/resample.rs` resamples to 16 kHz with a windowed-sinc low-pass (Kaiser, β ≈ 7.86, cutoff 7.2 kHz, kernel half-width of 24 periods of the lower rate); the output does not depend on the block size. This replaces the box filter of D-2026-12-03-5 and the linear interpolation for devices under 16 kHz.
- **Why.** `JALON_2.md` places the filter in `pcm-worklet.js` but asks for its tests to run in `just check` without a browser: in Rust they do. The local VAD and Smart Turn need the 16 kHz float samples in Rust anyway. Tests: speech band flat within ±0.2 dB at 44.1 and 48 kHz, energy above 8.5 kHz attenuated by more than 60 dB, against the old box filter.
- **Source.** `src/resample.rs`, `JALON_2.md` step 2.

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
- **ASR:** ElevenLabs Scribe v3 Live over a WebSocket (no WebRTC). **TTS:** ElevenLabs Eleven v4 Turbo, same key (replaced by Pocket TTS for milestone 2, see D-2026-12-03-13).
- **End of turn:** automatic send after silence plus a grace period of about 300 ms, with a live subtitle; barge-in cuts the TTS voice immediately.
- **Success criterion:** human feel (does the conversation feel natural), no numeric latency target; the on-screen chrono of milestone 1 is enough for now.
- **Hand-off layer** (small fast model plus keyword delegation to the LLM): removed from the POC to keep it simple; everything goes to the LLM.
- **Keys:** stored in the browser through an admin page, encrypted at rest; no local key server.
- **Language:** French first.
