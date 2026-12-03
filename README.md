<p align="center">
  <img src="assets/belt.svg" alt="belt — Rust developer toolbelt" width="760" />
</p>

# belt

Fast, single-purpose Rust binaries that automate day-to-day
developer workflows.

The repo is a **Cargo workspace**: a thin, shared `local-common` crate plus one
crate per tool. Tools are intentionally small, dependency-light, and replace
ad-hoc shell functions with something versioned, testable, and shareable.

## Install

Prebuilt binaries for macOS (arm64/x64), Linux (x64/arm64), and Windows (x64) ship with every
release. Each tool is versioned and released on its own (`webdriver-v0.4.0`); the installer fetches
the newest release of each tool, or pin one with `BELT_VERSION=webdriver-v0.4.0`:

### macOS & Linux (sh)

```sh
# everything into ~/.local/bin
curl -fsSL https://raw.githubusercontent.com/alanrsoares/belt/main/install.sh | sh

# or just the tools you want
curl -fsSL https://raw.githubusercontent.com/alanrsoares/belt/main/install.sh | sh -s -- webdriver jwt
```

### Windows (PowerShell)

```powershell
# everything into ~\.local\bin
irm https://raw.githubusercontent.com/alanrsoares/belt/main/install.ps1 | iex

# or just the tools you want
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/alanrsoares/belt/main/install.ps1))) webdriver jwt
```

`BELT_BIN_DIR` overrides the destination, `BELT_VERSION` pins a
tag, and `GITHUB_TOKEN` lifts the anonymous GitHub API rate limit.

From source instead:

```sh
cargo install --git https://github.com/alanrsoares/belt webdriver
just install-all   # from a clone
```

Not published to crates.io — most of the tool names are already taken there.

### Agent skills

`skills/` holds agent skills for the tools. Install one with:

```sh
npx skills add alanrsoares/belt -s webdriver
```

`crates/webdriver/tests/skill.rs` fails if the skill's verbs or flags drift
from `webdriver --help`.


## Layout

```
belt/
├── Cargo.toml              # workspace manifest (members, lint policy, shared deps)
├── Justfile                # dev, test, install, and release recipes
├── install.sh              # macOS & Linux prebuilt binary installer
├── install.ps1             # Windows PowerShell installer
├── crates/
│   ├── local-common/       # shared plumbing (paths, terminal, cli, json, base64, process)
│   └── <tool>/             # one crate per tool
├── skills/                 # agent skills for belt tools
├── bench/                  # webdriver benchmark fixtures and runner
├── assets/                 # README artwork
└── README.md
```

## Included Tools

| Tool | Purpose | Key Commands |
| :--- | :--- | :--- |
| **`portkill`** | Sub-millisecond port inspector and process killer | `portkill`<br>`portkill 3000 8080`<br>`portkill -f node` |
| **`jwt`** | Zero-dependency JWT inspector, claim extractor & claim humanizer | `jwt <TOKEN>`<br>`pbpaste \| jwt`<br>`jwt -c exp,sub <TOKEN>` |
| **`fanout`** | Concurrent quality gate & task matrix runner with topological DAG, Git change detection & live TUI | `fanout`<br>`fanout lint typecheck test --bail`<br>`fanout --since main`<br>`fanout check:full --dry-run`<br>`fanout --filter '@acme/*' --topological` |
| **`webdriver`** | Zero-dependency browser automation, persistent sessions & screenshot engine. Terse one-line-per-step output (`ok` / `warn` / `err`), `text=` and `role=` locators, buffered console errors, streaming `--repl` | `webdriver --session my-app http://localhost:3000 wait-for-hydration click 'role=button:Save' console`<br>`webdriver https://app.dev viewport 1440 900 screenshot out.png --full-page`<br>`webdriver --repl < script.wd`<br>`webdriver --list-sessions` |
| **`belt-pr`** (`belt pr`) | Terminal-friendly, visually compelling GitHub pull request overview & media uploader (infers PR from current git cwd by default) | `belt-pr`<br>`belt pr 142`<br>`belt-pr -c`<br>`belt-pr --checks --files`<br>`belt pr attach demo.png` |
| **`belt`** | Runs any belt tool by name and serves every tool as a stdio MCP server | `belt jwt <TOKEN>`<br>`belt mcp` |

`belt pr attach` needs Git ≥ 2.42 (`git worktree add --orphan`) and `gh`. It pushes media to a dedicated branch (default `pr-assets`) on the remote whose fetch and push URLs all point at the PR's repository. It reuses an existing branch only if it holds nothing but `pr-<n>-…` media, and refuses to overwrite a file with different bytes, then embeds it in the PR body. Images embed inline; video embeds as a link unless `--mp4-to-gif` (needs `ffmpeg`) turns it into a GIF. `-R` requires an explicit `TARGET`. Editing the body is read-modify-write and `gh` has no conditional edit, so a concurrent edit in that instant can be overwritten; use `--comment` to avoid touching the body.

### `belt` as an MCP server

`belt mcp` speaks MCP over stdio. It exposes:

- **Every belt tool** as an MCP tool taking `{ "args": ["..."] }` — runs the sibling binary without a shell and with stdin closed, returning stdout, stderr, and the exit code as text. `portkill` carries `destructiveHint: true`.
- **Typed `browser_*` tools** (`browser_open`, `browser_snapshot`, `browser_find`, `browser_text`, `browser_click`, `browser_fill`, `browser_press`, `browser_settle`, `browser_dialog`, `browser_url`) with named string parameters.
- **Persistent browser session**: both `browser_*` and eligible `webdriver` calls reuse a kept-alive `webdriver --repl` child so the browser stays open across MCP calls (set `BELT_MCP_ONESHOT=1` or pass leading flags like `--session` to force a one-shot process).

```sh
claude mcp add belt -- belt mcp
```

Install `belt` next to the tools it runs: it looks in its own directory
first, then `PATH`.

### Configuring `fanout`

`fanout` supports both JavaScript (`package.json`) and Rust (`Cargo.toml`)
workspaces. For Cargo workspaces, `check` runs `fmt-check`, `lint`, and `test`
(also supports `build`).

For JS workspaces, `fanout check` resolves its task list by convention: every root `package.json`
script named `lint`, `typecheck`, `fmt:check` or `format:check`, then the first test script it finds
(`test:unit`, `test` — or `test:all`, `test:full`, `test` for `check:full`), then
one task per workspace package that declares `check`, falling back to
`typecheck`. Scripts a repo does not declare are skipped, never run and failed.

A repo whose gate is a specific list says so in `fanout.json` at the workspace
root:

```json
{
  "targets": {
    "check:full": {
      "root": ["lint", "typecheck", "test:full", "db:check", "e2e:smoke"],
      "package": "check"
    }
  }
}
```

`root` runs in the order given; `package` names the per-package script. A target
with no entry keeps the conventions. `fanout <target> --dry-run` prints the
resolved list without running it — the quickest way to confirm a config.

Ready tasks start longest-first. Built-in heuristic scores: `test*` / `*:test*`
scores 3, `*dashboard*` / `*ui*` scores 2, `*:typecheck` scores 1, and
everything else scores 0. Give any other slow task an explicit `cost` so it
does not start behind short ones:

```json
{ "targets": { "check:full": { "root": ["…"], "cost": { "db:check": 5, "e2e:smoke": 5 } } } }
```

### `fanout` in CI

Off a TTY, or with `CI=true` / `CI=1`, `fanout` drops the live view and prints
plain lines that start at column 0, so GitHub Actions picks up the workflow
commands:

```
running test:full
failed test:full exit=1 duration=533.69s
::group::test:full
<last --tail lines, unprefixed>
::endgroup::
::error title=test%3Afull::failed in 533.69s (exit 1)
11 tasks: 10 passed, 1 failed (660.25s) — test:full
::error::11 tasks: 10 passed, 1 failed (660.25s) — test:full
```

A child's `::error::` / `::warning::` / `::notice::` lines pass through; its
`::group::` lines are dropped so the task's group stays open. `--compact` prints
the same blocks but says nothing until something fails. Colour does not pick
the mode: `NO_COLOR` on a terminal keeps the live view.

SIGINT (Ctrl-C), SIGTERM and SIGHUP stop the run cleanly: running tasks and
their child processes are killed, unstarted ones are reported as cancelled, and
`fanout` exits `130`. A second signal exits immediately.

## Conventions

* **Edition 2021, `unsafe_code = "forbid"`, `clippy::all = warn`** — enforced
  workspace-wide via `[workspace.lints]`; every crate opts in with
  `[lints] workspace = true`.
* **Zero external dependencies** (std only across crates). Builds and tests fully offline
  with instant compilation speed.
* **Per-tool homes are predictable**: `~/.config/belt/<tool>/` for
  config, `~/.local/share/belt/<tool>/` for data (XDG-style across tools).
* **`Cargo.lock` is committed** — this is a binary-producing workspace.

## Adding a new tool

1. `mkdir crates/<tool> && cd crates/<tool>`
2. Write a `Cargo.toml` inheriting common fields:
   ```toml
   [package]
   name = "<tool>"
   version.workspace = true
   edition.workspace = true
   authors.workspace = true
   license.workspace = true
   publish.workspace = true

   [[bin]]
   name = "<tool>"
   path = "src/main.rs"

   [dependencies]
   local-common = { path = "../local-common" }

   [lints]
   workspace = true
   ```
3. Add `"crates/<tool>"` to `members` and `default-members` in the root `Cargo.toml`.
4. Register the binary in `crates/belt/src/lib.rs` (`TOOLS`), `Justfile` (`install-all`), `install.sh`, and `install.ps1`. Add the crate to `release-please-config.json` and `.release-please-manifest.json` so it is versioned and released; `release.yml` finds the binary from the crate's manifest.
5. `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`

## Commits

Commits and PR titles are Conventional Commits with a **required scope**:
`type(scope): subject`, subject in the imperative, lowercase, 50 characters or fewer.
The scope is a crate (`belt`, `fanout`, `jwt`, `local-common`, `portkill`, `pr`,
`webdriver`) or an area (`bench`, `ci`, `deps`, `docs`, `install`, `justfile`,
`release`, `repo`, `skills`). `scripts/lint-commit.sh` holds the rules, and CI checks
the PR title and every commit. `just hooks` enables them as a `commit-msg` hook, plus a
`pre-commit` hook (`cargo fmt --check`) and a `pre-push` hook (`cargo clippy`).

## Releases

[release-please](https://github.com/googleapis/release-please) keeps one `chore(release)` PR open
on `main`. It bumps each changed crate on its own (a change to `local-common` bumps every crate that
depends on it), writes per-crate changelogs from the commit messages, and merging it tags
`<crate>-vX.Y.Z` and creates the GitHub release. `release.yml` then builds that crate's binary for
every platform and attaches `<binary>-<os>-<arch>.tar.gz`. Set a `RELEASE_PLEASE_TOKEN` secret (a
PAT) if CI should run on the release PR itself.

## Status

- ✅ Workspace scaffolding + CI-ready lint policy + `.gitignore`.
- ✅ `local-common` — per-tool path resolution and terminal-aware colour helpers. Test-covered.
- ✅ `portkill` — fast port inspector & process killer. Test-covered.
- ✅ `jwt` — zero-dependency JWT decoder & timestamp humanizer. Test-covered.
- ✅ `fanout` — concurrent quality gate & task matrix runner with interactive TUI. Test-covered.
- ✅ `webdriver` — zero-dependency browser automation, DSL runner & screenshot engine. Test-covered.
- ✅ `belt-pr` (`belt pr`) — Terminal-friendly GitHub pull request overview. Test-covered.
- ✅ `belt` — tool dispatcher and stdio MCP server. Test-covered.
