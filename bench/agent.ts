// Agentic bench: real `claude -p` sessions, real API token counts.
// Arm A: webdriver CLI through Bash, with the webdriver skill in the system prompt.
// Arm B: Claude in Chrome (`--chrome`), its MCP tools only.
// Arm C: `belt mcp` (typed `browser_*` tools on a kept `webdriver --repl`).
//
// Usage: bun bench/agent.ts [--arms A,B] [--tasks t1-article,t2-login] [--runs 5]
//                           [--model sonnet] [--base http://localhost:4173]
//                           [--include-slow] [--out bench/results/agent.json]
// Needs `bun bench/serve.ts` running, and for arm B Chrome open with the extension.
import { mkdirSync, mkdtempSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { type Task, tasks } from "./tasks";

const arg = (name: string, fallback: string): string => {
  const i = process.argv.indexOf(name);
  return i >= 0 && process.argv[i + 1] ? process.argv[i + 1]! : fallback;
};

const base = arg("--base", "http://localhost:4173");
const runs = Number(arg("--runs", "5"));
const model = arg("--model", "sonnet");
const arms = arg("--arms", "A,B").split(",");
const only = arg("--tasks", "");
const out = arg("--out", "bench/results/agent.json");
const includeSlow = process.argv.includes("--include-slow");
const maxTurns = arg("--max-turns", "25");
const timeoutMs = 300_000;

const root = resolve(import.meta.dir, "..");

// Put the repo build first on PATH as `belt` and `belt-webdriver`, as the skill names them.
const bin = mkdtempSync(join(tmpdir(), "belt-bench-bin-"));
symlinkSync(join(root, "target/release/belt"), join(bin, "belt"));
symlinkSync(join(root, "target/release/belt-webdriver"), join(bin, "belt-webdriver"));
console.log(Bun.spawnSync([join(bin, "belt"), "webdriver", "--version"]).stdout.toString().trim());

const mcpConfig = join(bin, "mcp.json");
writeFileSync(mcpConfig, JSON.stringify({ mcpServers: { belt: { command: join(bin, "belt"), args: ["mcp"] } } }));

const transcripts = join(dirname(out), "transcripts");
mkdirSync(transcripts, { recursive: true });

// One cwd for every run: the cwd is in the system prompt, so a new one per run
// would break the prompt cache before the appended skill text.
const cwd = mkdtempSync(join(tmpdir(), "belt-bench-cwd-"));

const skill =readFileSync(join(root, "skills/webdriver/SKILL.md"), "utf8").replace(/^---[\s\S]*?---\n/, "");

const baseline: Task = {
  id: "t0-baseline",
  name: "No browser work: fixed cost of the arm",
  prompt: () => "Do not use any tools. Reply with the word ok.",
  armA: () => [],
  expect: "ok",
};

const selected = [baseline, ...tasks]
  .filter((t) => !only || only.split(",").includes(t.id))
  .filter((t) => includeSlow || !t.slow);

const suffix = "\nEnd your reply with one line: `ANSWER: <the value>`.";

// Arm A's allow rule matches by prefix, so an env-var prefix (`PW=… belt …`) is blocked.
const armArgs = (arm: string): string[] =>
  arm === "A"
    ? [
        "--no-chrome", "--tools", "Bash",
        "--allowedTools", "Bash(belt webdriver:*)", "Bash(belt-webdriver:*)",
        "--append-system-prompt",
        `Use the webdriver CLI below for all browser work. Commands must start with \`belt webdriver\`: pass values inline, not through env vars.\n\n${skill}`,
      ]
    : arm === "C"
      ? ["--no-chrome", "--tools", "", "--mcp-config", mcpConfig, "--allowedTools", "mcp__belt__*"]
      : ["--chrome", "--tools", "", "--allowedTools", "mcp__claude-in-chrome__*"];

// Strip the proxy (it compresses tool results) and user plugins/hooks.
const env: Record<string, string | undefined> = { ...process.env, PATH: `${bin}:${process.env.PATH}` };
for (const k of Object.keys(env)) if (k.startsWith("HEADROOM_")) delete env[k];
delete env.ANTHROPIC_BASE_URL;
delete env.CLAUDE_CODE_PLUGIN_DIRS;

type Usage = {
  input_tokens?: number;
  cache_creation_input_tokens?: number;
  cache_read_input_tokens?: number;
  output_tokens?: number;
};

type Run = {
  task: string;
  arm: string;
  run: number;
  ok: boolean;
  /** False when the session gave no usage (crash, timeout): left out of medians. */
  measured: boolean;
  input: number;
  cacheWrite: number;
  cacheRead: number;
  output: number;
  total: number;
  costUsd: number;
  turns: number;
  ms: number;
  note: string;
};

const runOnce = async (task: Task, arm: string, n: number): Promise<Run> => {
  const proc = Bun.spawn(
    [
      "claude", "-p", task.prompt(base) + suffix,
      "--model", model, "--max-turns", maxTurns, "--output-format", "stream-json", "--verbose",
      "--setting-sources", "", "--strict-mcp-config",
      ...armArgs(arm),
    ],
    { cwd, env, stdin: "ignore", stdout: "pipe", stderr: "pipe" },
  );
  const timer = setTimeout(() => proc.kill(), timeoutMs);
  const [stdout, stderr] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text()]);
  await proc.exited;
  clearTimeout(timer);

  const blank: Run = {
    task: task.id, arm, run: n, ok: false, measured: false, input: 0, cacheWrite: 0, cacheRead: 0, output: 0,
    total: 0, costUsd: 0, turns: 0, ms: 0, note: "",
  };
  let res: {
    result?: string; usage?: Usage; total_cost_usd?: number; num_turns?: number;
    duration_ms?: number; subtype?: string; modelUsage?: Record<string, { inputTokens?: number; outputTokens?: number; cacheReadInputTokens?: number; cacheCreationInputTokens?: number }>;
  };
  writeFileSync(join(transcripts, `${task.id}-${arm}-${n}.jsonl`), stdout);
  try {
    // The last stream-json line is the `result` event.
    res = JSON.parse(stdout.trim().split("\n").at(-1) ?? "");
  } catch {
    return { ...blank, note: `no JSON (exit ${proc.exitCode}): ${(stderr || stdout).slice(0, 160)}` };
  }
  // modelUsage covers every model the session called; fall back to usage.
  const mu = Object.values(res.modelUsage ?? {});
  const sum = (f: (m: (typeof mu)[number]) => number | undefined): number => mu.reduce((s, m) => s + (f(m) ?? 0), 0);
  const u = res.usage ?? {};
  const input = mu.length ? sum((m) => m.inputTokens) : (u.input_tokens ?? 0);
  const cacheWrite = mu.length ? sum((m) => m.cacheCreationInputTokens) : (u.cache_creation_input_tokens ?? 0);
  const cacheRead = mu.length ? sum((m) => m.cacheReadInputTokens) : (u.cache_read_input_tokens ?? 0);
  const output = mu.length ? sum((m) => m.outputTokens) : (u.output_tokens ?? 0);
  const answer = res.result ?? "";
  // Check the final `ANSWER:` line only, so a marker elsewhere in the reply does not pass.
  const line = answer.match(/ANSWER:(.*)$/gm)?.at(-1) ?? "";
  const ok = (task.answer ?? [task.expect]).every((v) => line.includes(v));
  return {
    ...blank,
    ok,
    measured: res.usage !== undefined || mu.length > 0,
    input, cacheWrite, cacheRead, output,
    total: input + cacheWrite + cacheRead + output,
    costUsd: res.total_cost_usd ?? 0,
    turns: res.num_turns ?? 0,
    ms: res.duration_ms ?? 0,
    note: ok ? "" : `${res.subtype ?? ""}: ${answer.slice(-160).replace(/\n/g, " ")}`,
  };
};

const median = (xs: number[]): number => {
  const s = [...xs].sort((a, b) => a - b);
  return s.length ? s[Math.floor(s.length / 2)]! : 0;
};

const all: Run[] = [];
const save = (): void => {
  mkdirSync(dirname(out), { recursive: true });
  writeFileSync(out, `${JSON.stringify({ model, runsPerTask: runs, date: new Date().toISOString(), runs: all }, null, 2)}\n`);
};

// Arms alternate per run so drift (cache, load) hits both alike.
for (const task of selected) {
  for (let n = 0; n < runs; n++) {
    for (const arm of arms) {
      const r = await runOnce(task, arm, n);
      all.push(r);
      save();
      console.log(
        `${task.id.padEnd(12)} ${arm} #${n} ${r.ok ? "ok " : "NO "} total=${r.total} out=${r.output} turns=${r.turns} $${r.costUsd.toFixed(4)} ${Math.round(r.ms / 1000)}s ${r.note}`,
      );
    }
  }
}

console.log("\nmedians");
console.log("task".padEnd(12), "arm", "pass", "n=measured", "total".padStart(8), "uncached".padStart(9), "output".padStart(7), "turns", "cost $".padStart(8), "sec");
for (const task of selected) {
  for (const arm of arms) {
    const rs = all.filter((r) => r.task === task.id && r.arm === arm);
    const m = (f: (r: Run) => number): number => median(rs.filter((r) => r.measured).map(f));
    console.log(
      task.id.padEnd(12), arm.padEnd(3), `${rs.filter((r) => r.ok).length}/${rs.length}`.padEnd(4),
      `n=${rs.filter((r) => r.measured).length}`,
      String(m((r) => r.total)).padStart(8), String(m((r) => r.input + r.cacheWrite)).padStart(9),
      String(m((r) => r.output)).padStart(7), String(m((r) => r.turns)).padStart(5),
      m((r) => r.costUsd).toFixed(4).padStart(8), String(Math.round(m((r) => r.ms) / 1000)),
    );
  }
}
console.log(`wrote ${out}`);
