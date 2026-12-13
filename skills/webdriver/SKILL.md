---
name: webdriver
description: "Headless browser CLI over CDP: screenshots, PDF, DOM/text/accessibility snapshots, console and network logs, form driving, persistent login sessions, and recorded narrated walkthrough videos. Use when testing or inspecting a web UI, local dev server, or capturing a page."
---

# `webdriver`

Drives Chromium/Chrome/Brave over the DevTools Protocol. One binary: `belt webdriver` or `belt-webdriver`.

Install: `curl -fsSL https://raw.githubusercontent.com/alanrsoares/belt/main/install.sh | sh -s -- belt webdriver`

## Usage

```bash
belt webdriver [OPTIONS] <URL> [VERBS...]   # verbs run in order
belt webdriver [OPTIONS] -f script.wd       # one or more steps per line
belt webdriver [OPTIONS] --repl             # one command per stdin line, browser stays open
```

Scripts and `--repl` skip blank lines and lines starting `#` or `//`. Quote arguments with spaces: `fill "#q" "two words"`.

## Output

One line per step: `ok`, `ok <payload>`, `warn <detail>`, or `err <message>`. Exit code 1 if any step failed. No colour when stdout is not a TTY.

- `warn` is not a failure: near-blank screenshot, `a11y` findings, too many `find` matches, `snapshot` cut at 200 nodes.
- A failed step stops the run unless `--keep-going`.
- `--json`: one object per line instead, `{"step":3,"verb":"text","ok":true,"value":"Welcome","ms":41}`. A failure is `"ok":false,"error":"…"`, a warning adds `"warn":"…"`. `value` is JSON where natural: `eval` results unquoted, `snapshot`/`find` as `[{"ref","role","name"}]`, `console` as an array of lines, `screenshot`/`pdf` as `{"path","bytes"}`; else the text. Lines with no step: `{"event":"dialog","value":…}`, `{"event":"gpu","warn":…}`, and `{"verb":"record",…}` when a run ends mid-recording. A run that stops on a failure also prints the error on stderr. Not with `record … takes`.

## Locators

| Locator | Matches |
| :--- | :--- |
| `text=Some label` | Innermost element containing the text |
| `role=button:Save` | ARIA role and accessible name, as in Chrome's tree (`placeholder` names an unlabelled field). Buttons, links, headings, tabs, options, rows and cells are named by their text; containers (dialog, region, group, article, list) only by `aria-label`, `aria-labelledby` or their own legend/caption/figcaption. An exact name wins over a substring: `:Publish` hits the button named “Publish”, not one merely containing it, unless that one is hidden |
| `role=button:="Save"` | Exact accessible name, case-insensitive and whitespace-collapsed; no substring fallback |
| `sel=<css>` or bare CSS | CSS selector |
| `ref=e7` | Handle from the last `snapshot` or `find` in the same command, `--repl` or `--session`. A new call has no refs: use `role=` or `text=` |
| `a >> b` | `b` inside `a`: `role=alertdialog >> role=button:Delete`. Chains; not for `ref=` |

Actions retry until the element is present and visible, up to `--timeout`, so skip `wait-for` before `click`. `click`, `fill`, `type`, `check` and `select` also wait until it is enabled (not `disabled`, not `aria-disabled="true"`, not in a disabled `fieldset`), and fail `… matched but is disabled` if it never is. Of several matches, the first visible wins (`upload` takes the first, hidden or not). Input is real browser events, so React `onChange` fires. When a `role=` locator lands on an element whose name differs from the one queried, the step prints it — `ok button "Show what Publishing holds"` — so a wrong target is visible at once.

A miss explains itself: nodes sharing a word (`did you mean e12 button "Save changes"`), else nodes of the same role (`same role: …`), with refs usable at once. A blank tab says no page loaded; a hidden match names the viewport.

## Verbs

Recording verbs are one line here; read [`RECORDING.md`](RECORDING.md) before writing a `record` script.

- `goto <url>` — Navigate. A first bare URL is an implicit `goto`. Landing on another origin (sign-in redirect) prints `warn`: the session may have expired.
- `reload` — Reload.
- `viewport <w> <h>` — Window size (`1440 900` or `1440x900`). Saved in a `--session`.
- `wait-for <loc> [timeout]` — Until visible and painted.
- `wait-for-url <substr> [timeout]` — Until the URL contains the text.
- `wait-for-hydration [quiet]` — Until the DOM stops changing (default `500ms`; alias `settle`).
- `wait <duration>` — Fixed sleep (`500ms`, `2s`, `1m`).
- `click <loc>` — Click.
- `hover <loc>` — Real mouse move; CSS `:hover` applies.
- `mouse-down <locator|x y>` — Hold the left button (trusted: `setPointerCapture`, `:active` work). Locator means its centre.
- `mouse-move <x> <y> [--steps N] [--over 300ms]` — Move, sending `N` `pointermove`s (default 1) over the duration. A held button stays down.
- `mouse-up` — Release at the last position; error if not held.
- `drag <from> <to> [--steps N] [--over 300ms]` — Down, move, up; each end a locator or `x y`. A failed move still releases.
- `upload <loc> <path>...` — Attach files without the OS picker, all in one change. Locator: the file input (hidden is fine), a box holding one, or its `<label>`.
- `press <key>` — Key chord: `Enter`, `Escape`, `Meta+O`.
- `type <loc> <text>` — Append text.
- `fill <loc> <text>` — Clear, then type.
- `fill-env <loc> <VAR>` — `fill` from env var `VAR`, so a secret stays out of the script, argv and output. Unset is an error.
- `type-env <loc> <VAR>` — Same, appending.
- `eval <js_expr>` — Print the JSON result (cut at 20,000 chars). Console semantics: top-level `await`, and a later `eval` may redeclare a `const`/`let`.
- `url` — Current URL.
- `title` — Page title.
- `find <query>` — Interactive nodes whose name contains the text or whose role matches; refs work with `click`.
- `text [css]` — Visible text of `main`/`body` or a match. Cheaper than `html`.
- `markdown [loc]` — Readable content as Markdown under `Title:` and `URL:` lines: headings, paragraphs, absolute links, lists, code, quotes, image alts, simple tables. Skips nav, header, footer, aside, forms and hidden elements. Same root and cap as `text`; cheaper than `html` and keeps more structure than `text`.
- `dialog accept [text]|dismiss` — Answer later JS dialogs (default accept). Persists.
- `a11y` — Basic findings (alt, labels, names, ids, lang). Not a WCAG audit.
- `console [--errors|--full|--clear]` — Buffered console errors, repeats collapsed.
- `snapshot [--all]` — Accessibility tree as `eN role "name"`, max 200 nodes (`warn` past that; use `find`).
- `frame <substr> | --top` — Target an iframe by URL or name, or the top page.
- `screenshot [path] [--full-page] [--selector <loc>]` — PNG.
- `pdf [path]` — Print to PDF.
- `html [path]` — Current HTML to a file or stdout.
- `record <path>|stop` — Screencast via `ffmpeg`; options `crf N`, `music f`.
- `record <path> takes` — Record in cached takes; reruns record only changed ones.
- `setup <step>` — In takes: run at the take's start, before recording.
- `record drop` — Omit video until the next record step.
- `record speed <x>` — Play the video from here at `x` times real speed.
- `if <loc> <step>` — Run the step only if the element is visible now (no wait). A skip prints `ok skipped: …`.
- `unless <loc> <step>` — Only if not visible now: `unless "role=button:Import…" click role=button:Review`.
- `caption [text] [top|bottom] [--say <words>] [duration|auto]` — Caption over the page; bare clears.
- `highlight <loc> [duration]` — Ring the element (default `1s`).
- `scroll <loc> [--over 600ms]` — Ease it to the viewport centre.
- `zoom <loc> [scale] [--over 600ms]` — Zoom onto it (1–4, default 2); `zoom out` eases back.
- `scene <title> [effect] [edge] [--over 500ms]` — Scene entrance and chapter, played by the next `goto`/`reload`.
- `expect-text <loc> <text> [timeout]` — Until visible text contains it (spaces collapsed, case kept). A miss quotes what it reads.
- `expect-attr <loc> <name> <value> [timeout]` — Until the attribute equals the value; hidden elements count. Proves a `click` did something: `expect-attr role=button:Relations aria-expanded true`.
- `expect-count <loc> <n> [timeout]` — Until exactly `n` visible matches (`0`: none). Not for `ref=`.
- `select <loc> <option>` — Native `<select>` by value or label; fires `input`/`change`; prints the label. Locator: the select, its `<label>`, or a box holding it.
- `check <loc>` — Check a checkbox, radio or `aria-checked` switch (or its label) and confirm. For a hidden styled input, name its label.
- `uncheck <loc>` — Same, to clear. A radio cannot be cleared.
- `storage set <key> <value>` / `storage clear [prefix]` — Change `localStorage` before the page's scripts on the next `goto`/`reload`: once, top frame, loading origin. A navigating click does not apply it.
- `cookie set <name> <value> [url]` / `cookie clear` — Set a cookie now, for `url` or the current page (must be http/https); `clear` empties the whole cookie jar. Lasts for the browser, so later tabs see it.
- `header set <name> <value>` / `header clear` — Send an extra header with every later request, in this and later tabs. Setting a name again replaces it.
- `init-script <file>` — Like `--init-script`, but from mid-run: runs in every new document from the next `goto`/`reload`, in this and later tabs.
- `emulate <what> <value>` — For the rest of the run: `color-scheme light|dark`, `reduced-motion reduce|no-preference`, `user-agent <text>`, `geolocation <lat> <lon>` (permission granted), `touch on|off`.
- `tabs` — Open tabs, newest first, `*` on the driven one.
- `tab <n|text> [timeout]` — Drive tab `n` or the first whose URL/title contains the text; waits for an opening popup. Gets the run's viewport, emulation, init scripts and mocks (a popup's first page loaded without them). Not while recording.
- `requests [filter]` — Requests since launch (or URL containing filter): status (`ERR` on failure), method, URL, type, size, time, `mocked`.
- `har <path>` — Request log as HAR 1.2, no bodies.
- `mock <url-pattern> [--status <n>] [--body <text> | --file <path>] [--type <mime>]` — Answer matching requests (default 200, empty) in this and later tabs. Pattern spans the whole URL: `*` any run, `?` one char (`*/api/users*`). Type from `--type`, file extension, or JSON-looking body. CORS open. `--abort` fails the request; `mock clear` removes all. Newest match wins.
- `include <file> [name=value ...]` — `--file` only, own line. Splice in another script (shared login). Path is relative to the including file. Pairs fill it by `--var` rules; no pairs means literal. Cycles fail with the chain. Errors nest: `line 2: login.wd: line 3: …`.
- `close` — End the run (for `--repl`).

## Options

- `-s, --session <name>` — Persistent profile: cookies (HttpOnly too), `localStorage`, `sessionStorage`, IndexedDB, last `viewport`. Not the open page: pass a URL each run. Stored in `~/.local/share/belt/webdriver/sessions/<name>/`.
- `--user-data-dir <dir>` — Custom profile directory.
- `--list-sessions` — Stored sessions, last used first: name, size, last-used date (UTC), the origin the last run ended on, and `(in use)` while a browser holds it.
- `--clear-session <name>` — Delete a session.
- `--prune-sessions` — Delete sessions unused for `--older-than`; one a browser holds stays. With `--dry-run`, only list them.
- `--older-than <duration>` — With `--prune-sessions`: `30d`, `12h`, `90m`.
- `-b, --browser <path>` — Browser binary.
- `--browser-arg <flag>` — Extra browser flag, repeatable. Root runs already add `--no-sandbox --disable-dev-shm-usage`.
- `--webgl` — Drop the built-in `--disable-gpu` (no `--browser-arg` can). Software rendering also needs `--browser-arg=--use-angle=swiftshader --browser-arg=--enable-unsafe-swiftshader`. A dead GPU process makes `getContext("webgl")` null for minutes; its `gl_factory`/`Exiting GPU process` lines print as `warn` and stay in `console --errors`.
- `--cdp <url>` — Attach to a running Chromium (a browserless container, a pre-warmed browser) at `ws://host:port[/path][?token=…]` or `http://…` instead of launching one. The `?query` goes on every DevTools request. Opens its own tab and closes it at exit; a `/devtools/page/<id>` URL drives that tab and leaves it open. The browser keeps running. No TLS: put `wss://` behind a local proxy. Not with `--headed`, `--browser`, `--browser-arg`, `--webgl`, `--session`, `--user-data-dir` or `record`.
- `-t, --timeout <duration>` — Default step timeout (`30s`).
- `-f, --file <path>` — Read steps from a script file.
- `--var <name=value>` — Fill the `--file` script as a template. `{{name}}` fills inside any token; a repeated name is a list, spread by a whole token `{{name...}}`. Filled after tokenizing, so a value is always an argument: it cannot start a step or end a list. Unset placeholders and unused `--var`s fail. `${…}` and `${{a}}` stay for JavaScript. No `--var`: `{{name}}` is literal. With `--var`, `\{{` is a literal `{{`.
- `--repl, -` — Commands from stdin, one per line.
- `--keep-going` — Continue after a failed step.
- `--end-marker <text>` — In `--repl`, print the text after each command.
- `--dry-run` — Skip `record` and speech to check a walkthrough in seconds. With `--prune-sessions`, list what would go.
- `--retake <take>` — Re-record a cached take: number, scene title, or `all`. Repeatable.
- `--retakes <n>` — Retries for a failed take (default `1`).
- `--plan` — Print per take whether it would be cached or recorded, then exit 0.
- `--frames <dir>` — PNG at each caption; with `--dry-run`, a contact sheet.
- `--deny-private` — Refuse requests to hosts that resolve to a loopback, RFC 1918, link-local (cloud metadata), CGNAT or IPv6 private address. Each redirect hop is checked again. A refused `goto` fails with `blocked: <host> resolves to <ip>`; refused subresources show as `ERR` in `requests`. Covers the driven tab and tabs taken with `tab`. It does not cover workers, or popups before `tab`. belt resolves the host separately from the browser, so a DNS answer that changes between the two lookups gets through.
- `--idle-timeout <duration>` — With `--repl`: no command for that long closes the browser and exits 0, so a crashed parent leaves no Chromium behind.
- `--init-script <file>` — JavaScript in every new document before the page's own, repeatable. The DOM is not built yet: wrap DOM work in `addEventListener("DOMContentLoaded", …)`.
- `--narrate` — Speak captions while recording (`say` on macOS, else `espeak-ng`).
- `--tts <backend>` — Narrate with `say`, `espeak`, `yappr`, `elevenlabs` (each `:voice`), or a command with `{out}` and `{text}`.
- `--tts-refresh` — Remake cached speech.
- `--headed` — Show the browser window.
- `--json` — One JSON object per step (see Output). Works with `-q`, `--repl` and `--end-marker`.
- `-q, --quiet` — Only steps with a payload.
- `-v, --verbose` — Step numbers and timings.
- `-h, --help` — Help.
- `-V, --version` — Version.

## Recipes

```bash
belt webdriver https://example.com viewport 1440 900 screenshot out.png --full-page
belt webdriver https://example.com screenshot card.png --selector "role=article:Pricing"   # <article aria-labelledby=…>
belt webdriver http://localhost:3000 wait-for-hydration snapshot          # inspect cheaply
belt webdriver http://localhost:3000 find Save click ref=e7 console --errors
```

Login once, reuse the session:

```bash
belt webdriver --session app http://localhost:3000/login \
  fill "#email" "admin@example.com" fill-env "#password" APP_PASSWORD \
  click "role=button:Sign in" wait-for-url /dashboard
belt webdriver --session app http://localhost:3000/admin/settings screenshot settings.png
```

Template:

```sh
# attach.wd
goto https://github.com/{{repo}}/pull/{{pr}}
upload 'input[type=file]' {{files...}}
```

```sh
belt webdriver --session github -f attach.wd --var repo=o/r --var pr=12 --var files=a.png --var files=b.png
```

Interactive, browser launched once:

```bash
belt webdriver --repl --end-marker '---' <<'SCRIPT'
goto http://localhost:3000
snapshot
click "text=Get started"
url
SCRIPT
```
