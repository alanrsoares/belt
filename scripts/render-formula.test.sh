#!/bin/sh
# Unit tests for render-formula.sh.
set -eu
cd "$(dirname "$0")" || exit 1

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

make_shas() {
  bin=$1
  for target in macos-arm64 macos-x64 linux-arm64 linux-x64; do
    printf '%064d  %s-%s.tar.gz\n' 1 "$bin" "$target" > "$tmp/${bin}-${target}.tar.gz.sha256"
  done
}

# 1. Sub-tool formula renders expected class, URLs, install, and no depends_on.
make_shas belt-jwt
out=$(./render-formula.sh jwt 0.5.0 "$tmp")
printf '%s\n' "$out" | grep -Fq 'class BeltJwt < Formula'
printf '%s\n' "$out" | grep -Fq 'version "0.5.0"'
printf '%s\n' "$out" | grep -Fq 'releases/download/jwt-v#{version}/belt-jwt-macos-arm64.tar.gz'
printf '%s\n' "$out" | grep -Fq 'bin.install "belt-jwt"'
if printf '%s\n' "$out" | grep -Fq 'depends_on'; then
  echo "FAIL: sub-tool should not have depends_on" >&2
  exit 1
fi

# 2. Umbrella `belt` formula depends on every sub-tool.
make_shas belt
out=$(./render-formula.sh belt v0.5.0 "$tmp")
printf '%s\n' "$out" | grep -Fq 'class Belt < Formula'
printf '%s\n' "$out" | grep -Fq 'version "0.5.0"'
printf '%s\n' "$out" | grep -Fq 'depends_on "alanrsoares/tap/belt-jwt"'
printf '%s\n' "$out" | grep -Fq 'depends_on "alanrsoares/tap/belt-webdriver"'
printf '%s\n' "$out" | grep -Fq 'bin.install "belt"'

# 3. Unknown crate fails.
if ./render-formula.sh unknown 0.1.0 "$tmp" >/dev/null 2>&1; then
  echo "FAIL: expected unknown crate to fail" >&2
  exit 1
fi

# 4. Missing checksum file fails.
if ./render-formula.sh pr 0.1.1 "$tmp" >/dev/null 2>&1; then
  echo "FAIL: expected missing sha256 to fail" >&2
  exit 1
fi

echo "render-formula: all cases pass"
