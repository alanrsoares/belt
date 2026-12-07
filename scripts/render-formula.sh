#!/bin/sh
# Render a Homebrew formula for one belt crate from its release .sha256 files.
#
#   scripts/render-formula.sh <crate> <version> <dist-dir>
#
# Reads <bin>-{macos-arm64,macos-x64,linux-arm64,linux-x64}.tar.gz.sha256 from
# <dist-dir> and prints Formula/<bin>.rb to stdout. The `belt` umbrella formula
# depends on every `belt-*` sub-formula so `brew install alanrsoares/tap/belt`
# installs the full toolbelt.
set -eu

REPO=${BELT_REPO:-alanrsoares/belt}
TAP=${BELT_TAP:-alanrsoares/tap}

# Sub-tools depended on by the `belt` umbrella formula (alphabetical).
SUB_TOOLS="fanout jwt portkill pr webdriver"

usage() {
  echo "usage: $0 <crate> <version> <dist-dir>" >&2
  exit 2
}

[ "$#" -eq 3 ] || usage
crate=$1
version=${2#v}
dist_dir=$3

case "$crate" in
  belt)
    bin="belt"
    desc="Fast, zero-dependency Rust developer toolbelt and MCP server"
    ;;
  fanout)
    bin="belt-fanout"
    desc="Concurrent task and quality-gate runner with DAG and git diff filter"
    ;;
  jwt)
    bin="belt-jwt"
    desc="JWT decoder, claim extractor, and timestamp humanizer"
    ;;
  portkill)
    bin="belt-portkill"
    desc="Sub-millisecond port inspector and process killer"
    ;;
  pr)
    bin="belt-pr"
    desc="Terminal GitHub pull request overview and media uploader"
    ;;
  webdriver)
    bin="belt-webdriver"
    desc="Browser automation CLI with persistent sessions and screenshots"
    ;;
  *)
    printf 'render-formula: unknown crate %s\n' "$crate" >&2
    exit 1
    ;;
esac

# Convert hyphenated binary name (e.g. belt-jwt) to Ruby class name (BeltJwt).
class_name=$(printf '%s' "$bin" | awk -F- '{
  for (i = 1; i <= NF; i++) {
    printf "%s%s", toupper(substr($i, 1, 1)), substr($i, 2)
  }
}')

read_sha() {
  file="$dist_dir/${bin}-${1}.tar.gz.sha256"
  if [ ! -f "$file" ]; then
    printf 'render-formula: missing checksum file: %s\n' "$file" >&2
    exit 1
  fi
  sha=$(awk 'NR==1 { print $1 }' "$file")
  if ! printf '%s\n' "$sha" | grep -Eq '^[0-9a-fA-F]{64}$'; then
    printf 'render-formula: invalid sha256 in %s: %s\n' "$file" "$sha" >&2
    exit 1
  fi
  printf '%s' "$sha"
}

sha_macos_arm64=$(read_sha macos-arm64)
sha_macos_x64=$(read_sha macos-x64)
sha_linux_arm64=$(read_sha linux-arm64)
sha_linux_x64=$(read_sha linux-x64)

base_url="https://github.com/${REPO}/releases/download/${crate}-v#{version}"

cat <<EOF
class ${class_name} < Formula
  desc "${desc}"
  homepage "https://alanrsoares.github.io/belt/"
  version "${version}"
  license "MIT"
EOF

if [ "$crate" = "belt" ]; then
  printf '\n'
  for sub in $SUB_TOOLS; do
    printf '  depends_on "%s/belt-%s"\n' "$TAP" "$sub"
  done
fi

cat <<EOF

  on_macos do
    on_arm do
      url "${base_url}/${bin}-macos-arm64.tar.gz"
      sha256 "${sha_macos_arm64}"
    end

    on_intel do
      url "${base_url}/${bin}-macos-x64.tar.gz"
      sha256 "${sha_macos_x64}"
    end
  end

  on_linux do
    on_arm do
      url "${base_url}/${bin}-linux-arm64.tar.gz"
      sha256 "${sha_linux_arm64}"
    end

    on_intel do
      url "${base_url}/${bin}-linux-x64.tar.gz"
      sha256 "${sha_linux_x64}"
    end
  end

  def install
    bin.install "${bin}"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/${bin} --version")
  end
end
EOF
