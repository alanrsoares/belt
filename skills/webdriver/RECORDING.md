# Recording walkthroughs

Detail for `record`, takes, captions, scenes and narration. `SKILL.md` lists each verb and flag in one line.

## `record`

`record <path>|stop` screencasts through `ffmpeg` to `.mp4`, `.mov`, `.webm`, `.gif` or `.mkv`.

- Without `ffmpeg`: JPEG frames and `frames.ffconcat` in `<path>.frames/`.
- While recording: a cursor shows, mouse moves glide, typing goes one character at a time.
- One recording has one size: `viewport` with another size fails. For a second width, use `record stop`, `viewport`, then `record` to a new file.
- The script's end, or a bare `stop` (also in `--repl`), stops it.
- Captions go to `<path>.vtt`. `.mp4`/`.mov`/`.mkv` also get a subtitle track and chapters: scene titles, or each caption when there are no scenes. `.webm` gets the subtitle track only.
- `.gif`: palette from the video, 12 fps, no sound (narration dropped with `warn`, `music` dropped).
- `.mp4`/`.mov`: libx264 CRF 18 on first encode (ffmpeg default is 23). `crf N` (0–51) changes it; other containers ignore it.
- `music bed.mp3` loops under the narration at about -14 dB, fading in and out.
- `takes`, `crf` and `music` go in any order.

`record drop` omits the video until the next record step (`record speed`, `record stop`, `record drop`). Captions in that span are omitted too. The page still runs.

`record speed <x>` plays the video from here at `x` times real speed (`4` for a slow wait, `1` to go back). The browser keeps real time; only the video is shorter.

## Takes

`record <path> takes` reruns only what changed in a long walkthrough.

- A take starts at each `scene` whose next step is `goto` or `reload`. Steps that show nothing may come between: `setup`, `storage`, `cookie`, `header`, `init-script`, `mock`.
- Each take runs alone: viewport and emulation reset to the state after the steps before `record`.
- Cache: `<path>.takes/NN-<slug>/`, keyed by steps, voice, flags and starting viewport. `--tts-refresh` and `--frames` record every take again; `--retake` forces one.
- A take after a cached one starts on the page the cached take ended on.
- A take that failed under `--keep-going` joins but is not cached. A failed take is retried (`--retakes`); if it still fails, nothing joins and the next run records only it.
- The join draws scene transitions between takes and moves captions and chapters into place.
- Unused take folders are named, not deleted. Unused transition bridges are deleted.
- Only the viewport and emulation are put back. A `storage`, `cookie`, `header`, `init-script` or `mock` step inside a take does not run when that take is cached: put it before `record`, or repeat it in each take that needs it.
- A take cannot rely on the page state the take before left. Put sign-in or data steps in each take behind `setup <step>`: it runs at the take's start, before recording, with no video (`setup storage set onboarded 1`).
- `--plan` prints `cached` or `record (new|changed|forced|no cache)` per take and exits 0 with no browser. It honours `--retake`, `--dry-run`, `--tts-refresh` and `--frames` (the last three mean no cache), so a wrapper can reset app data only when take 1 will record.

## Captions and staging

`caption [text] [top|bottom] [--say <words>] [duration|auto]`, options in any order.

- The next argument is always the text: `caption close` shows "close". Bare `caption` clears it.
- Stays until the next caption, or for `duration`. `auto` is reading time (about 200 wpm, at least 1.5s); a recording waits that long at 1x, so no `wait` is needed after it.
- `bottom` by default; `top` puts it under the header.
- `--say` gives the voice other words: `caption "v5 ships" --say "version five ships" auto`.
- `goto` and `reload` show it again, in its place; a navigation from a click does not.
- A timed caption keeps real time: after `record speed 4` it shows a quarter as long. Use `auto` to keep 1x.

`highlight <loc> [duration]` rings the element (default `1s`); a recording waits that long at 1x.

`scroll <loc> [--over 600ms]` eases the element to the viewport centre, inner scroll panes included. `--over 0` jumps.

`zoom <loc> [scale] [--over 600ms]` scrolls the element to centre, then scales the page (1–4, default 2). Caption and cursor stay screen-sized. A zoom in progress eases back to 1 first. `zoom out` eases back to 1.

`scene <title> [cut|fade|dissolve|wipe|slide|card] [left|right|up|down] [--over 500ms]` arms an entrance; the title is the chapter. The next `goto` or `reload` plays it and cuts the load out of the video. A step that shows nothing (see Takes) leaves it armed, but outside `takes` a `setup <step>` acts as the step it holds; any other step plays it on this page, where wipe, slide and dissolve dip through black. The first scene fades up from black. Defaults: `fade`; `wipe`/`slide` go `left`. `card` holds the title, then fades in.

## Branded slides

`card` is plain white text on black. For a branded slide, add a dev-only route to your app that renders the slide, and `goto` it. The slide then gets the app's CSS, fonts, theme and providers.

- Read props from the query string. Set a ready marker after `document.fonts.ready`.
- Keep the route out of production builds.
- Put the steps in a part, and `include` it. Paths resolve from the including file.

```
# demo/parts/title.wd
scene {{title}} fade
goto http://localhost:3000/demo/title?{{query}}
wait-for "[data-slide-ready]"
caption {{say}} auto
```

```
include parts/title.wd title="Checkout v2" query="title=Checkout%20v2" say="Checkout, rebuilt."
```

`title` is plain text for the scene; `query` is URL-encoded. An edit to a slide does not change its take's cache key: use `--retake <scene>`.

## Options

- `--dry-run` — Skip `record` and speech to check a walkthrough in seconds.
- `--retake <take>` — Re-record a cached take: number, scene title, or `all`. Repeatable.
- `--retakes <n>` — Retries for a failed take (default `1`).
- `--plan` — Print per take whether it would be cached or recorded, then exit 0.
- `--frames <dir>` — PNG at each caption; with `--dry-run`, a contact sheet.
- `--narrate` — Speak captions while recording (`say` on macOS, else `espeak-ng`).
- `--tts <backend>` — Narrate with `say`, `espeak`, [`yappr`](https://github.com/alanrsoares/yappr), `elevenlabs` (each `:voice`), or a command with `{out}` and `{text}`.
- `--tts-refresh` — Remake cached speech.

## Checking before recording

- `--dry-run` skips `record` and speech; scenes, zooms and captions still play. Fix every `err` here first.
- `--frames <dir>` saves `<step>-<first words>.png` at each caption, zoom applied. With `--dry-run` it is a contact sheet of the video in seconds.

## Narration

`--narrate` (`say` on macOS, else `espeak-ng`) or `--tts <backend>` speaks each caption shown while recording. The step waits for the speech plus 0.25s at 1x, so voice and captions match. A timed or `auto` caption stays up at least as long as its speech.

- All speech is made before the browser starts, so a broken backend fails early.
- Cache: `~/.local/share/belt/webdriver/tts/`, by backend and text, most recent up to 64 MB; clips the run uses are never pruned. `--tts-refresh` remakes them for changes the key cannot see (yappr's engine, a server-side voice setting).
- A caption made later (`--repl`) is cut out of the video while its speech is made.
- Backends take `:voice`: `say:Samantha`, `yappr:af_sky`, `elevenlabs:<voice_id>`. Any other value is a command, run without a shell, with `{out}` for the WAV to write and `{text}` for the text (else text on stdin).
- `elevenlabs`: `POST $ELEVENLABS_URL/v1/text-to-speech/<voice_id>?output_format=pcm_24000` (default `https://api.elevenlabs.io`), `$ELEVENLABS_API_KEY` as `xi-api-key` when set (sent to `curl` on stdin), `$ELEVENLABS_MODEL` (default `eleven_multilingual_v2`). Any server with the same API works. 2 requests at once (`$ELEVENLABS_CONCURRENCY` for more); `429`/`5xx` retry with backoff, honouring `Retry-After`. One failed clip does not stop the others caching.
- `yappr` ([alanrsoares/yappr](https://github.com/alanrsoares/yappr)): a local alternative to ElevenLabs or any compatible service, with no API key needed. It is `elevenlabs` with `$ELEVENLABS_URL` defaulting to `http://localhost:8000`, voice `af_aoede` by default; `$YAPPR_URL` is no longer read. By default, requests stay on the machine. A remote `$ELEVENLABS_URL` receives the caption text, and `$ELEVENLABS_API_KEY` when set. Start it with `bun run serve` in yappr.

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
