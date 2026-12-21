+++
title = "fanout"
description = "Concurrent task & quality-gate runner with DAG, git diff filter, and TUI."
weight = 4

[extra]
icon = "icons/fanout.svg"
install = "brew install alanrsoares/tap/belt-fanout"
example = "belt fanout lint typecheck test --bail"
+++

`fanout` runs quality gates and task matrices concurrently, inspired by
Turborepo. It understands JS (`package.json`) and Rust (`Cargo.toml`)
workspaces, schedules longest tasks first, and emits GitHub Actions
annotations off a TTY or in CI.

## Usage

```text
belt-fanout [TARGETS...] [FLAGS] [OPTIONS] [-- <ARGS>...]
belt-fanout affected (--since <ref> | --filter <filter>) [--json]
```

Also available as `belt fanout`.

### Targets

| Target       | Meaning                                               |
| :----------- | :---------------------------------------------------- |
| `check`      | Run workspace quality gates (default).                |
| `check:full` | Run the full workspace quality gate set.              |
| `<script>…`  | Run one or more scripts across the workspace.         |
| `affected`   | Print the selected packages and exit (JS workspaces). |

### Examples

```sh
belt fanout lint typecheck test --bail
belt fanout --since main
belt fanout --filter '@belt/*' check
belt fanout affected --since HEAD~1 --json
```

## Sample output

```text
$ belt fanout lint typecheck test --since main
  ✓ @acme/shared:typecheck       0.8s
  ✓ @acme/api:lint               1.1s
  ✓ @acme/api:typecheck          1.9s
  ✓ @acme/web:lint               1.4s
  ✓ @acme/api:test               3.2s
  ✓ @acme/web:test               4.1s

  6 passed in 4.3s (saved 8.2s vs serial)
```

See the [CI quality gates guide](@/guides/ci-quality-gates.md) for GitHub
Actions setup and `fanout.json` tuning.

## Flags

| Flag                    | Meaning                                                           |
| :---------------------- | :---------------------------------------------------------------- |
| `--bail`                | Abort remaining tasks on first failure.                           |
| `--compact`             | CI report, but silent until a task fails.                         |
| `--force`               | Run every task, even ones the pass cache would skip.              |
| `--dry-run, --list`     | Print the resolved task list and exit.                            |
| `--topological, --deps` | Enforce topological package dependency order (`^build`).          |
| `--json`                | With `affected`: print a JSON array of `{name, dir}`.             |
| `--color`               | Force ANSI color output.                                          |
| `--no-color`            | Disable ANSI color output.                                        |
| `-h, --help`            | Print help.                                                       |
| `-V, --version`         | Print version.                                                    |

## Options

| Option              | Meaning                                                             |
| :------------------ | :------------------------------------------------------------------ |
| `-s, --since <ref>` | Run tasks only for packages changed since `<ref>`, plus dependents. |
| `--filter <filter>` | Scope to packages matching a Turborepo-style filter.                |
| `--timeout <ms>`    | Per-task timeout in milliseconds (default: 900000 = 15m).           |
| `--tail <n>`        | Lines of output to retain on failure (default: 40, 0 = unlimited).  |
| `-j, --jobs <n>`    | Concurrency ceiling (default: hardware threads, min 2).             |
| `-- <args>…`        | Forward trailing arguments directly to each task command.           |

## Config

Override conventions with `fanout.json` at the workspace root:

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

`"package": false` runs the root scripts alone, for a root script that already
covers the packages (`tsc -b` over project references). `dependsOn` orders the
target's tasks as turbo.json's does: a root task, `<script>` in the same
package, or `^<script>` in its dependencies. Use it when two tasks share
output, such as a build that empties the folder a typecheck emits into:

```json
{
  "targets": {
    "check": {
      "root": ["lint", "typecheck", "test", "check:lib"],
      "package": false,
      "dependsOn": { "check:lib": ["typecheck"] }
    }
  }
}
```

A `root` name that the root `package.json` does not declare is skipped, with a
warning on stderr. So one config can list gates that only some branches have.

Tasks schedule longest-first, with the critical path first. A task's cost is
in rough seconds. The first match sets it:

1. The target's `cost` in `fanout.json`.
2. The duration measured on earlier passing runs in this workspace, kept in
   `~/.local/share/belt/fanout/durations/` (`$XDG_DATA_HOME` wins).
3. The name heuristic: `test*` = 3, `*dashboard*`/`*ui*` = 2,
   `*:typecheck` = 1, default = 0.

Off a TTY or with
`CI=true`/`CI=1`, `fanout` emits GitHub Actions `::group::` and `::error::`
annotations. Signals (`SIGINT`/`SIGTERM`/`SIGHUP`) kill running children and
exit `130`.

## Pass cache

A run of `check`, `check:full` or a target with `"cache": true` skips a task that passed before with the same
inputs, and prints `cached <task>`. Each task keeps its 8 most recent passes,
so switching back to a branch still hits. The inputs are:

- The task's command and arguments.
- Every file git sees in the task's package and in the workspace packages it
  depends on, directly or not. A root task sees the whole workspace.
- Files at the workspace root, such as lockfiles and shared config.
- The environment variables that the top-level `env` of `fanout.json` lists,
  by name or `*` pattern. A listed name that is unset counts too.
- The files that the top-level `inputs` of `fanout.json` lists, for every
  package task. Each entry is a path from the workspace root. `*` matches any
  characters, `/` included, so `scripts/**` covers the whole folder. List what
  a package script reads outside its own dependencies.

```json
{
  "env": ["NODE_ENV", "VITE_*"],
  "inputs": ["scripts/**"],
  "targets": {
    "qa": { "root": ["lint", "test"], "package": "qa", "cache": true }
  }
}
```

With `env` or `inputs`, `targets` is optional. Set `"cache": true` only on a
target whose tasks write no files that you need: a skipped task restores none.
`"cache": false` turns the cache off for `check` or `check:full`. A run with
several targets uses the cache only when all of them do.

Tracked files count by their git index entry. Changed and untracked files count
by their content. A task still runs when a task that depends on it runs,
because a skipped task restores no output files.

The cache does not see gitignored files, files outside the workspace,
unlisted environment variables or tool versions that no root file pins. Use `--force`
when one of those changed.
Outside a git work tree, the cache is off.
