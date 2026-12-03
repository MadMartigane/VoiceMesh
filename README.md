# VoiceMesh

Proof of concept of a fluid voice conversation with an LLM, running in the browser (Rust + WebAssembly). The functional brief is [`BRIEF.md`](BRIEF.md) (in French); the current step is [`JALON_1.md`](JALON_1.md).

## Status

Milestone 1 (skeleton): the page opens the microphone, streams the audio to ElevenLabs Scribe v3 Live over a WebSocket opened with a single-use token, and shows the partial and committed transcripts. No LLM and no TTS yet.

## Development setup

Install these tools per user. They need no `sudo`.

1. Install [rustup](https://rustup.rs). Inside the repository, rustup reads `rust-toolchain.toml` and installs the pinned Rust version, its components and the `wasm32-unknown-unknown` target.
2. Install Trunk 0.22.1 from its [release page](https://github.com/trunk-rs/trunk/releases). Place the binary in `~/.cargo/bin`.
3. Install the task runner once with `cargo install --locked just`, and the dependency auditor with `cargo install --locked --version 0.20.2 cargo-deny`.
4. Enable the Git hooks once with `git config core.hooksPath .githooks`. The pre-commit hook runs `just audit`, which needs network access.
5. Run `just dev`, then open <http://localhost:8080> (the microphone needs `localhost` or HTTPS).
6. Paste your ElevenLabs API key, press "Enregistrer", then "Tester la clé": the page shows the beginning of a single-use token. Press "Démarrer" and speak.
7. Run `just check` before every commit: formatting, the host and browser lints, then the tests. `just build` makes the production bundle in `dist/`.

The key stays in this browser's `localStorage`, in plain text for milestone 1 (encryption comes with the admin page). It is only sent to `api.elevenlabs.io`. Never commit a key.

## Branches

- `main`: stable. Every change goes through a pull request from a `feat/<name>` branch; Mad reviews and merges.

Commits follow [Conventional Commits](https://www.conventionalcommits.org/). See [`AGENTS.md`](AGENTS.md) for the working rules and [`DECISIONS.md`](DECISIONS.md) for the decisions and their reasons.

## License

MIT, see [`LICENSE`](LICENSE).
