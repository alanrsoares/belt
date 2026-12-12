+++
title = "Benchmarks: webdriver vs Claude in Chrome"
description = "Token use, turns and pass rate for the same seven browser tasks run through belt webdriver (CLI), belt mcp, and Claude in Chrome."
weight = 4
+++

We ran the same seven browser tasks in three setups and counted the tokens each
one used.

- **CLI:** the agent calls `belt webdriver` through Bash, with the
  [webdriver skill](@/tools/webdriver.md#agent-skills) loaded.
- **MCP:** the agent uses the `browser_*` tools from `belt mcp`. See the
  [MCP browser automation guide](@/guides/mcp-browser-automation.md).
- **Chrome:** the agent uses Claude in Chrome (`claude --chrome`).

Counts come from the API usage of each `claude -p` session: input, cache and
output tokens combined. Each figure is the median of 5 runs on Sonnet 5.5
(2026-12-10).

## Results

| Task                         |   CLI |   MCP | Chrome | Turns (CLI / MCP / Chrome) | Passed (CLI / MCP / Chrome) |
| :--------------------------- | ----: | ----: | -----: | :------------------------: | :-------------------------: |
| Read long article            | 21.0k | 12.6k |  48.8k |         2 / 3 / 4          |          5 / 0 / 5          |
| Log in, read title           | 42.5k | 28.7k | 117.3k |         4 / 10 / 8         |          5 / 5 / 5          |
| Extract 30-row table         | 32.4k | 11.0k |  47.3k |         3 / 3 / 4          |          5 / 5 / 5          |
| Fill select, checkbox, radio | 31.7k | 77.2k | 117.6k |         3 / 20 / 9         |          5 / 5 / 5          |
| Click link 250 300           | 20.8k | 16.2k | 137.6k |         2 / 5 / 12         |          5 / 5 / 5          |
| 3-page click-through         | 31.8k | 28.0k | 195.3k |         3 / 9 / 15         |          5 / 5 / 5          |
| Infinite scroll end          | 32.1k | 43.9k |  81.7k |         3 / 20 / 6         |          5 / 5 / 0          |
| **Total**                    | **212k** | **218k** | **746k** |                      |                             |

## What the numbers say

- Claude in Chrome used 3.5 times the tokens of the CLI, and failed every
  infinite-scroll run.
- The MCP arm failed the article task: its answer named paragraph 40, not the
  last paragraph.
- A session that does no browser work still costs tokens: 5.1k for MCP, 10.3k
  for the CLI (mostly the skill text) and 15.2k for Chrome. That is the fixed
  cost of the system prompt and tool schemas.

Why the arms differ:

- **CLI:** one `webdriver` command can chain many steps, so a task needs few
  turns. Each new command starts a new browser.
- **MCP:** cheapest on simple reads and clicks. It has no select, checkbox or
  scroll tools, so those tasks took about 20 turns.
- **Chrome:** one turn per action.

## How a run is scored

A run passes when its final `ANSWER:` line holds every expected value. The
table task needs both the row ID and the Qty sum. The Chrome figures come from
an earlier run that only checked that the expected text appeared somewhere in
the reply, so its pass counts are less strict.

Token counts come from the API (`modelUsage`), not from a character estimate.
Each run drops `ANTHROPIC_BASE_URL`, `HEADROOM_*`, user plugins and setting
sources, because a proxy that compresses tool results would distort the counts.

## Reproduce it

```sh
cargo build --release -p belt -p webdriver
bun bench/serve.ts                            # fixtures on http://localhost:4173
bun bench/agent.ts --runs 5 --model sonnet    # arms A,B; add --arms A,B,C
```

Arm A is the CLI, arm C is `belt mcp` and arm B is Claude in Chrome. Arm B
drives your real Chrome, so do not use it during a run. See
[`bench/README.md`](https://github.com/alanrsoares/belt/blob/main/bench/README.md)
for the details, including the scripted replay in `bench/arm-a.ts`.
