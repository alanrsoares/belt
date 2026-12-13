# ==============================================================================
#  belt — justfile
# ==============================================================================

# Default recipe: list available recipes
default:
    @just --list

# ------------------------------------------------------------------------------
# Development & Quality
# ------------------------------------------------------------------------------

# Check syntax and types across all workspace targets
check:
    cargo check --workspace --all-targets

# Run tests across all workspace members
test:
    cargo test --workspace

# Static QA as CI runs it: clippy, rustdoc, unused deps, workflow lint
lint:
    cargo clippy --workspace --all-targets --locked -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
    cargo machete
    actionlint

# Format all code files
fmt:
    cargo fmt

# Check formatting without modifying files
fmt-check:
    cargo fmt --check

# Full CI / QA gate: lockfile, then fmt + clippy + tests in parallel through
# fanout itself, then rustdoc. The pre-push hook runs this.
qa:
    cargo fetch --locked --quiet
    cargo run --quiet --locked -p fanout -- check
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --quiet

# ------------------------------------------------------------------------------
# Build
# ------------------------------------------------------------------------------

# Build all crates in debug mode
build:
    cargo build --workspace

# Build all crates in release mode
build-release:
    cargo build --workspace --release

# ------------------------------------------------------------------------------
# Installation
# ------------------------------------------------------------------------------

bin_dir := env("BELT_BIN_DIR", env("HOME") / ".local/bin")

# Install a single tool into ~/.local/bin (override with BELT_BIN_DIR)
install tool:
    #!/usr/bin/env sh
    set -eu
    pkg={{tool}}
    case "$pkg" in
        belt) bin=belt ;;
        belt-*) bin="$pkg"; pkg="${pkg#belt-}" ;;
        *) bin="belt-$pkg" ;;
    esac
    cargo build --release -p "$pkg"
    mkdir -p "{{bin_dir}}"
    install -m 755 "${CARGO_TARGET_DIR:-target}/release/$bin" "{{bin_dir}}/$bin"
    printf '✓ %s/%s\n' "{{bin_dir}}" "$bin"
    just _shadowed "$bin"

# Install all CLI tools into ~/.local/bin (override with BELT_BIN_DIR)
install-all:
    #!/usr/bin/env sh
    set -eu
    cargo build --release --workspace
    mkdir -p "{{bin_dir}}"
    for bin in belt belt-portkill belt-jwt belt-fanout belt-webdriver belt-pr; do
        install -m 755 "${CARGO_TARGET_DIR:-target}/release/$bin" "{{bin_dir}}/$bin"
        printf '✓ %s/%s\n' "{{bin_dir}}" "$bin"
        just _shadowed "$bin"
    done

# Warn when an older copy earlier on PATH still answers to the name
_shadowed bin:
    @want="{{bin_dir}}/{{bin}}"; found=$(command -v "{{bin}}" || true); \
    if [ -n "$found" ] && [ "$found" != "$want" ]; then \
        echo "note: \`{{bin}}\` runs $found, which comes before $want on PATH; remove it or reorder PATH"; \
    fi

# ------------------------------------------------------------------------------
# Housekeeping
# ------------------------------------------------------------------------------

# Clean build artifacts
clean:
    cargo clean

# ------------------------------------------------------------------------------
# Commits
# ------------------------------------------------------------------------------

# Lint commit messages locally (CI lints the PR title and commits too)
hooks:
    git config core.hooksPath .githooks

# ------------------------------------------------------------------------------
# Docs site (apps/docs — Zola)
# ------------------------------------------------------------------------------

# Sync assets and generate llms.txt / llms-full.txt
docs-prepare:
    ./scripts/prepare-docs.sh

# Run the docs site locally at http://127.0.0.1:1111
docs-dev: docs-prepare
    cd apps/docs && zola serve

# Validate links and build the static docs site into apps/docs/public
docs-check: docs-prepare
    cd apps/docs && zola check && zola build

# Build the static docs site into apps/docs/public
docs-build: docs-prepare
    cd apps/docs && zola build

# ------------------------------------------------------------------------------
# Release
# ------------------------------------------------------------------------------

# Releases are cut by release-please: merge its "chore(release)" PR and it tags
# each bumped crate as <crate>-vX.Y.Z; release.yml then builds and attaches the
# binaries. To release one crate by hand: just release-tag webdriver 0.4.0
release-tag crate version:
    @test -z "$(git status --porcelain)" || (echo "working tree is dirty"; exit 1)
    git tag "{{crate}}-v{{version}}"
    git push origin "{{crate}}-v{{version}}"
