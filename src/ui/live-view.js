import { renderExecutionCard } from "./execution-card.js";

/** Asks the ghost window for its sessions this often while the page is shown. */
const POLL_MS = 1500;
const APPS_MS = 5000;

const esc = (text) => String(text ?? "").replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);

/**
 * "Live" page of Boofer: open AI apps and intelligent, expandable execution cards
 * for every active session (real progress vs indeterminate, dynamic multi-factor ETA
 * with range, modified files, tool latencies, remaining steps, and context breakdown).
 */
export function createLiveView({ call, isTauri, emit, listen }) {
  const $ = (id) => document.getElementById(id);
  let sessions = null;
  let timers = [];
  const openKeys = new Set();

  if (isTauri) {
    listen("live-sessions", ({ payload }) => {
      sessions = payload;
      renderSessions();
    });
  }

  $("live-sessions")?.addEventListener(
    "toggle",
    (event) => {
      const key = event.target?.dataset?.execDetails;
      if (!key) return;
      if (event.target.open) openKeys.add(key);
      else openKeys.delete(key);
    },
    true,
  );

  $("live-sessions")?.addEventListener("click", (event) => {
    const btn = event.target.closest("[data-exec-focus]");
    if (!btn || !isTauri) return;
    const s = (sessions ?? []).find((x) => x.key === btn.dataset.execFocus);
    if (!s) return;
    const hwnd = String(s.key ?? "").match(/^web-[^:]+:w(\d+)$/)?.[1];
    if (hwnd) call("focus_window", { hwnd: Number(hwnd) }).catch(() => {});
    else if (s.project) call("focus_project", { project: s.project }).catch(() => {});
  });

  async function refreshApps() {
    const apps = (await call("running_apps").catch(() => [])) ?? [];
    $("live-apps").innerHTML = apps.length
      ? apps
          .map(
            (a) => `<span class="flex items-center gap-1.5 rounded-full bg-zinc-100 px-2.5 py-1 text-xs dark:bg-zinc-800">
            <span class="size-2 rounded-full bg-emerald-500"></span>
            <span class="font-semibold">${esc(a.name)}</span>
            <span class="tabular-nums text-zinc-500 dark:text-zinc-400">${a.memoryMb >= 1024 ? `${(a.memoryMb / 1024).toFixed(1)} GB` : `${a.memoryMb} MB`}</span>
          </span>`,
          )
          .join("")
      : `<span class="text-xs text-zinc-400">No AI app open (Claude Code, Antigravity, Codex, Cursor, VS Code…).</span>`;
  }

  function renderSessions() {
    const list = sessions ?? [];
    const working = list.filter((s) => !["idle", "done"].includes(s.state)).length;
    $("live-summary").textContent = list.length
      ? `${list.length} session${list.length > 1 ? "s" : ""} · ${working} active${working > 1 ? "s" : ""}`
      : "";
    if (sessions === null) {
      $("live-sessions").innerHTML = `<li class="py-4 text-center text-xs text-zinc-400"><span class="spinner"></span></li>`;
      return;
    }
    if (list.length === 0) {
      $("live-sessions").innerHTML = `<li class="py-5 text-center text-xs text-zinc-400">Aucun agent en cours d'exécution. Lance une tâche dans Claude Code, Antigravity ou Codex.</li>`;
      return;
    }
    $("live-sessions").innerHTML = list
      .map(
        (s) =>
          `<li class="py-2 list-none">${renderExecutionCard(s, {
            expanded: openKeys.has(s.key),
            canFocus: Boolean(isTauri && (s.project || String(s.key ?? "").startsWith("web-"))),
          })}</li>`,
      )
      .join("");
  }

  const DEV_SESSIONS = () => {
    const now = Date.now();
    return [
      {
        key: "claude-code:dev-1",
        agent: "Claude Code",
        color: "#D97757",
        project: "Boofer",
        state: "tool",
        label: "Editing src/core/eta.js — recalibrating tool latency weighting",
        actionDetail: "src/core/eta.js",
        model: "Claude Opus 4.6",
        prompt: "Refonte complète du système d'estimation ETA et de la carte de suivi d'exécution des agents IA dans Boofer",
        elapsedMs: 98_000,
        steps: 11,
        files: 3,
        errors: 0,
        avgToolMs: 2_650,
        tokensPerSec: 46.2,
        activeTool: { tool: "Edit", label: "Editing eta.js", startedAt: now - 1_800 },
        modifiedFiles: [
          { path: "src/core/eta.js", name: "eta.js", action: "edit", count: 2, updatedAt: now - 4_000 },
          { path: "src/ui/execution-card.js", name: "execution-card.js", action: "write", count: 1, updatedAt: now - 22_000 },
          { path: "src/agents/claude-code.js", name: "claude-code.js", action: "edit", count: 1, updatedAt: now - 45_000 },
        ],
        tools: [
          { name: "Read", count: 5, totalMs: 2_100, avgMs: 420, maxMs: 740, errors: 0 },
          { name: "Edit", count: 4, totalMs: 6_800, avgMs: 1_700, maxMs: 2_300, errors: 0 },
          { name: "Bash", count: 2, totalMs: 17_600, avgMs: 8_800, maxMs: 10_200, errors: 0 },
        ],
        actionHistory: [
          { tool: "Read", label: "Reading eta.js", durationMs: 410, status: "done" },
          { tool: "Edit", label: "Editing claude-code.js", durationMs: 1_900, status: "done" },
          { tool: "Bash", label: "Running: node --test tests/eta-accuracy.test.js", durationMs: 8_800, status: "done" },
        ],
        stepsList: [
          { title: "Audit existing ETA & adapters", status: "done" },
          { title: "Add real tool latency & file tracking", status: "done" },
          { title: "Implement multi-factor ETA engine", status: "in_progress" },
          { title: "Upgrade execution card & ghost bubble", status: "pending" },
          { title: "Verify ETA accuracy across task scenarios", status: "pending" },
        ],
        remainingSteps: ["Implement multi-factor ETA engine", "Upgrade execution card & ghost bubble", "Verify ETA accuracy across task scenarios"],
        progressInfo: { value: 0.4, kind: "exact", label: "2/5 étapes", completedSteps: 2, totalSteps: 5, remainingSteps: 3 },
        eta: {
          pointMs: 132_000,
          minMs: 104_000,
          maxMs: 168_000,
          showRange: true,
          confidence: "medium",
          basis: "2/5 étapes terminées · cadence réelle + latence outils",
          complexity: { tier: "complex", score: 2.35 },
        },
        context: { tokens: 312_000, window: 1_000_000 },
        disk: { chatBytes: 135_266_304, projectBytes: 799_014_912, chats: 3 },
        cost: { tokens: 1_240_000, pct: 0.018, label: "1.2M tokens · 2% of daily limit" },
        contextParts: [
          { key: "files", tokens: 118_000 },
          { key: "system", tokens: 64_000 },
          { key: "commands", tokens: 52_000 },
          { key: "replies", tokens: 41_000 },
          { key: "toolCalls", tokens: 21_000 },
          { key: "prompts", tokens: 9_000 },
          { key: "search", tokens: 7_000 },
        ],
      },
      {
        key: "codex:dev-2",
        agent: "Codex",
        color: "#10A37F",
        project: "Boofer",
        state: "tool",
        label: "Running: npm run build — checking bundle size and imports",
        actionDetail: "npm run build",
        model: "GPT-5-Codex",
        prompt: "Check build regressions after updating workspace styles",
        elapsedMs: 34_000,
        steps: 4,
        files: 1,
        errors: 0,
        avgToolMs: 5_400,
        activeTool: { tool: "exec_command", label: "Running: npm run build", startedAt: now - 4_100 },
        modifiedFiles: [{ path: "src/workspace.css", name: "workspace.css", action: "edit", count: 1, updatedAt: now - 15_000 }],
        tools: [
          { name: "apply_patch", count: 1, totalMs: 1_400, avgMs: 1_400, maxMs: 1_400, errors: 0 },
          { name: "exec_command", count: 2, totalMs: 14_800, avgMs: 7_400, maxMs: 8_900, errors: 0 },
        ],
        actionHistory: [
          { tool: "apply_patch", label: "Editing workspace.css", durationMs: 1_400, status: "done" },
          { tool: "exec_command", label: "Running: node --test", durationMs: 5_900, status: "done" },
        ],
        stepsList: [],
        remainingSteps: [],
        progressInfo: { value: null, kind: "indeterminate", label: "Indéterminée" },
        eta: {
          pointMs: 42_000,
          minMs: 25_000,
          maxMs: 68_000,
          showRange: true,
          confidence: "low",
          basis: "Basé sur modèle standard + latence outils",
          complexity: { tier: "standard", score: 1.5 },
        },
        context: null,
      },
    ];
  };

  return {
    start() {
      this.stop();
      renderSessions();
      refreshApps();
      const ask = () => (isTauri ? emit("live-request") : ((sessions = DEV_SESSIONS()), renderSessions()));
      ask();
      timers = [setInterval(ask, POLL_MS), setInterval(refreshApps, APPS_MS)];
    },
    stop() {
      timers.forEach(clearInterval);
      timers = [];
    },
  };
}
