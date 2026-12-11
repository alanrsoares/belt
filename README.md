<p align="center">
  <img src="assets/belt.svg" alt="belt — Rust developer toolbelt" width="760" />
</p>

<h1 align="center">belt</h1>

<p align="center">
  <a href="https://alanrsoares.github.io/belt/">Docs</a> ·
  <a href="https://github.com/alanrsoares/belt/releases">Releases</a>
</p>

<p align="center">
  Fast, zero-dependency Rust binaries for day-to-day developer workflows.
</p>

## Tools

All tool binaries install as `belt-<tool>` to avoid `PATH` clashes, and `belt <tool>` dispatches to them.

| Tool | Binary | Purpose | Examples |
| :--- | :--- | :--- | :--- |
| <img src="assets/icons/belt.svg" width="20" height="20" valign="middle" alt="" /> [**`belt`**](crates/belt) | `belt` | Dispatcher for all belt tools + stdio MCP server | `belt jwt <TOKEN>` · `belt mcp` · `belt update` |
| <img src="assets/icons/portkill.svg" width="20" height="20" valign="middle" alt="" /> [**`portkill`**](crates/portkill) | `belt-portkill` | Sub-millisecond port inspector and process killer | `belt portkill` · `belt portkill 3000 8080` · `belt portkill -f node` |
| <img src="assets/icons/jwt.svg" width="20" height="20" valign="middle" alt="" /> [**`jwt`**](crates/jwt) | `belt-jwt` | JWT decoder, claim extractor, and timestamp humanizer | `pbpaste \| belt jwt` · `belt jwt -c exp,sub <TOKEN>` |
| <img src="assets/icons/fanout.svg" width="20" height="20" valign="middle" alt="" /> [**`fanout`**](crates/fanout) | `belt-fanout` | Concurrent task & quality-gate runner with DAG, git diff filter, and TUI | `belt fanout lint typecheck test --bail` · `belt fanout --since main` |
| <img src="assets/icons/webdriver.svg" width="20" height="20" valign="middle" alt="" /> [**`webdriver`**](crates/webdriver) | `belt-webdriver` | Browser automation, persistent sessions, screenshots, and `--repl` | `belt webdriver --session app http://localhost:3000 click 'role=button:Save'` |
| <img src="assets/icons/pr.svg" width="20" height="20" valign="middle" alt="" /> [**`pr`**](crates/pr) | `belt-pr` | Terminal GitHub PR overview and media uploader | `belt pr` · `belt pr 142 --checks --files` · `belt pr attach demo.png` |

## Install

Prebuilt binaries ship for macOS (`arm64`/`x64`), Linux (`x64`/`arm64`), and Windows (`x64`). Each tool is released independently (`webdriver-v0.4.0`).

**Homebrew (macOS & Linux)**

```sh
# trust the tap (required on Homebrew 7+) and install belt + all tools
brew trust alanrsoares/tap
brew install alanrsoares/tap/belt

# or a single tool
brew install alanrsoares/tap/belt-jwt
```

**macOS & Linux (shell installer)**

```sh
# install all tools into ~/.local/bin
curl -fsSL https://raw.githubusercontent.com/alanrsoares/belt/main/install.sh | sh

# or specific tools only (accepts crate or belt-* binary names)
curl -fsSL https://raw.githubusercontent.com/alanrsoares/belt/main/install.sh | sh -s -- belt webdriver jwt
```

**Windows (PowerShell)**

```powershell
# install all tools into ~\.local\bin
irm https://raw.githubusercontent.com/alanrsoares/belt/main/install.ps1 | iex

# or specific tools only (accepts crate or belt-* binary names)
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/alanrsoares/belt/main/install.ps1))) belt webdriver jwt
```

Env vars: `BELT_BIN_DIR` (install dir), `BELT_VERSION` (pin tag, e.g. `webdriver-v0.4.0`), `GITHUB_TOKEN` (avoid API rate limits).

**From source** (not published on crates.io — most names are taken):

```sh
cargo install --git https://github.com/alanrsoares/belt webdriver
just install-all   # from a local clone
```

**Agent skills**

```sh
npx skills add alanrsoares/belt -s webdriver
```

## Notes

### MCP server (`belt mcp`)

Exposes every belt binary (`{ "args": ["..."] }`, no shell, `portkill` marked `destructiveHint: true`) plus typed `browser_*` tools (`browser_open`, `browser_snapshot`, `browser_find`, `browser_text`, `browser_click`, `browser_fill`, `browser_press`, `browser_settle`, `browser_dialog`, `browser_url`) backed by a kept-alive `webdriver --repl` session. Typed `browser_*` tools always use the
REPL; `BELT_MCP_ONESHOT=1`, or leading a generic `webdriver` call with a flag
such as `--session <name>`, runs it one-shot.

```sh
claude mcp add belt -- belt mcp
```

`belt` resolves sibling binaries in its own directory first, then `PATH`.

### Token use: `webdriver` vs Claude in Chrome

We ran the same 7 browser tasks in three setups:

- **CLI:** the agent calls `belt webdriver` through Bash, with the webdriver skill loaded.
- **MCP:** the agent uses the `browser_*` tools of `belt mcp`.
- **Chrome:** the agent uses Claude in Chrome (`claude --chrome`).

The counts are API tokens from `claude -p`: input, cache and output combined. Each figure is the median of 5 runs on Sonnet 5.5 (2026-12-10).

| Task | CLI | MCP | Chrome | Turns (CLI / MCP / Chrome) | Passed (CLI / MCP / Chrome) |
| :--- | ---: | ---: | ---: | :---: | :---: |
| Read a long article | 21.0k | 12.6k | 48.8k | 2 / 3 / 4 | 5 / 0 / 5 |
| Log in, read the title | 42.5k | 28.7k | 117.3k | 4 / 10 / 8 | 5 / 5 / 5 |
| Extract a 30-row table | 32.4k | 11.0k | 47.3k | 3 / 3 / 4 | 5 / 5 / 5 |
| Fill select, checkbox, radio | 31.7k | 77.2k | 117.6k | 3 / 20 / 9 | 5 / 5 / 5 |
| Click link 250 of 300 | 20.8k | 16.2k | 137.6k | 2 / 5 / 12 | 5 / 5 / 5 |
| 3-page click-through | 31.8k | 28.0k | 195.3k | 3 / 9 / 15 | 5 / 5 / 5 |
| Infinite scroll to the end | 32.1k | 43.9k | 81.7k | 3 / 20 / 6 | 5 / 5 / 0 |
| **Total** | **212k** | **218k** | **746k** | | |

Claude in Chrome used 3.5 times the tokens of the CLI, and it failed every infinite-scroll run.
MCP failed every article run: its answer named paragraph 40, not the last paragraph.
For a session that does no browser work, the fixed cost is 5.1k tokens with MCP, 10.3k with the CLI (the skill text is most of the difference), and 15.2k with Chrome.

- **CLI:** one `webdriver` command can chain many steps, so it needs few turns. Each new command starts a new browser.
- **MCP:** this used the fewest tokens on simple reads and clicks. It has no tool for selects, checkboxes or scrolling, so those tasks took about 20 turns.
- **Chrome:** it takes one turn per action.

A run passes when its final `ANSWER:` line holds the expected values (the table task needs both the row ID and the Qty sum).
The Chrome figures come from an earlier run that checked only that the expected text appeared somewhere in the reply, so its pass counts are less strict.
To reproduce the run, see [`bench/README.md`](bench/README.md).

### `belt update`

Self-upgrades the dispatcher and every `belt-*` binary it can find. It picks
the upgrade path from how belt was installed: Homebrew (`brew upgrade`),
cargo (`cargo install`), or a plain download-and-swap of the newest GitHub
release assets, verifying the `.sha256` sidecar when the release carries one.
Verification is best effort: it is skipped when there is no sidecar or when no
working SHA-256 tool is available.
`--check` reports outdated tools without touching anything and exits `1` when
an update is available. `BELT_API_URL` overrides the release endpoint, like
`install.sh`; `GITHUB_TOKEN` lifts anonymous API rate limits.

### `belt pr attach`

Requires Git ≥ 2.42 (`git worktree add --orphan`) and `gh`. Uploads media to a dedicated branch (default `pr-assets`, refusing to touch branches with non-`pr-<n>-*` files or overwrite mismatched bytes) and embeds it in the PR body (use `--comment` to avoid concurrent body edits; `--mp4-to-gif` converts video via `ffmpeg`). `-R` requires an explicit `TARGET`.

### `fanout` config & CI

Supports JS (`package.json`) and Rust (`Cargo.toml`) workspaces. Run `fanout <target> --dry-run` to inspect resolved tasks. Override conventions with `fanout.json` at the workspace root:

```json
{
  "targets": {
    "check:full": {
      "root": ["lint", "typecheck", "test:full", "db:check"],
      "package": "check",
      "cost": { "db:check": 5 }
    }
  }
}
```

`"package": false` runs the root scripts alone, for a root script that already covers the packages (`tsc -b` over project references). `dependsOn` orders the target's tasks as turbo.json's does (a root task, `<script>` in the same package, or `^<script>` in its dependencies), for two tasks that share output:

```json
{ "targets": { "check": { "root": ["typecheck", "check:lib"], "package": false, "dependsOn": { "check:lib": ["typecheck"] } } } }
```

Tasks schedule longest-first (`test*` = 3, `*dashboard*`/`*ui*` = 2, `*:typecheck` = 1, default = 0; override via `cost`). Off a TTY or with `CI=true`/`CI=1`, `fanout` emits GitHub Actions `::group::` and `::error::` annotations (`--compact` prints failures only; `NO_COLOR` keeps the live TUI). Signals (`SIGINT`/`SIGTERM`/`SIGHUP`) kill running children and exit `130`.

## Development

```
belt/
├── apps/
│   └── docs/           # Zola docs site (GitHub Pages)
├── crates/
│   ├── local-common/   # shared paths, terminal, cli, json, base64, process
│   └── <tool>/         # one binary crate per tool
├── skills/             # agent skills (drift-tested against --help)
├── bench/              # webdriver benchmarks
├── assets/             # README artwork
├── install.{sh,ps1}    # prebuilt binary installers
└── Justfile            # dev, test, install, and release recipes
```

- **Standards**: Rust 2021, `unsafe_code = "forbid"`, `clippy::all` plus a curated strict set (no `unwrap`/`expect`/`panic` outside tests, checked numeric casts, `#[expect(…, reason)]` instead of `#[allow]`; see root `Cargo.toml`), zero external dependencies (std only), `Cargo.lock` committed.
- **Paths**: `~/.config/belt/<tool>/` for config, `~/.local/share/belt/<tool>/` for data.
- **Adding a tool**: create `crates/<tool>` (inheriting workspace fields + `[lints] workspace = true` and `local-common`), then register it in root `Cargo.toml`, `crates/belt/src/lib.rs` (`TOOLS`), `Justfile`, `install.{sh,ps1}`, `scripts/render-formula.sh`, `release-please-config.json`, and `.release-please-manifest.json`.
- **Checks**: `cargo test && just lint && cargo fmt --check`. `just lint` runs clippy, rustdoc, `cargo machete` and `actionlint`, all at `-D warnings`.
- **Commits**: Conventional Commits with required scope (`type(scope): subject`, imperative, lowercase, ≤50 chars). Valid scopes: crate names or `bench`, `ci`, `deps`, `docs`, `install`, `justfile`, `release`, `repo`, `skills`. Enable local hooks with `just hooks`.
- **Releases**: Automated per-crate via [release-please](https://github.com/googleapis/release-please) and `release.yml` (set `RELEASE_PLEASE_TOKEN` PAT to trigger CI on release PRs).
