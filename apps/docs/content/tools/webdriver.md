+++
title = "webdriver"
description = "Browser automation, persistent sessions, screenshots, and --repl."
weight = 5

[extra]
icon = "icons/webdriver.svg"
install = "brew install alanrsoares/tap/belt-webdriver"
example = "belt webdriver --session app http://localhost:3000 snapshot"
+++

`webdriver` is a fast, zero-dependency browser automation CLI and screenshot
engine. It drives Chrome/Chromium over the DevTools Protocol, supports
persistent sessions (`--session`), a line-driven REPL mode (`--repl`),
screenshots, PDF export, DOM dumps, and a small step DSL for scripts.

{{ <demo_video src="demo/webdriver.mp4" captions="demo/webdriver.vtt" label="belt webdriver drives a demo app with scene transitions, zoom, dark mode and narration, recorded by itself" /> }}

This video, narration included, was recorded by `webdriver` itself, from
[`apps/docs/demo/webdriver.wd`](https://github.com/alanrsoares/belt/blob/main/apps/docs/demo/webdriver.wd).
Run `scripts/record-docs-demo.sh` to record it again.

## Usage

```text
belt-webdriver [OPTIONS] <URL> [STEPS...]
```

Also available as `belt webdriver`.

### Examples

```sh
belt webdriver --session app http://localhost:3000 click 'role=button:Save'
belt webdriver http://example.com screenshot out.png
belt webdriver --repl --keep-going --end-marker '@@done@@'
```

`SIGINT`, `SIGTERM` and `SIGHUP` close the browser, remove its temporary
profile and exit `130`. After a `SIGKILL`, the next launch on macOS or Linux
cleans up instead.

## Sample output

```text
$ belt webdriver --session app http://localhost:3000 snapshot
e1  link      "Dashboard"
e2  textbox   "Email"
e3  button    "Save"
e4  button    "Sign out"

$ belt webdriver --session app http://localhost:3000 \
    fill 'role=textbox:Email' 'me@example.com' \
    click 'role=button:Save' \
    settle \
    screenshot saved.png
saved.png
```

Snapshot `ref=eN` handles live in memory for the current invocation (use `--repl`
or `belt mcp` to reuse `ref=e2` across turns; use `role=...` or CSS selectors
across separate CLI invocations).

## Options

| Flag                         | Meaning                                                       |
| :--------------------------- | :------------------------------------------------------------ |
| `-b, --browser <path>`       | Custom browser binary path.                                   |
| `--browser-arg <flag>`       | Extra flag handed to the browser binary verbatim.             |
| `--webgl`                    | Omit `--disable-gpu` so the page can create a WebGL context.  |
| `--cdp <url>`                | Drive a running browser at this DevTools URL instead of launching one. |
| `-s, --session <name>`       | Use a persistent named session.                               |
| `--user-data-dir, --profile` | Use a specific user data directory.                           |
| `-t, --timeout <dur>`        | Default timeout per step (e.g. `60s`, `500ms`).               |
| `--headed, --no-headless`    | Show the browser window.                                      |
| `--list-sessions, sessions`  | List stored sessions, last used first, with size, date and origin. |
| `--clear-session <name>`     | Clear a stored session.                                       |
| `--prune-sessions`           | Delete sessions unused for `--older-than`; `--dry-run` lists them. |
| `--older-than <dur>`         | With `--prune-sessions`: how long unused (e.g. `30d`, `12h`). |
| `--repl`                     | Read one command per line from stdin and stream results back. |
| `--keep-going`               | Continue after a failed step instead of aborting the batch.   |
| `--end-marker <line>`        | In `--repl`, print this line after each command's output.     |
| `--idle-timeout <duration>`  | In `--repl`, close the browser and exit 0 after this long without a command. |
| `--deny-private`             | Refuse requests and redirects to loopback, private, link-local or metadata addresses. |
| `-f, --file <path>`          | Read steps from a script file instead of CLI verbs.           |
| `--var <name=value>`         | Fill `{% raw %}{{name}}{% endraw %}` in a `--file` script template. |
| `--dry-run`                  | Skip `record` steps and speech, to check a script fast.       |
| `--retake <take>`           | Record a cached take again (number, title or `all`).          |
| `--retakes <n>`             | Try a failed take up to n times (default 1).                  |
| `--plan`                    | With takes, print per take `cached` or `record`, then exit.   |
| `--frames <dir>`             | Save a PNG at each caption; with `--dry-run`, a contact sheet. |
| `--init-script <file>`       | Run the JavaScript in every new document (repeatable).        |
| `--narrate`                  | Speak captions while recording.                               |
| `--tts <backend>`            | Narrate with say, espeak, [yappr](https://github.com/alanrsoares/yappr) or elevenlabs.|
| `--tts-refresh`              | Make the run's speech again instead of using the cache.       |
| `--json`                     | Print one JSON object per step (`step`, `verb`, `ok`, `value` or `error`, `ms`). |
| `-q, --quiet`                | Print only steps that carry a payload.                        |
| `-v, --verbose`              | Print step numbers and timings.                               |
| `-h, --help`                 | Print help.                                                   |
| `-V, --version`              | Print version.                                                |

## Steps

The step DSL lets you script a session in one invocation:

```sh
belt webdriver http://localhost:3000 \
  click 'role=button:Save' \
  fill 'role=textbox:Email' 'me@example.com' \
  press Enter \
  settle
```

Pointer steps accept two options:

| Flag           | Meaning                                                |
| :------------- | :----------------------------------------------------- |
| `--steps <n>`  | Number of `pointermove` steps for `mouse-move`/`drag`. |
| `--over <dur>` | Duration to spread the movement over (default 300ms).  |

Verb-specific options:

| Flag                            | Meaning                                                     |
| :------------------------------ | :---------------------------------------------------------- |
| `--all`                         | With `snapshot`: print the full accessibility tree.         |
| `--errors`, `--full`, `--clear` | With `console`: show buffered errors, everything, or clear. |
| `--dpr <n>`                     | With `viewport`: device pixels per CSS pixel (default 1).   |
| `--full-page`, `--selector`     | With `screenshot`: capture the whole page or one element.   |
| `--say <words>`                 | With `caption`: speak these words instead of the caption.   |
| `--status`, `--body`, `--type`  | With `mock`: the response's status, body text and type.     |
| `--file <path>`, `--abort`      | With `mock`: answer with a file's bytes, or fail instead.   |

Checks fail the run when the page does not get there in time:

```sh
belt webdriver http://localhost:3000/cart \
  select 'role=combobox:Size' Large \
  check 'text=Gift wrap' \
  expect-text 'role=status' 'Added' \
  expect-count 'role=listitem' 3
```

`emulate` overrides what the page sees for the rest of the run:
`color-scheme dark`, `reduced-motion reduce`, `user-agent <text>`,
`geolocation <lat> <lon>`, `touch on`.

`mock` answers matching requests without the network, `requests` prints the
log, and `har` saves it. `tab` follows a popup:

```sh
belt webdriver http://localhost:3000 \
  mock '*/api/users*' --file users.json \
  mock '*/analytics*' --abort \
  click 'text=Sign in with GitHub' \
  tab github.com \
  requests /api/ \
  har run.har
```

`sheet` puts pictures from disk on one PNG, each under its name. The page does
not change:

```sh
belt webdriver http://localhost:3000 \
  viewport 1280 800 screenshot wide.png \
  viewport 390 844 --dpr 2 screenshot phone.png \
  sheet both.png wide.png phone.png
```

`record demo.mp4 music bed.mp3` loops a music bed under the narration.

## Benchmarks

For the same seven browser tasks, the CLI used about 3.5 times fewer tokens
than Claude in Chrome. See the [benchmarks guide](@/guides/webdriver-benchmarks.md)
for the full results and how to rerun them.

## Agent skills

```sh
npx skills add alanrsoares/belt -s webdriver
```
