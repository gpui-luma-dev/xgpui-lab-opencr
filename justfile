set shell := ["bash", "-cu"]
set windows-shell := ["bash.exe", "-cu"]

# List development commands without launching the app.
default:
    @just --list

# Run photolab; pass `--release` to cargo with `just run-release`.
run *args:
    cargo run --locked -- {{ args }}

run-release *args:
    cargo run --locked --release -- {{ args }}

check:
    cargo check --locked --workspace --tests

test:
    cargo test --locked --workspace

clippy:
    cargo clippy --locked --workspace --all-targets -- -D warnings

fmt:
    cargo fmt --all
