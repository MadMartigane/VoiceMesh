# Run from the repository root. Run `just` alone to list the recipes.

default:
    @just --list

# Serve the app locally with live reload (microphone works on localhost).
dev:
    trunk serve

# Build the production bundle into dist/.
build:
    trunk build --release

# Format all Rust code in place.
fmt:
    cargo fmt --all

# Run the unit tests (host target).
test:
    cargo test

# Format check, secrets check, lints for the host and the browser target, tests, then a debug Trunk build (covers index.html and the worklet copy).
check: secrets
    cargo fmt --all --check
    cargo clippy --all-targets -- -D warnings
    cargo clippy --target wasm32-unknown-unknown -- -D warnings
    cargo test
    trunk build

# Audit the dependencies with cargo-deny: advisories, licenses, bans, sources. Needs the network.
audit:
    cargo deny check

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
    if git grep -nIE '(sk_[0-9a-f]{40,}|sk-[A-Za-z0-9_-]{20,}|Bearer [A-Za-z0-9._-]{20,})' -- ':!justfile'; then
        echo "A tracked file looks like it holds an API key or a token." >&2
        exit 1
    fi
