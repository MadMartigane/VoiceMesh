# VoiceMesh

Proof of concept of a fluid voice conversation with an LLM, running in the browser (Rust + WebAssembly). The functional brief is [`BRIEF.md`](BRIEF.md) (in French); the current step is [`JALON_2.md`](JALON_2.md) (milestone 1: [`JALON_1.md`](JALON_1.md)).

## Status

Milestone 2 (conversation loop), on `feat/jalon-2`:

- The microphone audio is resampled to 16 kHz in Rust with a real anti-aliasing filter, then streamed to the speech-to-text provider and model chosen in menus (today ElevenLabs Scribe) over a WebSocket opened with a single-use token.
- End of turn is decided in the browser: Silero VAD detects speech and pauses, Pipecat Smart Turn v3 judges whether the sentence is finished, then the page commits the segment to Scribe (`commit_strategy=manual`). Both models run in WebAssembly with [tract](https://github.com/sonos/tract). If the models are missing, the page falls back to Scribe's own VAD.
- Each non-empty committed text goes to the selected OpenAI-compatible LLM (`/chat/completions`, streamed). The reply is shown and read aloud sentence by sentence by the text-to-speech provider, model and voice chosen in menus: ElevenLabs (models and voices listed by its API, streamed as raw 24 kHz PCM) or [Pocket TTS](https://github.com/kyutai-labs/pocket-tts) running on the same machine.
- Speaking while the reply plays cuts the voice at once (barge-in). "Arrêter" commits the last segment, waits for its text (3 s at most), then closes.

What an agent could not check (no microphone, no real keys): see the pull request.

## Development setup

Install these tools per user. They need no `sudo`.

1. Install [rustup](https://rustup.rs). Inside the repository, rustup reads `rust-toolchain.toml` and installs the pinned Rust version, its components and the `wasm32-unknown-unknown` target.
2. Install Trunk 0.22.1 from its [release page](https://github.com/trunk-rs/trunk/releases). Place the binary in `~/.cargo/bin`.
3. Install the task runner once with `cargo install --locked just`, and the dependency auditor with `cargo install --locked --version 0.20.2 cargo-deny`.
4. Enable the Git hooks once with `git config core.hooksPath .githooks`. The pre-commit hook runs `just audit`, which needs network access.
5. Configure the app: either edit the "Configuration" panel of the page once `just dev` runs (the dev proxy creates `local/config.local.json` on the first save), or copy `local/config.example.json` to `local/config.local.json` and fill in your LLM engines (base URL, model, key) and, if you want, the ElevenLabs key (`providers.elevenlabs.api_key`, shared by Scribe and ElevenLabs text to speech). See [`local/README.md`](local/README.md) for the schema. This file is git-ignored; never commit it. For the Z.ai GLM Coding Plan, set `"base_url": "/zai-coding"` with a key from the "Personal Coding Plan" tab: its API sends no CORS header, so the page reaches it through the Trunk dev proxy (`Trunk.toml`). That path exists only behind `just dev` or `just serve`; a static `dist/` has no such route.
6. Run `just models` once: it downloads Silero VAD and Smart Turn v3 into `local/models/` (git-ignored) and checks their SHA-256.
7. Install [uv](https://docs.astral.sh/uv/): `just dev` runs Pocket TTS with `uvx pocket-tts@4.0.1 serve --language french` (port 8000), and waits for its `GET /health` (3 minutes at most). `just dev` also needs `bash` and `curl`, which most systems already have. The first start downloads the model and its Python dependencies. Trunk proxies Pocket TTS at `/pocket-tts/` because its CORS only allows `localhost:3000`.
8. Run `just dev`, then open <http://localhost:8080> (the microphone needs `localhost` or HTTPS). It starts the dev proxy (`127.0.0.1:8787`, which serves and saves the configuration), Pocket TTS (or reuses one that already answers `/health` on port 8000, whatever its language) and Trunk; `Ctrl+C` stops what it started. `just proxy` runs the proxy alone; `just serve` starts Trunk alone (the page then reads the static `local/config.local.json` and cannot save). Choose the LLM engine, the STT provider and model, then the TTS provider, model and voice (ElevenLabs lists load from its API and « Actualiser » reloads them; with Pocket TTS the voice filter is the speaker's language and the spoken language is the server's `--language`), press "Démarrer" and speak.
9. Run `just check` before every commit: secrets check, formatting, the host and browser lints, the tests, then a debug build. `just build` makes the production bundle in `dist/`. `just test-models` compares the two models with onnxruntime reference values (after `just models`).

The dev proxy is development only: it listens on `127.0.0.1`, loads `local/config.local.json` at start-up (restart it after a hand edit; a save from the page applies at once), and its `GET /v1/voicemesh/config` returns the keys in clear. Its routes follow the ElevenLabs API conventions. How a proxy would be hosted in production is out of scope for now.

If `config.local.json` has no ElevenLabs key, the page field of milestone 1 still works: the key typed there stays in this browser's `localStorage`, in plain text (encryption comes with the admin page). Keys of `config.local.json` are copied into `dist/local/`: never publish `dist/`.

## Branches

- `main`: stable. `develop`: integration branch of milestone 2. Work branches start from `develop` and pull requests target `develop`; Mad reviews and merges.

Commits follow [Conventional Commits](https://www.conventionalcommits.org/). See [`AGENTS.md`](AGENTS.md) for the working rules and [`DECISIONS.md`](DECISIONS.md) for the decisions and their reasons.

## Licenses

MIT, see [`LICENSE`](LICENSE). The models are not in the repository: Silero VAD is MIT, Pipecat Smart Turn v3 is BSD-2-Clause, Pocket TTS code is MIT and its weights CC BY 4.0 (attribution; no voice cloning without consent).
