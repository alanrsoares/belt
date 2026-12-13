#!/bin/sh
# belt installer — fetches prebuilt CLIs from GitHub release assets.
#
#   curl -fsSL https://raw.githubusercontent.com/alanrsoares/belt/main/install.sh | sh
#   wget -qO-  https://raw.githubusercontent.com/alanrsoares/belt/main/install.sh | sh
#
# Install a subset by passing tool names (needs `| sh -s --` when piped):
#   curl -fsSL .../install.sh | sh -s -- webdriver jwt
#
# Options (env vars):
#   GITHUB_TOKEN / GH_TOKEN   auth to lift anonymous GitHub API rate limits
#   BELT_VERSION              install a specific release tag: <crate>-vX.Y.Z
#                             (e.g. webdriver-v0.4.0) installs that tool at that
#                             version; v0.1.0-v0.3.0 are the old all-in-one bundles.
#                             Default: the newest release of each tool.
#   BELT_BIN_DIR              install destination (default ~/.local/bin)
#   BELT_API_URL              override the release endpoint (testing/mirrors)
set -eu

REPO="alanrsoares/belt"
ALL_TOOLS="belt belt-portkill belt-jwt belt-fanout belt-webdriver belt-pr"
LEGACY_TOOLS="portkill jwt fanout webdriver belt"
BIN_DIR="${BELT_BIN_DIR:-$HOME/.local/bin}"
TOKEN="${GITHUB_TOKEN:-${GH_TOKEN:-}}"

say() { printf '%s\n' "$*"; }
fail() { printf 'error: %s\n' "$*" >&2; exit 1; }

# Accept either the crate name (jwt, pr) or the binary name (belt-jwt, belt-pr).
normalize_tool() {
  case "$1" in
    belt | belt-*) printf '%s' "$1" ;;
    *) printf 'belt-%s' "$1" ;;
  esac
}

# --- tool selection ----------------------------------------------------------
# Releases are per crate (<crate>-vX.Y.Z) and carry one tool each, so "latest"
# means the newest release of every tool. v0.1.0-v0.3.0 predate that and ship
# one bundle holding all tools.
case "${BELT_VERSION:-}" in
  '') MODE=latest ;;
  v0.1.* | v0.2.* | v0.3.0 | 0.1.* | 0.2.* | 0.3.0) MODE=bundle ;;
  *) MODE=tag ;;
esac

EXPLICIT=0
if [ "$#" -gt 0 ]; then
  TOOLS=""
  EXPLICIT=1
  for raw in "$@"; do
    tool=$(normalize_tool "$raw")
    case " $ALL_TOOLS " in
      *" $tool "*) TOOLS="$TOOLS $tool" ;;
      *) fail "unknown tool: $raw (available: $ALL_TOOLS)" ;;
    esac
  done
elif [ "$MODE" = bundle ]; then
  TOOLS="$LEGACY_TOOLS"
elif [ "$MODE" = tag ]; then
  # <crate>-vX.Y.Z; every tool crate except `belt` builds a `belt-<crate>` binary.
  TOOLS=$(normalize_tool "${BELT_VERSION%-v*}")
  case " $ALL_TOOLS " in
    *" $TOOLS "*) ;;
    *) fail "BELT_VERSION '$BELT_VERSION' is not a <tool>-vX.Y.Z tag (available: $ALL_TOOLS)" ;;
  esac
else
  TOOLS="$ALL_TOOLS"
fi

# --- downloader (curl or wget) -----------------------------------------------
if command -v curl >/dev/null 2>&1; then
  HTTP=curl
elif command -v wget >/dev/null 2>&1; then
  HTTP=wget
else
  fail "need curl or wget"
fi

# fetch <url>: print body. fetch_to <ref> <out>: download an asset — with a
# token the ref is an API asset URL and needs the octet-stream Accept.
fetch() {
  if [ "$HTTP" = curl ]; then
    if [ -n "$TOKEN" ]; then
      curl -fsSL -H "Authorization: Bearer $TOKEN" "$1"
    else
      curl -fsSL "$1"
    fi
  else
    if [ -n "$TOKEN" ]; then
      wget -qO- --header="Authorization: Bearer $TOKEN" "$1"
    else
      wget -qO- "$1"
    fi
  fi
}

fetch_to() {
  if [ "$HTTP" = curl ]; then
    if [ -n "$TOKEN" ]; then
      curl -fsSL -H "Authorization: Bearer $TOKEN" -H "Accept: application/octet-stream" -o "$2" "$1"
    else
      curl -fsSL -o "$2" "$1"
    fi
  else
    if [ -n "$TOKEN" ]; then
      wget -qO "$2" --header="Authorization: Bearer $TOKEN" --header="Accept: application/octet-stream" "$1"
    else
      wget -qO "$2" "$1"
    fi
  fi
}

# --- platform detection ------------------------------------------------------
case "$(uname -s)" in
  Darwin) OS="macos" ;;
  Linux) OS="linux" ;;
  MINGW* | MSYS* | CYGWIN*) OS="windows" ;;
  *) fail "unsupported OS: $(uname -s) (belt ships macOS, Linux, and Windows builds)" ;;
esac

case "$(uname -m)" in
  x86_64 | amd64) ARCH="x64" ;;
  arm64 | aarch64) ARCH="arm64" ;;
  *) fail "unsupported architecture: $(uname -m)" ;;
esac

# --- release lookup ----------------------------------------------------------
# BELT_API_URL overrides the release endpoint (testing/mirrors). Latest mode
# reads the recent releases, newest first, and takes each tool's first asset.
if [ -n "${BELT_API_URL:-}" ]; then
  API_URL="$BELT_API_URL"
elif [ "$MODE" = latest ]; then
  API_URL="https://api.github.com/repos/${REPO}/releases?per_page=100"
else
  API_URL="https://api.github.com/repos/${REPO}/releases/tags/${BELT_VERSION}"
fi

say "» platform: ${OS}-${ARCH}"
say "» looking up ${BELT_VERSION:-the latest releases}…"
RELEASE_JSON=$(fetch "$API_URL") ||
  fail "no release found. If you hit the anonymous GitHub API rate limit, pass a token:
       GITHUB_TOKEN=\$(gh auth token) sh install.sh
       Also note: draft releases are invisible — publish one first."

# One "<name>\t<download-ref>" line per asset. With a token, pair each asset's
# API url with its name (browser URLs 404 on private repos); without, derive
# the name from the public browser URL.
list_assets() {
  if [ -n "$TOKEN" ]; then
    printf '%s\n' "$RELEASE_JSON" |
      tr ',' '\n' |
      grep -oE '"(url|name)" *: *"[^"]*"' |
      awk -F'"' '
        $2 == "url" && $4 ~ /\/releases\/assets\// { u = $4; next }
        $2 == "name" && u != "" { print $4 "\t" u; u = "" }
      '
  else
    printf '%s\n' "$RELEASE_JSON" |
      grep -oE '"browser_download_url" *: *"http[^"]*"' |
      sed 's/.*"\(http[^"]*\)"/\1/' |
      awk -F/ '{ print $NF "\t" $0 }'
  fi
}

ASSETS=$(list_assets)

# One "<tag>\t<asset name>" line per tarball, plus a "<tag>\t" line per release
# (so a release with no assets still shows), in API order, newest first.
list_releases() {
  printf '%s\n' "$RELEASE_JSON" |
    tr ',' '\n' |
    grep -oE '"(tag_name|name)" *: *"[^"]*"' |
    awk -F'"' '
      $2 == "tag_name" { tag = $4; print tag "\t"; next }
      $2 == "name" && $4 ~ /\.tar\.gz$/ { print tag "\t" $4 }
    '
}

# warn_if_skipped <tool> <asset>: latest mode takes the first release that has
# the asset. When a newer release of the same tool lacks it (a failed build),
# say so on stderr rather than quietly installing an older version.
warn_if_skipped() {
  crate=${1#belt-}
  [ "$1" = belt ] && crate=belt
  releases=$(list_releases)
  newest=$(printf '%s\n' "$releases" | awk -F'\t' -v p="${crate}-v" 'index($1, p) == 1 { print $1; exit }')
  picked=$(printf '%s\n' "$releases" | awk -F'\t' -v n="$2" '$2 == n { print $1; exit }')
  if [ -n "$newest" ] && [ -n "$picked" ] && [ "$newest" != "$picked" ]; then
    printf 'warning: %s has no %s-%s asset; installing v%s\n' \
      "$newest" "$OS" "$ARCH" "${picked#*-v}" >&2
  fi
}

# pick_asset <exact-name>: print the download ref, empty when absent.
pick_asset() {
  printf '%s\n' "$ASSETS" | awk -F'\t' -v name="$1" '$1 == name { print $2; exit }'
}

TMP_DIR=$(mktemp -d "${TMPDIR:-/tmp}/belt-install.XXXXXX")
trap 'rm -rf "$TMP_DIR"' EXIT INT TERM

if command -v shasum >/dev/null 2>&1; then
  HASHER="shasum -a 256"
elif command -v sha256sum >/dev/null 2>&1; then
  HASHER="sha256sum"
else
  HASHER=""
fi

# fetch_asset <asset-name> <dir>: download, verify (best effort: skipped when
# the sidecar or a hasher is absent) and unpack into <dir>. Returns 1 when the
# release has no such asset.
fetch_asset() {
  ref=$(pick_asset "$1")
  [ -n "$ref" ] || return 1
  mkdir -p "$2"
  say "» downloading $1…"
  fetch_to "$ref" "$2/$1"
  sum_ref=$(pick_asset "$1.sha256")
  if [ -n "$sum_ref" ] && [ -n "$HASHER" ]; then
    fetch_to "$sum_ref" "$2/$1.sha256"
    expected=$(awk '{ print $1; exit }' "$2/$1.sha256")
    actual=$($HASHER "$2/$1" | awk '{ print $1; exit }')
    [ "$expected" = "$actual" ] ||
      fail "checksum mismatch for $1
       expected $expected
       actual   $actual"
    say "» checksum ok"
  fi
  tar -xzf "$2/$1" -C "$2"
}

# --- install -----------------------------------------------------------------
mkdir -p "$BIN_DIR"

EXE_EXT=""
[ "$OS" = windows ] && EXE_EXT=".exe"

INSTALLED=""
for tool in $TOOLS; do
  bin="${tool}${EXE_EXT}"
  if [ "$MODE" = bundle ]; then
    asset="belt-${OS}-${ARCH}.tar.gz"
  else
    asset="${tool}-${OS}-${ARCH}.tar.gz"
  fi
  dir="$TMP_DIR/$asset.d"
  if [ ! -d "$dir" ] && ! fetch_asset "$asset" "$dir"; then
    # A tool that has not shipped yet should not block installing the rest.
    if [ "$MODE" = latest ] && [ "$EXPLICIT" = 0 ]; then
      say "- $tool: no ${OS}-${ARCH} release yet, skipped"
      continue
    fi
    fail "no $asset in this release.
       CI builds macos-arm64, macos-x64, linux-x64, linux-arm64, and windows-x64."
  fi
  [ -f "$dir/$bin" ] || fail "$bin is missing from $asset"
  [ "$MODE" = latest ] && warn_if_skipped "$tool" "$asset"
  install -m 755 "$dir/$bin" "$BIN_DIR/$bin" 2>/dev/null || {
    cp "$dir/$bin" "$BIN_DIR/$bin"
    chmod 755 "$BIN_DIR/$bin" 2>/dev/null || true
  }
  # Release binaries are ad-hoc signed by the linker but unnotarized; clear
  # quarantine so Gatekeeper doesn't block them on macOS.
  if [ "$OS" = macos ] && command -v xattr >/dev/null 2>&1; then
    xattr -d com.apple.quarantine "$BIN_DIR/$bin" 2>/dev/null || true
  fi
  INSTALLED="$INSTALLED $tool"
  say "✓ $BIN_DIR/$bin"
done

[ -n "$INSTALLED" ] || fail "nothing was installed"

case ":$PATH:" in
  *":$BIN_DIR:"*)
    # An older copy earlier on PATH (cargo install, a previous BIN_DIR) would
    # keep answering to the name, and the new verbs would seem missing.
    for tool in $INSTALLED; do
      found=$(command -v "${tool}${EXE_EXT}" 2>/dev/null || true)
      if [ -n "$found" ] && [ "$found" != "$BIN_DIR/${tool}${EXE_EXT}" ]; then
        say "note: \`$tool\` runs $found, which comes before $BIN_DIR on PATH; remove it or reorder PATH"
      fi
    done ;;
  *) say "note: $BIN_DIR is not on your PATH — add:
       export PATH=\"$BIN_DIR:\$PATH\"" ;;
esac
