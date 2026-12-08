#!/bin/sh
# Record the webdriver demo video for the docs: serve assets/ (the demo
# page is plain HTML, so no zola), run apps/docs/demo/webdriver.wd, and
# leave the video and its captions in assets/demo/. Extra args go to
# belt-webdriver (e.g. --retake all).
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
PORT=${PORT:-1111}
cd "$ROOT"

python3 -m http.server "$PORT" --bind 127.0.0.1 -d assets >/dev/null 2>&1 &
SERVER=$!
trap 'kill "$SERVER" 2>/dev/null || true' EXIT INT TERM

i=0
until curl -fs "http://127.0.0.1:$PORT/demo/" >/dev/null; do
  i=$((i + 1))
  [ "$i" -lt 50 ] || { echo "the demo server did not start on :$PORT" >&2; exit 1; }
  sleep 0.2
done

# Narration needs ELEVENLABS_API_KEY. George is one of ElevenLabs' default
# voices, which a free plan may use through the API.
belt-webdriver -f apps/docs/demo/webdriver.wd --var "base=http://127.0.0.1:$PORT" \
  --tts "elevenlabs:${DEMO_VOICE:-JBFqnCBsd6RMkjVDRZzb}" "$@"
