set shell := ["bash", "-cu"]
set windows-shell := ["bash.exe", "-cu"]

# List development commands without launching an app.
default:
    @just --list

# Run opencr; pass a DNG file, or `--render` options.
opencr *args:
    cargo run --locked -p opencr -- {{ args }}

# Run the Darkroom studio; pass a DNG file.
darkroom *args:
    cargo run --locked -p darkroom -- {{ args }}

# Run the BW Lab workspace; pass a DNG file.
bwlab *args:
    cargo run --locked -p bwlab -- {{ args }}

bwlab-release *args:
    cargo run --locked --release -p bwlab -- {{ args }}

opencr-release *args:
    cargo run --locked --release -p opencr -- {{ args }}

darkroom-release *args:
    cargo run --locked --release -p darkroom -- {{ args }}

check:
    cargo check --locked --workspace --all-targets

test:
    cargo test --locked --workspace

# The tests that need a GPU; they open no window.
test-gpu:
    cargo test --locked --workspace -- --ignored

clippy:
    cargo clippy --locked --workspace --all-targets -- -D warnings

fmt:
    cargo fmt --all
