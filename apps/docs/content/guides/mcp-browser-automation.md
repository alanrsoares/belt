+++
title = "Browser automation via belt mcp"
description = "Give Claude Code or any MCP client a kept-alive browser session plus every belt tool."
weight = 2
+++

`belt mcp` turns the entire toolbelt into a zero-config stdio MCP server. It
exposes every `belt-*` binary (with `portkill` annotated `destructiveHint: true`)
and a set of typed `browser_*` tools backed by a kept-alive
`webdriver --repl` process.

## 1. Register the MCP server

```sh
claude mcp add belt -- belt mcp
```

For any other MCP-compatible client, point its stdio server config at:

```json
{
  "mcpServers": {
    "belt": {
      "command": "belt",
      "args": ["mcp"]
    }
  }
}
```

## 2. Drive a page with typed `browser_*` tools

Because the underlying Chrome session stays warm between calls, navigating,
inspecting the accessibility tree, and clicking elements takes milliseconds:

1. `browser_open` with `{ "url": "http://localhost:3000" }`
2. `browser_snapshot` to list interactive elements (`e1 button "Sign in"`, `e2 textbox "Email"`)
3. `browser_fill` with `{ "ref": "e2", "text": "dev@example.com" }`
4. `browser_click` with `{ "ref": "e1" }`
5. `browser_settle` to wait for network and DOM quiescence (requests open longer than 3 seconds are treated as long-polls and ignored, so if an action triggers a slow API call, wait explicitly for the expected page state or text before asserting)
6. `browser_text` or `browser_url` to assert the resulting state

## 3. Escape hatch to one-shot `webdriver`

Typed `browser_*` tools always reuse the kept-alive REPL. When you need a
persistent named profile (`--session`) or a one-shot screenshot/PDF run, call
the generic `webdriver` MCP tool with a leading flag — or set
`BELT_MCP_ONESHOT=1`:

```json
{
  "args": ["--session", "staging", "https://staging.example.com", "screenshot", "out.png"]
}
```
