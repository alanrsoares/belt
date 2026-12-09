---
name: webdriver
description: "Zero-dependency browser automation CLI for viewport/full-page/element screenshots, PDF export, DOM dumps, accessibility snapshots, console errors, and multi-hop persistent session testing. Use when taking web screenshots, driving headless browser actions, testing local web servers, or inspecting web UIs."
---

# `webdriver`

Headless Chromium/Chrome/Brave automation over the Chrome DevTools Protocol. One binary, no dependencies.

Install: `curl -fsSL https://raw.githubusercontent.com/alanrsoares/belt/main/install.sh | sh -s -- belt webdriver`

Binary installs as `belt-webdriver` (invoked via `belt webdriver` or directly as `belt-webdriver`).

## Usage

```bash
belt webdriver [OPTIONS] <URL> [VERBS...]      # one run, verbs execute in order
belt webdriver [OPTIONS] -f script.wd          # verbs from a file, one per line
belt webdriver [OPTIONS] --repl                # one command per stdin line, browser stays open
```

Script files and `--repl` input skip blank lines and lines that start with `#` or `//`. Quote arguments with spaces: `fill "#q" "two words"`.

## Output

One line per step: `ok`, `ok <payload>`, `warn <detail>` or `err <message>`. Colour is off when stdout is not a TTY. The exit code is 1 if any step failed.

- `warn` is not a failure. Examples: a near-blank screenshot, `a11y` findings, `find` with too many matches, a `snapshot` cut at 200 nodes.
- A failed step stops the run. Add `--keep-going` to continue.
- `-q` prints only steps with a payload. `-v` adds step numbers and timings.

## Locators

Any verb that takes a selector accepts a locator:

| Locator | Meaning |
| :--- | :--- |
| `text=Some label` | Innermost element that contains the text |
| `role=button:Save` | ARIA role and accessible name (a `placeholder` names an unlabelled field) |
| `sel=<css>` or bare CSS | CSS selector |
| `ref=e7` | Handle from the last `snapshot` or `find` |
| `a >> b` | Scope: find `a`, then `b` only inside it, e.g. `role=alertdialog >> role=button:Delete` when two buttons share a name. Chains (`a >> b >> c`); not for `ref=` |

Actions retry until the element is present and visible, up to `--timeout`. When several elements match, an action that needs visibility uses the first visible one, so a hidden duplicate does not block it. `upload` does not need visibility and keeps the first match, even a hidden one. Do not add `wait-for` before every `click`. When no element matches, the error lists up to three snapshot nodes whose names share a word with the locator (`did you mean e12 button "Save changes"`), and their refs work at once. A miss on a blank tab says no page is loaded, and a match that is not visible names the viewport. Clicks and typing use real browser input events, so React `onChange` fires.

## Verbs

- `goto <url>` — Navigate. The first URL argument is an implicit `goto`. If the page ends on another origin (a sign-in redirect), it prints `warn` with both origins: the session may have expired.
- `reload` — Reload the current page.
- `viewport <w> <h>` — Set the window size (`1440 900` or `1440x900`). With `--session`, later runs of that session start at this size.
- `wait-for <loc> [timeout]` — Wait until the element is visible and painted.
- `wait-for-url <substr> [timeout]` — Wait until the URL contains the text (redirects).
- `wait-for-hydration [quiet]` — Wait until the DOM stops changing (default `500ms`; alias: `settle`).
- `wait <duration>` — Fixed sleep (`500ms`, `2s`, `1m`).
- `click <loc>` — Click the element.
- `hover <loc>` — Real mouse move, so CSS `:hover` applies.
- `mouse-down <locator|x y>` — Hold the left button with a trusted event, so `setPointerCapture` and `:active` work. A locator is the element's centre; two numbers are a point. Release with `mouse-up`.
- `mouse-move <x> <y> [--steps N] [--over 300ms]` — Move there. `--steps` (default 1) is how many `pointermove`s to send along the path, including the end. `--over` is how long the move takes. While the button is down, each move keeps it down.
- `mouse-up` — Release the left button at the last position. An error if it is not down.
- `drag <from> <to> [--steps N] [--over 300ms]` — `mouse-down`, `mouse-move`, `mouse-up`. `from` and `to` are each a locator or `x y`. A failed move still releases.
- `upload <loc> <path>...` — Attach one or more local files without opening the OS picker; several paths go in one change, as a multi-select would. The locator may name the file input (hidden is fine), an element that contains one, or its `<label>`. Fires `input` and `change`.
- `press <key>` — Key chord: `Enter`, `Escape`, `Meta+O`.
- `type <loc> <text>` — Append text.
- `fill <loc> <text>` — Clear, then type.
- `fill-env <loc> <VAR>` — Like `fill`, with the text read from environment variable `VAR`, so a password stays out of the script, the argument list and the output. An unset `VAR` is an error.
- `type-env <loc> <VAR>` — Same, appending like `type`.
- `eval <js_expr>` — Evaluate JavaScript and print the JSON result, cut at 20,000 characters. Runs like the DevTools console: top-level `await` works, and a later `eval` may declare the same `const` or `let` again.
- `url` — Print the current URL.
- `title` — Print the page title.
- `find <query>` — List interactive nodes whose name contains the text or whose role matches. The refs work with `click`.
- `text [css]` — Visible text of `main`/`body` or a CSS match. Cheaper than `html`.
- `dialog accept [text]|dismiss` — Answer later JS dialogs (default: accept). The setting stays.
- `a11y` — Basic accessibility findings (alt, labels, names, ids, lang). Not a WCAG audit.
- `console [--errors|--full|--clear]` — Buffered console errors, repeats collapsed.
- `snapshot [--all]` — Accessibility tree as `eN role "name"` lines. It shows 200 nodes at most; a longer tree prints `warn`, so use `find` for the rest.
- `frame <substr> | --top` — Aim later commands at an iframe (URL or name), or back at the top page.
- `screenshot [path] [--full-page] [--selector <loc>]` — Capture a PNG.
- `pdf [path]` — Print the page to PDF.
- `html [path]` — Dump the current HTML to a file or stdout.
- `record <path>|stop` — Screencast to a video (`.mp4`, `.mov`, `.webm`, `.gif`, `.mkv`) through `ffmpeg`. Without `ffmpeg`, it keeps JPEG frames and a `frames.ffconcat` list in `<path>.frames/`. While it records, a cursor shows, mouse moves glide, and typing goes one character at a time. A script that ends while it records stops the recording. A bare `stop` does the same, including in `--repl`. Each caption also goes to `<path>.vtt`. An `.mp4`, `.mov` or `.mkv` gets the captions as a subtitle track. A scene title is the chapter; with no scenes, each caption is a chapter. A `.webm` gets the subtitle track only. A `.gif` gets a palette made from the video, at 12 fps. An `.mp4` or `.mov` is libx264 at CRF 18 on the first encode (ffmpeg's own default is 23). `record demo.mp4 crf 16` asks for another value from 0 to 51. `crf` does not apply to other containers. `record demo.mp4 music bed.mp3` loops the file under the narration at about -14 dB, fading in and out; a `.gif` drops it. `takes`, `crf` and `music` go in any order.
- `record <path> takes` — Record in takes, so a long walkthrough reruns only what changed. A take starts at each `scene` whose next step is `goto` or `reload`. Each take runs alone, with viewport and emulation reset to the state after the steps before `record`, and is cached in `<path>.takes/NN-<slug>/` keyed by its steps, voice, flags and starting viewport. `--tts-refresh` and `--frames` record every take again. A take that runs after a cached one starts on the page the cached take ended on. A take whose steps failed under `--keep-going` joins but is not cached. A rerun records only changed takes, then joins: scene transitions are drawn between takes, and captions and chapters move to their place. A take that fails is retried (`--retakes`); if one still fails, nothing is joined and the next run records only it. Folders no take uses are named, not deleted; unused transition bridges are deleted. A take cannot depend on the page state that the take before left: put sign-in or data steps in each take behind `setup`.
- `setup <step>` — Run the step at the start of its take, before recording, with no video. Use it in `takes` for state a take needs: `setup storage set onboarded 1`.
- `record drop` — Leave the video out from here until the next record step (`record speed`, `record stop`, or another `record drop`). Captions inside that span are omitted, the same way a narration cut is. The page still runs.
- `record speed <x>` — From here on, the video plays at `x` times real speed (`4` for a slow wait, `1` to go back). Captions and waits keep real time in the browser; only the video is shorter.
- `if <loc> <step>` — Run the step only if the element is visible now. It checks once and does not wait. A skipped step prints `ok skipped: …`. Quote a locator that has spaces.
- `unless <loc> <step>` — Run the step only if the element is not visible now: `unless "role=button:Import…" click role=button:Review` opens a folded panel and leaves an open one alone.
- `caption [text] [top|bottom] [--say <words>] [duration|auto]` — Show a caption over the page (for `record`). The options come in any order. `--say` gives the voice other words than the screen shows: `caption "v5 ships" --say "version five ships" auto`. It stays until the next caption, or for `duration`. `bottom` is the default; `top` puts it under the header instead. The place is restored after `goto` and `reload`, with the text. `auto` shows it for its reading time (about 200 words a minute, at least 1.5s), and a recording waits that long at 1x, so you need no `wait` after it. `caption` with no text clears it. The next argument is always the text, so `caption close` shows "close" and `caption top` shows "top". `goto` and `reload` show it again; a navigation from a click does not. A timed caption keeps real time, so after `record speed 4` it shows for a quarter as long in the video; use `auto` to keep it at 1x.
- `highlight <loc> [duration]` — Draw a ring around the element for `duration` (default `1s`). A recording waits that long at 1x, so the viewer sees the target before the next step.
- `scroll <loc> [--over 600ms]` — Ease the element to the centre of the viewport, including an inner scroll pane. `--over 0` jumps.
- `zoom <loc> [scale] [--over 600ms]` — Ease a zoom onto the element (scale 1 to 4, default 2): scroll it to centre, then scale the page. The caption and the cursor stay screen-sized. A zoom already in progress eases back to 1 first. `zoom out [--over 600ms]` eases back to 1.
- `scene <title> [cut|fade|dissolve|wipe|slide|card] [left|right|up|down] [--over 500ms]` — Arm a scene entrance. The title is the chapter. The next `goto` or `reload` plays it and cuts the load out of the video. Any other step plays it on this page, where a wipe, slide or dissolve dips through black. The first scene fades up from black. `fade` is the default. `wipe` and `slide` default to `left`. `card` holds the title, then fades into the page.
- `expect-text <loc> <text> [timeout]` — Wait until the element's visible text contains the text (spaces collapsed, case kept). A miss fails the step and quotes what the element reads.
- `expect-attr <loc> <name> <value> [timeout]` — Wait until the attribute reads exactly the value. Catches a `click` that printed `ok` but changed nothing: `click role=button:Relations` then `expect-attr role=button:Relations aria-expanded true`. A miss quotes the value it has. Hidden elements count.
- `expect-count <loc> <n> [timeout]` — Wait until exactly `n` visible elements match. `0` checks that none show. Not for `ref=`.
- `select <loc> <option>` — Choose a native `<select>` option by its value or label, firing `input` and `change`. The locator may name the select, its `<label>`, or a box that holds it. Prints the label chosen.
- `check <loc>` — Click a checkbox, radio or `aria-checked` switch (or its label) when it is not checked, then confirm it changed. A hidden styled input fails the visibility check: name its label.
- `uncheck <loc>` — The same, to clear it. A radio cannot be cleared by a click.
- `storage set <key> <value>` / `storage clear [prefix]` — Change `localStorage` for the next `goto` or `reload`, before the page's own scripts run, so an app boots with a known layout or without stale drafts. It applies once, in the top frame, on the origin that loads. A click that navigates does not apply it.
- `emulate <what> <value>` — Override what the page sees for the rest of the run: `color-scheme light|dark`, `reduced-motion reduce|no-preference`, `user-agent <text>`, `geolocation <lat> <lon>` (the permission is granted), `touch on|off`.
- `tabs` — List the open tabs, newest first, `*` on the one the run drives.
- `tab <n|text> [timeout]` — Drive tab `n` from `tabs`, or the first whose URL or title contains the text. It waits for a popup that is still opening. The tab gets the run's viewport, emulation, `--init-script`s and mocks; a popup's first page has already loaded without them. Not while recording.
- `requests [filter]` — Print every request since launch, or those whose URL contains the filter: status (`ERR` if it failed), method, URL, type, size, time, and `mocked`.
- `har <path>` — Write the request log as HAR 1.2, without bodies, for DevTools or a HAR viewer.
- `mock <url-pattern> [--status <n>] [--body <text> | --file <path>] [--type <mime>]` — Answer requests whose URL matches with this response (status 200 and an empty body by default), in this tab and any later one. The pattern spans the whole URL: `*` is any run, `?` one character, so start it with `*` (`*/api/users*`). The type comes from `--type`, the file's extension, or JSON-looking text. CORS headers allow any origin. `mock <pattern> --abort` fails the request instead; `mock clear` removes every mock. The newest matching mock wins.
- `include <file> [name=value ...]` — `--file` only, own line. Splice in another script (shared login). Path is relative to the including file. Pairs fill it by `--var` rules; no pairs means literal. Cycles fail with the chain. Errors nest: `line 2: login.wd: line 3: …`.
- `close` — End the run (useful in `--repl`).

## Options

- `-s, --session <name>` — Persistent profile: cookies (including HttpOnly), `localStorage`, `sessionStorage`, IndexedDB, and the last `viewport`. Not the open page: give a URL each run.
- `--user-data-dir <dir>` — Custom browser profile directory.
- `--list-sessions` — List stored session profiles and their sizes.
- `--clear-session <name>` — Delete a stored session profile.
- `-b, --browser <path>` — Browser binary (Chromium, Chrome, Brave).
- `--browser-arg <flag>` — Extra browser flag, repeatable. Running as root already adds `--no-sandbox` and `--disable-dev-shm-usage`. It cannot remove the built-in `--disable-gpu`; use `--webgl` for that.
- `--webgl` — Turn off the built-in `--disable-gpu`, so a page can create a WebGL context. See [WebGL](#webgl).
- `-t, --timeout <duration>` — Default step timeout (default `30s`).
- `-f, --file <path>` — Read a script file instead of CLI verbs.
- `--var <name=value>` — Fill a `--file` script used as a template. `{{name}}` takes the value inside any token; a name repeated becomes a list, which a whole token `{{name...}}` spreads one token per value. Filled after tokenizing, and a filled value is always an argument: it cannot start a step or end a list such as `upload`'s paths. An unset placeholder or an unused `--var` fails the run. `${…}`, including `${{a}}`, is left alone for `eval`'s JavaScript. Without `--var`, a script is literal: `{{name}}` stays text. With `--var`, `\{{` is a literal `{{`: `click 'role=button:\{{DATE}}'`.
- `--repl, -` — Stream commands from stdin, one per line.
- `--keep-going` — Continue after a failed step.
- `--end-marker <text>` — In `--repl`, print the text on its own line after each command.
- `--dry-run` — Run the script with `record` steps skipped and no speech, so a walkthrough's locators and flow check in seconds. Scenes, zooms and captions still play on the page.
- `--retake <take>` — With `record <path> takes`, record this take again although it is cached: its number, its scene title, or `all`. Repeatable.
- `--retakes <n>` — With `record <path> takes`, try a failed take up to `n` times (default `1`).
- `--plan` — With `record <path> takes`, print one line per take, `cached` or `record (new|changed|forced|no cache)` (no cache: `--dry-run`, `--tts-refresh` or `--frames`), and exit 0: no browser, no steps, no speech. It decides as a run does, honouring `--retake`, `--dry-run`, `--tts-refresh` and `--frames`, so a wrapper can reset app data only when take 1 will record. Errors without a takes script.
- `--frames <dir>` — Save a PNG at each caption as it shows, with any zoom applied, named `<step>-<first words>.png`. With `--dry-run` it is a contact sheet of the video in seconds: check that each caption plays over the right state before recording.
- `--init-script <file>` — Run the JavaScript in every new document, before the page's own scripts. Repeatable. The DOM is not built yet, so wait for `DOMContentLoaded` to touch it. See [Every page](#every-page).
- `--narrate` — Speak each caption shown while recording, and mix the speech into the video. Uses `say` on macOS, `espeak-ng` elsewhere. See [Narration](#narration).
- `--tts <backend>` — Narrate with `say`, `espeak`, `yappr` or `elevenlabs`. Each takes `:voice` (`say:Samantha`, `yappr:af_sky`, `elevenlabs:<voice_id>`). Any other value is a command with `{out}` for the WAV file to write, and `{text}` for the text (without `{text}`, the text goes to stdin). It runs without a shell.
- `--tts-refresh` — Make the run's speech again instead of reading the cache, for a change the cache key cannot see (yappr's engine, a server-side voice setting).
- `--headed` — Show the browser window.
- `-q, --quiet` — Print only steps that carry a payload.
- `-v, --verbose` — Step numbers and timings.
- `-h, --help` — Print help.
- `-V, --version` — Print the version.

## WebGL

Belt always passes `--disable-gpu` unless the run uses `--webgl`. An extra `--browser-arg` cannot turn that flag off.

A software renderer still needs both of these:

```sh
belt webdriver --webgl \
  --browser-arg=--use-angle=swiftshader \
  --browser-arg=--enable-unsafe-swiftshader \
  https://example.com screenshot out.png
```

If Chrome's GPU process dies, `getContext("webgl")` returns null and can stay null for minutes, including on `about:blank` and a fresh profile. Belt prints the `gl_factory` and `Exiting GPU process` lines as `warn` when Chrome writes them, and `console --errors` keeps them.

## Every page

`--init-script` runs before the page builds its DOM, on every `goto`, `reload` and link. To hide dev-only chrome in each scene of a recording, wait for the DOM:

```js
// hide-devtools.js
addEventListener("DOMContentLoaded", () =>
  document.head.insertAdjacentHTML("beforeend",
    "<style>.tsqd-open-btn-container{display:none!important}</style>"));
```

```sh
belt webdriver --init-script hide-devtools.js -f walkthrough.wd
```

## Narration

With `--narrate` or `--tts`, a caption shown while recording is spoken. The step waits until the speech ends (plus 0.25s), with the video at 1x, so the voice and the captions always match. A timed or `auto` caption stays up at least as long as its speech.

- All the speech is made before the browser starts, so a broken backend fails early. Clips are cached in `~/.local/share/belt/webdriver/tts/`, by backend and text, so a re-run speaks only the captions that changed. The cache keeps the clips used most recently up to 64 MB; a clip the run uses is never pruned. A caption made later (for example in `--repl`) is cut out of the video while its speech is made.
- `--dry-run` checks a narrated script without the voice or the video. Fix every `err` there before the real take.
- `yappr` is `elevenlabs` aimed at yappr's headless server (`$YAPPR_URL`, default `http://localhost:8000`), with Kokoro's `af_aoede` voice unless you give one (`yappr:af_sky`). Start it with `bun run serve` in yappr.
- `elevenlabs` calls `POST $ELEVENLABS_URL/v1/text-to-speech/<voice_id>?output_format=pcm_24000` (default URL `https://api.elevenlabs.io`), with `$ELEVENLABS_API_KEY` as `xi-api-key` when it is set, and `$ELEVENLABS_MODEL` (default `eleven_multilingual_v2`). Any server with the same API works. `curl` sends the request, and the key goes to it on stdin, not in its arguments. Two requests run at once, as smaller plans allow; set `$ELEVENLABS_CONCURRENCY` for more. A `429` or `5xx` is retried with backoff, honouring `Retry-After`. Every clip is fetched before the browser starts, and one that fails does not stop the others from caching.
- A `.gif` has no sound: the narration is dropped, with a `warn`.

```sh
# demo.wd
record demo.mp4
goto https://example.com
caption "This is the example domain." auto
highlight "text=More information"
click "text=More information"
caption "And this is where the link goes."
stop
```

```sh
belt webdriver --tts elevenlabs -f demo.wd   # demo.mp4 + demo.vtt
```

## Recipes

### A script template

```sh
# attach.wd
goto https://github.com/{{repo}}/pull/{{pr}}
upload 'input[type=file]' {{files...}}
```

```sh
belt webdriver --session github -f attach.wd --var repo=o/r --var pr=12 --var files=a.png --var files=b.png
```

Screenshots and exports:

```bash
belt webdriver https://example.com screenshot out.png
belt webdriver https://example.com viewport 1440 900 screenshot out.png --full-page
belt webdriver https://example.com screenshot card.png --selector "role=article:Pricing"
belt webdriver https://example.com pdf doc.pdf
```

Inspect a page without a screenshot. `snapshot` and `text` are cheaper than `html`:

```bash
belt webdriver http://localhost:3000 wait-for-hydration snapshot
belt webdriver http://localhost:3000 find Save click ref=e7 console --errors
```

Multi-hop login with a persistent session:

```bash
# Hop 1: log in and store the session
belt webdriver --session app http://localhost:3000/login \
  fill "#email" "admin@example.com" \
  fill "#password" "secret123" \
  click "role=button:Sign in" \
  wait-for-url /dashboard

# Hop 2: open a protected route with the stored session
belt webdriver --session app http://localhost:3000/admin/settings screenshot settings.png

belt webdriver --clear-session app
```

Interactive drive. The browser launches once, and each stdin line runs when it arrives:

```bash
belt webdriver --repl --end-marker '---' <<'SCRIPT'
goto http://localhost:3000
wait-for-hydration
snapshot
click "text=Get started"
url
SCRIPT
```

Sessions live under `~/.local/share/belt/webdriver/sessions/<name>/`.
