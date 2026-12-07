+++
title = "belt"
description = "Dispatcher for every belt tool, plus a stdio MCP server and self-updater."
weight = 1

[extra]
icon = "icons/belt.svg"
install = "brew install alanrsoares/tap/belt"
example = "belt mcp · belt update --check"
+++

`belt` is the entry point that dispatches to sibling `belt-<tool>` binaries and
also serves them all as a stdio MCP server. It resolves each tool in its own
directory first, then `PATH`.

## Usage

```text
belt <tool> [args...]   run a belt tool
belt mcp                serve all tools as a stdio MCP server
belt update [--check]   self-upgrade belt and its installed tools
```

Available tools: `portkill`, `jwt`, `fanout`, `webdriver`, `pr`.

## Sample output

```text
$ belt update --check
» belt:      0.6.0 (up to date)
» fanout:    0.7.0 (up to date)
» jwt:       0.5.1 (up to date)
» portkill:  0.6.1 (up to date)
» pr:        0.1.1 (up to date)
» webdriver: 0.8.0 → 0.8.1 (update available)
```

## MCP server

`belt mcp` exposes every belt binary as an MCP tool
(`{ "args": ["..."] }`, no shell, `portkill` marked `destructiveHint: true`),
plus typed `browser_*` tools (`browser_open`, `browser_snapshot`,
`browser_find`, `browser_text`, `browser_click`, `browser_fill`,
`browser_press`, `browser_settle`, `browser_dialog`, `browser_url`) backed by
a kept-alive `webdriver --repl` session.

```sh
claude mcp add belt -- belt mcp
```

Typed `browser_*` tools always use the kept-alive REPL. Generic `webdriver`
calls do too, unless you set `BELT_MCP_ONESHOT=1` or lead the argument list
with a flag such as `--session <name>`, which runs that call one-shot.

See the [MCP browser automation guide](@/guides/mcp-browser-automation.md) for
a complete walkthrough.

## `belt update`

Self-upgrades the dispatcher and every `belt-*` binary it can find. It picks
the upgrade path from how belt was installed: Homebrew (`brew upgrade`),
cargo (`cargo install`), or a plain download-and-swap of the newest GitHub
release assets, verifying the `.sha256` sidecar when the release carries one.
Verification is best effort: it is skipped when there is no sidecar or when no
working SHA-256 tool is available.

| Flag      | Meaning                                                                  |
| :-------- | :----------------------------------------------------------------------- |
| `--check` | Report outdated tools without touching anything and exit `1` if outdated. |

Environment variables:

- `BELT_API_URL` overrides the release endpoint, like `install.sh`.
- `GITHUB_TOKEN` lifts anonymous API rate limits.
