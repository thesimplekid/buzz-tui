set shell := ["bash", "-euo", "pipefail", "-c"]

default:
    @just --list

fmt:
    cargo fmt --check

test:
    cargo test --locked

check:
    cargo check --locked --all-features
    cargo check --locked --no-default-features
    cargo clippy --locked --all-targets --all-features -- -D warnings

ci: fmt test check

run *ARGS:
    cargo run --locked -- {{ARGS}}

desktop-check:
    cargo check --locked -p buzz-desktop --all-features --all-targets
    cargo check --locked -p buzz-desktop --no-default-features --all-targets
    cargo clippy --locked -p buzz-desktop --all-targets --all-features -- -D warnings

desktop-test:
    cargo test --locked -p buzz-desktop --all-features

desktop-run *ARGS:
    cargo run --locked -p buzz-desktop -- {{ARGS}}

desktop-build:
    nix build .#buzz-desktop -L

release:
    nix build .#buzz-tui-bundle -L
