+++
title = "CI quality gates with fanout"
description = "Run affected monorepo checks concurrently with GitHub Actions annotations and DAG ordering."
weight = 1
+++

`belt fanout` replaces slow serial CI scripts with a concurrent, dependency-aware
runner that understands both JS (`package.json`) and Rust (`Cargo.toml`)
workspaces.

## 1. Preview what will run

Before wiring CI, use `--dry-run` to inspect the resolved task graph.

In a JavaScript workspace (`package.json`):

```sh
belt fanout lint typecheck test --since origin/main --dry-run
```

To inspect just the affected JavaScript workspace packages (for dynamic matrices
or scripts):

```sh
belt fanout affected --since origin/main --json
```

In a pure Cargo workspace (`Cargo.toml` with no root `package.json`), use
Cargo's supported targets (`check`, `fmt-check`, `lint`, `test`, or `build`;
`typecheck` is not a Cargo target). `affected` applies only to JavaScript
workspaces, and `--since` does not scope Cargo tasks because Cargo runs the
workspace as one unit:

```sh
belt fanout check --dry-run
# or pick targets explicitly:
belt fanout fmt-check lint test --dry-run
```

## 2. Add a GitHub Actions job

When `CI=true` (set automatically in GitHub Actions) or stdout is not a TTY,
`fanout` switches from its live TUI to collapsible `::group::` blocks and
`::error::` annotations. Add `--compact` to keep logs quiet unless a task fails.

Note two workspace details when wiring `--since`:
- JavaScript workspaces must install dependencies first (using your package
  manager, e.g. `bun install --frozen-lockfile`, `pnpm install --frozen-lockfile`,
  or `npm ci`) so local tools like ESLint or TypeScript are available. Pure Rust
  workspaces can omit that step.
- `--since` scopes execution to affected workspace packages and skips
  root-level scripts. If your workspace defines root-only gates (e.g. root
  `lint` or `typecheck`), run them in an unscoped step or omit `--since`.

```yaml
name: Quality gates

on: [pull_request]

jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0
      # JS workspaces only (replace with your package manager; omit for pure Rust repos)
      - name: Install dependencies
        run: bun install --frozen-lockfile
      - name: Install belt-fanout
        run: curl -fsSL https://raw.githubusercontent.com/alanrsoares/belt/main/install.sh | sh -s -- belt fanout
      # Optional: if lint/typecheck/test also live at the workspace root, run unscoped root gates
      - name: Run root gates
        run: ~/.local/bin/belt fanout lint typecheck --bail --compact
      - name: Run affected package checks
        run: ~/.local/bin/belt fanout lint typecheck test --since origin/${% raw %}{{ github.base_ref }}{% endraw %} --topological --bail --compact
```

For a pure Cargo workspace, omit the dependency-install step and `--since`, and
run:

```yaml
      - name: Run Cargo quality gates
        run: ~/.local/bin/belt fanout check --bail --compact
```

## 3. Tune scheduling with `fanout.json`

`fanout` schedules heavier tasks first so long tests don't become a tail
bottleneck. Override default weights or define composite targets at the
workspace root:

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

Then run `belt fanout check:full --bail` locally and in CI.
