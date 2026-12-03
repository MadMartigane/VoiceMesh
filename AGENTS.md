# AGENTS.md

Instructions for AI coding agents working on this repository.

## Project

`VoiceMesh` is a proof of concept (POC) of a fluid voice conversation with an LLM, running entirely in the browser. The browser app is a complete conversation loop: microphone capture, speech detection, ElevenLabs Scribe v3 Live (speech to text) over a WebSocket, an LLM through an OpenAI-compatible API, and the reply played back with ElevenLabs TTS. The LLM triggers no real action: it is a conversational partner, not an agent. The functional source of truth is [`BRIEF.md`](BRIEF.md) (in French); the current step is [`JALON_1.md`](JALON_1.md).

The stack follows `coach-tools`: Rust compiled to WebAssembly, Leptos 0.8 in client-side rendering, built with Trunk. One crate for milestone 1; split into a core crate only if it grows.

## Language

- Code, comments, documentation, commit messages: English. The UI text is in French. `BRIEF.md` and `JALON_1.md` stay in French.
- Talk with the user in the user's language.

## Working principle

- Mad and BB8 defined the functional brief together; Mad validated it. After that validation BB8 works autonomously: it implements, tests and opens pull requests without waiting for validation between steps. Mad reviews at the pull request stage only.
- When BB8 hits a blocking undecided point, it launches a subagent with the full context and asks it to decide. The decision and its reason are logged in `DECISIONS.md`.
- This is a POC: there is no real risk, and mistakes are allowed and expected. Say so in the pull request when something is uncertain, and move on.

## Branches

- `main`: stable. Never commit to it directly, never push to it. Only a pull request from `develop` to `main` is allowed to ship to production.
- `develop`: the integration branch. Every feature branch is created from `develop` and merged into `develop`.
- Every change goes through a pull request from a `feat/<name>` branch (or `fix/<name>`, `docs/<name>`, `chore/<name>`) created from `develop` and targeting `develop`, never `main` directly.
- Never merge a pull request, never deploy, never force-push or rewrite published history. Mad merges.

## Commits

Use Conventional Commits: `feat`, `fix`, `docs`, `style`, `refactor`, `test`, `chore`, `perf`, `build`, `ci`. Keep one logical change per commit. Commits are authored with the BB8 identity (`BB8 <16032786+MadMartigane@users.noreply.github.com>`).

## Versioning

The version is `[package] version` in `Cargo.toml` (SemVer). Never edit it by hand: it is bumped by a release step that Mad triggers.

## Secrets

Never commit a secret: no API key, no token, no `.env` file. The ElevenLabs and LLM keys are typed by the user in the app and stay in the browser (`localStorage`). `.env` files are git-ignored. Do not paste a real key in a test, a log or a pull request.

## Platform constraints

- A browser needs a user gesture to start audio: create or resume the `AudioContext` inside the click handler of the Start button.
- A browser cannot set headers on a WebSocket: Scribe is opened with a single-use token (`sutkn_…`, valid 15 minutes, consumed on first use) in the `token` query parameter, never with the API key.
- The microphone needs a secure context: `localhost` or HTTPS.
- The only JavaScript file allowed is `pcm-worklet.js` (the audio worklet, which cannot be written in Rust). Everything else is Rust.

## GitHub access

- Every GitHub mutation (creating repositories, branches, pushes, pull requests, comments) goes through the GitHub CLI (`gh`) logged in as MadMartigane on BB8's machine. Never use the Grok or Cursor GitHub integrations for mutations; they may stay in use for reads.
- The credential is a `gh` OAuth token with the `repo`, `workflow`, `read:org` and `gist` scopes, stored by `gh` in `~/.config/gh/hosts.yml` (mode 600), and git uses it via `gh auth setup-git`. It is never copied into the repository, a commit, a log or a message.
- Any `Resource not accessible by integration`, 403 or 401 on a GitHub action triggers a credential check before anything is reported to Mad: `gh auth status`, then `gh api -i user` to read the `X-Oauth-Scopes` header, then `gh api repos/MadMartigane/VoiceMesh --jq .permissions`. Report the exact result of that check, not a guess.
- If the token is missing or revoked, re-authorize with `gh auth login --web --scopes repo,workflow` (device flow, Mad signed in to GitHub in BB8's browser), then `gh auth setup-git`.

## Butler review workflow

- Butler (Mad's other agent) reviews BB8's pull requests. He has the same GitHub rights as BB8: the MadMartigane account through the `gh` CLI. His comments therefore appear under MadMartigane.
- BB8 follows each open pull request continuously through GitHub notifications for new comments and new pushes on the branch. No polling loop.
- Butler posts his review findings as comments on the pull request itself, never in another channel, and never merges.
- BB8 is very critical of Butler's findings. The default stance is skepticism: a finding is not applied just because Butler stated it. Before any change, BB8 verifies each finding independently against the code and the validated brief (`BRIEF.md`, `JALON_1.md`).
- BB8 challenges every finding before applying it:
  - if the finding is confirmed, BB8 fixes it with a conventional commit on the same branch;
  - if it is not, BB8 contests it in a reply comment on the pull request, with the reason.
- Mad still merges. Neither BB8 nor Butler merges, deploys or force-pushes.

## Verification

Run `just check` before every commit. It runs formatting, the lints for the host and the browser target, the tests, then a debug Trunk build. `just build` runs the production Trunk build. Before a change is finished, run the test or the scenario that covers it. Browser behaviour that needs a microphone and a real ElevenLabs key cannot be run by an agent: say so in the pull request and describe what Mad should see.
Never use `git commit --no-verify` without the user's approval.
The pre-commit hook in `.githooks/pre-commit` runs `just audit` (cargo-deny). It needs network access. Enable it with `git config core.hooksPath .githooks`.
