+++
title = "CI quality gates with fanout"
description = "Run affected monorepo checks concurrently with GitHub Actions annotations and DAG ordering."
weight = 1
+++

`belt fanout` replaces slow serial CI scripts with a concurrent, dependency-aware
runner that understands both JS (`package.json`) and Rust (`Cargo.toml`)
workspaces.

## 1. Preview what will run

Before wiring CI, use `--dry-run` to inspect the resolved task graph and
affected packages:

```sh
belt fanout lint typecheck test --since origin/main --dry-run
```

To inspect just the affected package list (for dynamic matrices or scripts):

```sh
belt fanout affected --since origin/main --json
```

## 2. Add a GitHub Actions job

When `CI=true` (set automatically in GitHub Actions) or stdout is not a TTY,
`fanout` switches from its live TUI to collapsible `::group::` blocks and
`::error::` annotations. Add `--compact` to keep logs quiet unless a task fails.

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
      - name: Install belt-fanout
        run: curl -fsSL https://raw.githubusercontent.com/alanrsoares/belt/main/install.sh | sh -s -- belt fanout
      - name: Run affected checks
        run: ~/.local/bin/belt fanout lint typecheck test --since origin/${% raw %}{{ github.base_ref }}{% endraw %} --topological --bail --compact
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
