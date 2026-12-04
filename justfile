# Run from the repository root. Run `just` alone to list the recipes.

default:
    @just --list

# Serve the app locally with live reload (microphone works on localhost), with the dev proxy on port 8787
# and Pocket TTS on port 8000.
# Starts the dev proxy (configuration API, `just proxy`), waits until it answers, and Pocket TTS 4.0.1 unless
# one already answers `GET /health` on port 8000, waits for it to be healthy (up to 3 minutes: the first
# start downloads the model), then starts Trunk; Ctrl+C stops everything it started.
# Needs `curl`, and `uvx` (from uv) unless a Pocket TTS already runs. Extra arguments go to `trunk serve`.
dev *args:
    #!/usr/bin/env bash
    set -euo pipefail
    health() { curl --silent --fail --max-time 2 --output /dev/null http://localhost:8000/health; }
    pids=()
    cleanup() {
        # bash 3.2 (macOS) errors on "${pids[@]}" when the array is empty and
        # `set -u` is on, for example if `cargo build` failed before any pid.
        if ((${#pids[@]})); then
            for pid in "${pids[@]}"; do
                kill "$pid" 2>/dev/null || true
                wait "$pid" 2>/dev/null || true
            done
        fi
    }
    trap cleanup EXIT
    cargo build --quiet --package voicemesh-proxy
    target/debug/voicemesh-proxy &
    pids+=($!)
    echo "Waiting for the dev proxy on port 8787..."
    proxy_ready=0
    for _ in $(seq 50); do
        if curl --silent --fail --max-time 1 --output /dev/null http://127.0.0.1:8787/v1/voicemesh/config; then
            proxy_ready=1
            break
        fi
        if ! kill -0 "${pids[0]}" 2>/dev/null; then
            echo "The dev proxy stopped before it was ready." >&2
            exit 1
        fi
        sleep 0.1
    done
    if [ "$proxy_ready" -ne 1 ]; then
        echo "The dev proxy did not answer GET /v1/voicemesh/config on port 8787." >&2
        exit 1
    fi
    if health; then
        echo "Pocket TTS already answers on port 8000: reusing it (its language and voice catalogue may differ from the --language french used here)."
    else
        if ! command -v uvx >/dev/null; then
            echo "uvx not found: install uv (README, step 7), or start Pocket TTS yourself on port 8000." >&2
            exit 1
        fi
        uvx pocket-tts@4.0.1 serve --language french &
        tts=$!
        pids+=("$tts")
        echo "Waiting for Pocket TTS on port 8000 (the first start downloads the model)..."
        for _ in $(seq 180); do
            health && break
            if ! kill -0 "$tts" 2>/dev/null; then
                echo "Pocket TTS stopped before it was ready (is port 8000 used by another program?)." >&2
                exit 1
            fi
            sleep 1
        done
        if ! health; then
            echo "Pocket TTS did not answer GET /health on port 8000 within 3 minutes." >&2
            exit 1
        fi
    fi
    trunk serve {{args}}

# Run the local dev proxy alone on 127.0.0.1:8787: it serves and saves local/config.local.json
# (GET and PUT /v1/voicemesh/config). Development only. Extra arguments: --config FILE, --listen ADDR.
proxy *args:
    cargo run --quiet --package voicemesh-proxy -- {{args}}

# Serve the app locally without starting the dev proxy or Pocket TTS (run `just proxy` beside it to edit the configuration from the page).
serve *args:
    trunk serve {{args}}

# Build the production bundle into dist/.
build:
    trunk build --release

# Format all Rust code in place.
fmt:
    cargo fmt --all

# Run the unit tests (host target): the page crate and the dev proxy.
test:
    cargo test --workspace

# Format check, secrets check, lints for the host (page and proxy) and the browser target (page), tests, then a debug Trunk build (covers index.html and the worklet copy).
check: secrets
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy --package voicemesh --target wasm32-unknown-unknown -- -D warnings
    cargo test --workspace
    trunk build

# Audit the dependencies with cargo-deny: advisories, licenses, bans, sources. Needs the network.
audit:
    cargo deny check

# Download the local turn-taking models into local/models/ (git-ignored) and check their SHA-256.
# Silero VAD (MIT), 16 kHz graph without the `If` operator; Pipecat Smart Turn v3.2 (BSD-2-Clause), fp32
# graph (tract mis-computes the int8 one, see DECISIONS.md). Both pinned to a commit.
models:
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p local/models
    fetch() {
        local url="$1" file="local/models/$2" sum="$3"
        if [ -f "$file" ] && echo "$sum  $file" | sha256sum --check --status; then
            echo "$file: already there, checksum ok"
            return
        fi
        echo "Downloading $file"
        curl --fail --location --silent --show-error --output "$file.part" "$url"
        if ! echo "$sum  $file.part" | sha256sum --check --status; then
            rm -f "$file.part"
            echo "$file: checksum mismatch, file removed" >&2
            exit 1
        fi
        mv "$file.part" "$file"
        echo "$file: checksum ok"
    }
    fetch "https://raw.githubusercontent.com/snakers4/silero-vad/446da2ad95fc90d67a3b12e12ea3f5410b9b3ec4/src/silero_vad/data/silero_vad_16k_op15.onnx" \
        silero_vad_16k_op15.onnx 59892301a48e373121ff29ef512598b4e5ff7ebba1a461e05d490fb3c21b354b
    fetch "https://huggingface.co/pipecat-ai/smart-turn-v3/resolve/f766f81d3cfdf7737ac64aad813d91bbfd56bf93/smart-turn-v3.2-gpu.onnx" \
        smart-turn-v3.2-gpu.onnx ab8dc64b88713f90b571c15b714bd1330e6c883cad8763dacf65c9376dc539be

# Check the two models against onnxruntime reference values (needs `just models`).
test-models:
    cargo test --release models_match_onnxruntime -- --ignored

# Fail if a local configuration or a model is tracked by git, or if a tracked file looks like it holds a key.
secrets:
    #!/usr/bin/env bash
    set -euo pipefail
    tracked=$(git ls-files -- local | grep -vxE 'local/(README\.md|config\.example\.json)' || true)
    if [ -n "$tracked" ]; then
        echo "Never commit local files (keys, models):" >&2
        echo "$tracked" >&2
        exit 1
    fi
    # Key formats: ElevenLabs, OpenAI-style, Bearer headers, Google, Groq, xAI,
    # Hugging Face, GitHub, AWS, PEM private keys. Searched in the index, i.e.
    # what a commit would contain.
    keys='(sk_[0-9a-f]{40,}|sk-[A-Za-z0-9_-]{20,}|Bearer [A-Za-z0-9._-]{20,}|AIza[0-9A-Za-z_-]{35}|gsk_[A-Za-z0-9]{40,}|xai-[A-Za-z0-9]{40,}|hf_[A-Za-z0-9]{30,}|gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{40,}|AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY-----)'
    if git grep --cached -nIE "$keys" -- ':!justfile'; then
        echo "A tracked file looks like it holds an API key or a token." >&2
        exit 1
    fi
    # Any provider's key in a JSON configuration: an "api_key" set to a string.
    if git grep --cached -nIE '"api_key"[[:space:]]*:[[:space:]]*"[^"]+"' -- '*.json'; then
        echo "A tracked JSON file sets an api_key: keys belong in local/config.local.json only." >&2
        exit 1
    fi
