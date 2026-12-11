# Webdriver benchmark

Status: scripted replay (`arm-a.ts`) and agentic webdriver vs Claude in Chrome (`agent.ts`).

```sh
cargo build --release -p belt -p webdriver
bun bench/serve.ts            # fixtures on http://localhost:4173
bun bench/arm-a.ts            # in another shell; writes bench/results/arm-a.json
bun bench/arm-a.ts --include-slow   # also runs the dialog task (can block ~60 s)
```

* Token counts are **estimates** (characters / 4), not API counts.
* Pages are generated in `pages.ts`. Tasks are listed in `tasks.ts`.
* `results/` is git-ignored.

## Agentic bench: webdriver vs Claude in Chrome

```sh
cargo build --release -p belt -p webdriver
bun bench/serve.ts
bun bench/agent.ts --runs 5 --model sonnet   # arms A,B; add --arms A,B,C. Writes bench/results/agent.json
```

* Each run is one `claude -p` session. Token counts come from the API (`modelUsage`).
* Arm A: the `Bash` tool only, limited to `belt webdriver`, with `skills/webdriver/SKILL.md` in the system prompt.
* Arm C: `belt mcp` (`--mcp-config`), its tools only.
* Arm B: `--chrome`, with the Claude in Chrome tools only. Chrome must be open with the extension, and it must be allowed on `localhost:4173`.
  Runs drive your real Chrome, so do not use it during a run. Tabs that the runs open stay open.
* Both arms drop `ANTHROPIC_BASE_URL`, `HEADROOM_*`, user plugins and setting sources, because a proxy that compresses tool results would distort the counts.
* `t0-baseline` asks for no tool use. It shows the fixed cost of each arm: the system prompt and the tool schemas.
* `t6-dialog` runs only with `--include-slow`.
* Each run's `stream-json` transcript is saved in `bench/results/transcripts/`.
