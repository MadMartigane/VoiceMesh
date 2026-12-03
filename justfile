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

# Format check, lints for the host and the browser target, tests, then a debug Trunk build (covers index.html and the worklet copy).
check:
    cargo fmt --all --check
    cargo clippy --all-targets -- -D warnings
    cargo clippy --target wasm32-unknown-unknown -- -D warnings
    cargo test
    trunk build

# Audit the dependencies with cargo-deny: advisories, licenses, bans, sources. Needs the network.
audit:
    cargo deny check
