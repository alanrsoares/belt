#!/bin/sh
# Sync SVG artwork from assets/ into apps/docs/static/ and generate
# llms.txt + llms-full.txt from apps/docs/content/ before `zola build`.
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
DOCS="$ROOT/apps/docs"
STATIC="$DOCS/static"
CONTENT="$DOCS/content"
BASE_URL="https://alanrsoares.github.io/belt"

mkdir -p "$STATIC/icons"
cp "$ROOT/assets/belt.svg" "$STATIC/belt.svg"
cp "$ROOT/assets/icons/"*.svg "$STATIC/icons/"
mkdir -p "$STATIC/demo"
cp "$ROOT/assets/demo/"*.html "$ROOT/assets/demo/app.css" "$ROOT/assets/demo/webdriver.mp4" "$ROOT/assets/demo/webdriver.vtt" "$STATIC/demo/"

# Strip Zola TOML frontmatter (between leading +++ fences), raw tags, and
# rewrite Zola internal `@/` links to published URLs outside fenced code blocks.
strip_frontmatter() {
  awk -v base="$BASE_URL" '
    NR == 1 && $0 == "+++" { in_fm = 1; next }
    in_fm && $0 == "+++" { in_fm = 0; next }
    # A component call (the demo video) is page markup, not text for an LLM.
    !in_fm && !in_code && /^\{\{ *<[a-z_]+ .*\/> *\}\}$/ { next }
    !in_fm {
      if ($0 ~ /^[ \t]*(```|~~~)/) {
        in_code = !in_code
      }
      gsub(/\{% raw %\}/, "")
      gsub(/\{% endraw %\}/, "")
      if (!in_code) {
        out = ""
        line = $0
        while (match(line, /\]\(@\/[^)#]+\.md(#[^)]*)?\)/)) {
          prefix = substr(line, 1, RSTART - 1)
          token = substr(line, RSTART, RLENGTH)
          inner = substr(token, 5, length(token) - 5)
          frag = ""
          hash_pos = index(inner, "#")
          if (hash_pos > 0) {
            frag = substr(inner, hash_pos)
            inner = substr(inner, 1, hash_pos - 1)
          }
          sub(/\/_index\.md$/, "/", inner)
          sub(/^_index\.md$/, "", inner)
          sub(/\.md$/, "/", inner)
          out = out prefix "](" base "/" inner frag ")"
          line = substr(line, RSTART + RLENGTH)
        }
        $0 = out line
      }
      print
    }
  ' "$1"
}

fm_field() {
  awk -v key="$2" '
    NR == 1 && $0 == "+++" { in_fm = 1; next }
    in_fm && $0 == "+++" { exit }
    in_fm && $0 ~ "^" key " *= *\"" {
      sub("^" key " *= *\"", "")
      sub("\"$", "")
      print
      exit
    }
  ' "$1"
}

LLMS="$STATIC/llms.txt"
LLMS_FULL="$STATIC/llms-full.txt"

cat > "$LLMS" <<EOF
# belt

> Fast, zero-dependency Rust binaries for day-to-day developer workflows.

Full concatenated documentation: $BASE_URL/llms-full.txt

## Overview

- [Install]($BASE_URL/install/): Install belt and its tools via Homebrew, shell installer, PowerShell, or cargo.

## Tools
EOF

cat > "$LLMS_FULL" <<EOF
# belt — Complete Documentation

> Fast, zero-dependency Rust binaries for day-to-day developer workflows.
> Source: $BASE_URL/

EOF

append_page() {
  file="$1"
  url_path="$2"
  list_in_index="$3"
  title=$(fm_field "$file" title)
  desc=$(fm_field "$file" description)
  if [ "$list_in_index" = "1" ]; then
    printf '%s\n' "- [$title]($BASE_URL/$url_path): $desc" >> "$LLMS"
  fi
  {
    printf '%s\n\n# %s\n\n> %s\n> URL: %s/%s\n\n' '---' "$title" "$desc" "$BASE_URL" "$url_path"
    strip_frontmatter "$file"
    printf '\n'
  } >> "$LLMS_FULL"
}

append_page "$CONTENT/install.md" "install/" 0

for tool in belt portkill jwt fanout webdriver pr; do
  append_page "$CONTENT/tools/$tool.md" "tools/$tool/" 1
done

printf '\n## Guides\n' >> "$LLMS"
for guide in ci-quality-gates mcp-browser-automation pr-media-attach; do
  append_page "$CONTENT/guides/$guide.md" "guides/$guide/" 1
done
