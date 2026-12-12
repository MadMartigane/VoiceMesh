# AGENTS.md

Instructions for AI coding agents working on this repository.

## Project

`VoiceMesh` is a proof of concept (POC) of a fluid voice conversation with an LLM, running entirely in the browser. The browser app is a complete conversation loop: microphone capture, ElevenLabs Scribe (speech to text) over a WebSocket, a local end-of-turn detection (Silero VAD plus Pipecat Smart Turn v3, in WebAssembly), an LLM through an OpenAI-compatible API, and the reply read aloud by the text-to-speech provider chosen in the page (ElevenLabs, or Pocket TTS running on Mad's machine), each provider behind a connector interface. The LLM triggers no real action: it is a conversational partner, not an agent. The functional source of truth of the POC is [`BRIEF.md`](BRIEF.md) (in French); the current step is [`JALON_2.md`](JALON_2.md). The long-term vision is [`VISION.md`](VISION.md) (in French).

The stack follows `coach-tools`: Rust compiled to WebAssembly, Leptos 0.8 in client-side rendering, built with Trunk. One crate for milestone 1; split into a core crate only if it grows.

## Language

- Code, comments, documentation, commit messages: English. The UI text is in French. `BRIEF.md`, `JALON_1.md`, `JALON_2.md`, `RULES.md` and `VISION.md` stay in French.
- Talk with the user in the user's language.

## Target architecture (design principle)

The source of truth for the long-term vision is [`VISION.md`](VISION.md) (in French; a first draft, to be iterated on). New work must move towards that vision, never away from it.

The long-term direction is a voice module decoupled from the agent harness, with a front-end and a back-end. The front-end handles audio capture and playback and talks only to the back-end. The back-end is the Rust app itself, running locally on the harness machine: it serves the front-end page, exposes the VoiceMesh API, and is the only component that talks to the outside world, with no exception (speech to text, text to speech, and the harness through the Agent Client Protocol, ACP). See [`VISION.md`](VISION.md).

Today ElevenLabs is the TTS provider for testing, behind a swappable connector interface; that choice is temporary. Pocket TTS and the Trunk dev proxies are development conveniences, not part of the target.

Decisions recorded by Mad on 2026-12-04, for the current development setup:

- **Proxy hosting is out of scope for now.** Where a thin proxy is needed (for example to keep an API key out of the browser), it runs locally in development only. How a proxy would be hosted in production is explicitly out of scope and will be decided later.
- **The browser-to-proxy protocol follows the ElevenLabs API shape.** Any protocol between the browser and a proxy reuses the ElevenLabs API's message and streaming conventions instead of inventing a custom protocol. *Under revision:* [`VISION.md`](VISION.md) (section "Protocole entre le front-end et le back-end") says this rule is to be revisited, because the VoiceMesh API is now the product rather than a development proxy; its new wording is not decided yet.

## Discussion before implementation

Universal interaction rule (stated by Mad on 2026-12-07; it governs every interaction between BB8 and Mad, on every project, and overrides any eagerness to act on ideas). There is always an open discussion phase. Mad evoking, describing or brainstorming an idea does not authorize implementation. The sequence is: we discuss, we listen to each other, Mad verifies, we re-read, and only when Mad says "OK, on est aligné" or gives an equivalent explicit go does BB8 start implementing (branch, code, commit, pull request, mission). Until then BB8 only discusses, answers and proposes; when in doubt, it asks whether Mad wants it implemented now and waits for the answer.

## Working principle

- Mad and BB8 defined the functional brief together; Mad validated it. After that validation BB8 works autonomously: it implements, tests and opens pull requests without waiting for validation between steps. Mad reviews at the pull request stage only. This autonomy starts only once implementation has been authorized by the explicit go required in "Discussion before implementation" above, which takes precedence.
- When BB8 hits a blocking undecided point, it launches a subagent with the full context and asks it to decide. The decision and its reason are logged in `DECISIONS.md`.
- This is a POC: there is no real risk, and mistakes are allowed and expected. Say so in the pull request when something is uncertain, and move on.
- Do not reinvent the wheel (standing rule stated by Mad on 2026-12-07). Before building any component, always check first (1) whether an existing standard or framework already fits the need, and (2) whether existing Rust libraries (crates) already cover it. Build something custom only when neither does, and record in `DECISIONS.md` what was checked and why it did not fit.

## Branches

- `main`: stable. Never commit to it directly, never push to it. Only a pull request from `develop` to `main` is allowed to ship to production.
- `develop`: the integration branch (since milestone 2, `JALON_2.md`). Never commit to it directly, never push to it. Every feature branch is created from `develop` and merged into `develop`.
- Every change goes through a pull request from a `feat/<name>` branch (or `fix/<name>`, `docs/<name>`, `chore/<name>`) created from `develop` and targeting `develop`, never `main` directly.
- Default starting point (set by Mad on 2026-12-04): when Mad asks for a feature without naming a base branch or giving a contrary order, BB8 starts from an up-to-date `develop` and creates a new feature branch from it before doing any work.
- The durable rules of [`RULES.md`](RULES.md) (Butler review of each pull request) apply.
- Never merge a pull request, never deploy, never force-push or rewrite published history. Mad merges.

## Commits

Use Conventional Commits: `feat`, `fix`, `docs`, `style`, `refactor`, `test`, `chore`, `perf`, `build`, `ci`. Keep one logical change per commit. Commits are authored with the BB8 identity (`BB8 <16032786+MadMartigane@users.noreply.github.com>`).

## Versioning

The version is `[package] version` in `Cargo.toml` (SemVer). Never edit it by hand: it is bumped by a release step that Mad triggers.

## Secrets

Never commit a secret: no API key, no token, no `.env` file. Endpoints and keys live in `local/config.local.json`, which is git-ignored, as are the models in `local/models/`; only `local/config.example.json` (placeholders, no key) and `local/README.md` are committed. The dev proxy (`proxy/`) serves and saves that file; its `GET /v1/voicemesh/config` returns the keys in clear, which is accepted because the proxy is local, dev-only and listens on `127.0.0.1` only. Without a key in the config, the ElevenLabs key typed in the page stays in the browser (`localStorage`). `just check` runs `just secrets`, which fails if a local file is tracked or a tracked file looks like it holds a key. `.env` files are git-ignored. Never publish `dist/`: it holds a copy of `local/`. Do not paste a real key in a test, a log or a pull request.

## Platform constraints

- The dev proxy (`proxy/`, crate `voicemesh-proxy`, axum) is a workspace member that never targets WebAssembly. `just proxy` runs it alone, `just dev` starts it with Pocket TTS and Trunk. It listens on `127.0.0.1:8787`, which Trunk forwards `/api/` to, and serves `GET` and `PUT /v1/voicemesh/config`: the configuration is loaded at start-up, a `PUT` is validated with the page's own parser (`src/config.rs`, shared by `#[path]`) then written atomically and applied at once, and a hand edit of the file needs a restart. Its API follows the ElevenLabs conventions (`/v1/`, JSON, `{"detail": …}` errors); never invent a custom protocol. Development only, no production hosting (Mad, 2026-12-04).
- A browser needs a user gesture to start audio: create or resume the `AudioContext` inside the click handler of the Start button.
- A browser cannot set headers on a WebSocket: Scribe is opened with a single-use token (`sutkn_…`, valid 15 minutes, consumed on first use) in the `token` query parameter, never with the API key.
- The microphone needs a secure context: `localhost` or HTTPS.
- The only JavaScript file allowed is `pcm-worklet.js` (the audio worklet, which cannot be written in Rust). It only mixes to mono and posts float blocks; resampling, VAD and Smart Turn are Rust. Everything else is Rust.
- Pocket TTS (`pocket-tts serve`, port 8000) only allows the CORS origins `localhost:3000` and kyutai.org: the page reaches it through the Trunk proxy `/pocket-tts/` (`Trunk.toml`). A production bundle needs the same proxy in front of it.
- The Z.ai Coding Plan API sends no CORS header either: an engine with `"base_url": "/zai-coding"` works only behind the Trunk dev proxy (`Trunk.toml`), which forwards the browser's `Authorization` header to `api.z.ai` and listens on `127.0.0.1` only. A production bundle needs the same proxy in front of it (a static server answers `index.html`); never publish `dist/` or expose the proxy.
- The turn-taking models are not committed: `just models` downloads them with pinned URLs and SHA-256. tract mis-computes the int8 Smart Turn graph once optimized, so the fp32 graph is used; `just test-models` checks both models against onnxruntime reference values.
- Model inference runs on the browser's main thread.

## GitHub access

- Every GitHub mutation (creating repositories, branches, pushes, pull requests, comments) goes through the GitHub CLI (`gh`) logged in as MadMartigane on BB8's machine. Never use the Grok or Cursor GitHub integrations for mutations; they may stay in use for reads.
- The credential is a `gh` OAuth token with the `repo`, `workflow`, `read:org` and `gist` scopes, stored by `gh` in `~/.config/gh/hosts.yml` (mode 600), and git uses it via `gh auth setup-git`. It is never copied into the repository, a commit, a log or a message.
- Any `Resource not accessible by integration`, 403 or 401 on a GitHub action triggers a credential check before anything is reported to Mad: `gh auth status`, then `gh api -i user` to read the `X-Oauth-Scopes` header, then `gh api repos/MadMartigane/VoiceMesh --jq .permissions`. Report the exact result of that check, not a guess.
- If the token is missing or revoked, re-authorize with `gh auth login --web --scopes repo,workflow` (device flow, Mad signed in to GitHub in BB8's browser), then `gh auth setup-git`.

## Butler review workflow

- Butler (Mad's other agent) reviews BB8's pull requests. He has the same GitHub rights as BB8: the MadMartigane account through the `gh` CLI. His comments therefore appear under MadMartigane.
- BB8 follows each open pull request continuously through GitHub notifications for new comments and new pushes on the branch. No polling loop.
- Butler posts his review findings as comments on the pull request itself, never in another channel, and never merges.
- BB8 is very critical of Butler's findings. The default stance is skepticism: a finding is not applied just because Butler stated it. Before any change, BB8 verifies each finding independently against the code and the validated brief (`BRIEF.md`, the current `JALON_*.md`).
- BB8 challenges every finding before applying it:
  - if the finding is confirmed, BB8 fixes it with a conventional commit on the same branch;
  - if it is not, BB8 contests it in a reply comment on the pull request, with the reason.
- Mad still merges. Neither BB8 nor Butler merges, deploys or force-pushes.

## Verification

Run `just check` before every commit. It runs formatting, the lints for the host (the page and the proxy) and the browser target (the page), the tests of the whole workspace, then a debug Trunk build. `just build` runs the production Trunk build. Before a change is finished, run the test or the scenario that covers it. Browser behaviour that needs a microphone, a real ElevenLabs key, a configured LLM engine or a running Pocket TTS server cannot be run by an agent: say so in the pull request and describe what Mad should see.
Never use `git commit --no-verify` without the user's approval.
The pre-commit hook in `.githooks/pre-commit` runs `just audit` (cargo-deny). It needs network access. Enable it with `git config core.hooksPath .githooks`.
