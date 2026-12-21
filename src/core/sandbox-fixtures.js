import { getProvider } from "./providers.js";

/**
 * Isolated browser-preview sandbox fixtures.
 * STRICT RULE: ONLY loaded when `!isTauri` (plain `npm run dev` browser preview).
 * Production Tauri builds NEVER seed or display fake data from this module.
 */

export function createSandboxSessions() {
  const now = Date.now();
  return [
    {
      key: "claude-code:demo-1",
      agent: "Claude Code",
      color: "#D97757",
      project: "Boofer",
      state: "tool",
      label: "Editing src/core/eta.js — recalibrating multi-factor ETA & uncertainty bands",
      actionDetail: "src/core/eta.js",
      model: "Claude Opus 4.6",
      prompt: "Upgrade agent execution monitoring card and multi-factor ETA estimator",
      elapsedMs: 112_000,
      steps: 11,
      files: 3,
      errors: 0,
      avgToolMs: 2_850,
      tokensPerSec: 44.5,
      activeTool: { tool: "Edit", label: "Editing eta.js", startedAt: now - 2_200 },
      modifiedFiles: [
        { path: "src/core/eta.js", name: "eta.js", action: "edit", count: 2, updatedAt: now - 5_000 },
        { path: "src/ui/bubble.js", name: "bubble.js", action: "edit", count: 1, updatedAt: now - 19_000 },
        { path: "src/ui/execution-card.js", name: "execution-card.js", action: "write", count: 1, updatedAt: now - 42_000 },
      ],
      tools: [
        { name: "Read", count: 5, totalMs: 2_300, avgMs: 460, maxMs: 790, errors: 0 },
        { name: "Edit", count: 4, totalMs: 7_200, avgMs: 1_800, maxMs: 2_400, errors: 0 },
        { name: "Bash", count: 2, totalMs: 19_000, avgMs: 9_500, maxMs: 11_100, errors: 0 },
      ],
      actionHistory: [
        { tool: "Read", label: "Reading bubble.js", durationMs: 480, status: "done" },
        { tool: "Edit", label: "Writing execution-card.js", durationMs: 2_100, status: "done" },
        { tool: "Bash", label: "Running: node --test tests/*.test.js", durationMs: 9_500, status: "done" },
      ],
      stepsList: [
        { title: "Audit existing monitoring & ETA", status: "done" },
        { title: "Track real tool latency & modified files", status: "done" },
        { title: "Rebuild multi-factor ETA with ranges", status: "in_progress" },
        { title: "Verify accuracy across task types", status: "pending" },
      ],
      remainingSteps: ["Rebuild multi-factor ETA with ranges", "Verify accuracy across task types"],
      progressInfo: { value: 0.5, kind: "exact", label: "2/4 étapes", completedSteps: 2, totalSteps: 4, remainingSteps: 2 },
      eta: {
        pointMs: 94_000,
        minMs: 74_000,
        maxMs: 118_000,
        showRange: true,
        confidence: "medium",
        basis: "2/4 étapes terminées · cadence réelle + latence outils",
        complexity: { tier: "complex", score: 2.2 },
      },
      context: { tokens: 286_000, window: 1_000_000 },
    },
    {
      key: "codex:demo-2",
      agent: "Codex",
      color: "#10B981",
      project: "Boofer",
      state: "attention",
      label: "Waiting approval: git diff --stat",
      actionDetail: "git diff --stat",
      model: "GPT-5-Codex",
      prompt: "Verify orchestrator state transitions and edge cases",
      elapsedMs: 42_000,
      steps: 5,
      files: 2,
      errors: 0,
      avgToolMs: 3_400,
      modifiedFiles: [
        { path: "tests/orchestra-model.test.js", name: "orchestra-model.test.js", action: "edit", count: 1, updatedAt: now - 12_000 },
      ],
      tools: [
        { name: "apply_patch", count: 2, totalMs: 3_000, avgMs: 1_500, maxMs: 1_800, errors: 0 },
        { name: "exec_command", count: 3, totalMs: 14_000, avgMs: 4_667, maxMs: 6_200, errors: 0 },
      ],
      actionHistory: [
        { tool: "apply_patch", label: "Editing orchestra-model.test.js", durationMs: 1_500, status: "done" },
      ],
      stepsList: [],
      remainingSteps: [],
      progressInfo: { value: null, kind: "indeterminate", label: "Indéterminée" },
      eta: {
        pointMs: 48_000,
        minMs: 28_000,
        maxMs: 78_000,
        showRange: true,
        confidence: "low",
        basis: "Basé sur modèle standard + latence outils",
        complexity: { tier: "standard", score: 1.55 },
      },
      context: null,
    },
    {
      key: "antigravity:demo-3",
      agent: "Antigravity",
      color: "#8B5CF6",
      project: "Boofer",
      state: "streaming",
      label: "Refining Workspace dark theme tokens & execution cards",
      actionDetail: "src/workspace.css",
      model: "Gemini 3.1 Pro",
      prompt: "Implement Boofer Enhance, Orchestra and Multi-AI Workspace",
      elapsedMs: 68_000,
      steps: 8,
      files: 4,
      errors: 0,
      avgToolMs: 2_100,
      tokensPerSec: 52.4,
      modifiedFiles: [
        { path: "src/workspace.css", name: "workspace.css", action: "edit", count: 2, updatedAt: now - 8_000 },
      ],
      tools: [
        { name: "edit_file", count: 5, totalMs: 9_100, avgMs: 1_820, maxMs: 2_600, errors: 0 },
        { name: "run_command", count: 2, totalMs: 6_800, avgMs: 3_400, maxMs: 4_100, errors: 0 },
      ],
      actionHistory: [
        { tool: "edit_file", label: "Editing workspace.css", durationMs: 1_900, status: "done" },
      ],
      stepsList: [],
      remainingSteps: [],
      progressInfo: { value: null, kind: "indeterminate", label: "Indéterminée" },
      eta: {
        pointMs: 56_000,
        minMs: 35_000,
        maxMs: 92_000,
        showRange: true,
        confidence: "low",
        basis: "Vitesse de génération (52.4 tok/s) + historique",
        complexity: { tier: "complex", score: 2.1 },
      },
      context: null,
    },
  ];
}

export function createSandboxConversations() {
  const now = Date.now();
  return [
    {
      id: "sandbox-group-boofer",
      title: "Boofer Next Architecture Sync",
      type: "group",
      project: "Boofer",
      participants: [
        { providerId: "claude-code", model: "Claude Opus 4.6" },
        { providerId: "codex", model: "GPT-5-Codex" },
        { providerId: "gemini", model: "Gemini 2.5 Pro" },
      ],
      createdAt: now - 35 * 60_000,
      updatedAt: now - 2 * 60_000,
      messages: [
        {
          id: "sb-m1",
          role: "user",
          providerId: null,
          model: "",
          content: "@Claude @Gemini align on the IPC event names for streaming multi-AI responses, and @Codex verify edge cases.",
          status: "done",
          actions: [],
          attachments: [],
          mentions: ["claude-code", "gemini", "codex"],
          timestamp: now - 12 * 60_000,
        },
        {
          id: "sb-m2",
          role: "assistant",
          providerId: "claude-code",
          model: "Claude Opus 4.6",
          replyToAgentId: null,
          content:
            "Proposed Rust/Tauri event stream for the contract:\n- `chat:chunk` `{ threadId, messageId, agentId, delta }`\n- `chat:status` `{ threadId, messageId, state, actionLabel }`\n- `chat:approval` `{ threadId, approvalId, agentId, command, risk }`\n\nAll events remain scoped by `threadId` so concurrent group threads stay isolated.",
          status: "done",
          actions: [
            { label: "Read src-tauri/src/lib.rs", state: "done" },
            { label: "Drafted IPC schema", state: "done" },
          ],
          attachments: [
            { type: "file", name: "docs/boofer-next-contract.md", path: "docs/boofer-next-contract.md", summary: "Draft IPC schema (sandbox preview)" },
          ],
          mentions: [],
          timestamp: now - 10 * 60_000,
        },
        {
          id: "sb-m3",
          role: "assistant",
          providerId: "gemini",
          model: "Gemini 2.5 Pro",
          replyToAgentId: "claude-code",
          content:
            "Looks clean @Claude. One addition for the UI stream: include `replyToAgentId` on `chat:chunk` so Boofer can render explicit handoff headers when one agent responds directly to another.",
          status: "done",
          actions: [{ label: "Checked Multi-AI message card props", state: "done" }],
          attachments: [],
          mentions: ["claude-code"],
          timestamp: now - 8 * 60_000,
        },
        {
          id: "sb-m4",
          role: "assistant",
          providerId: "codex",
          model: "GPT-5-Codex",
          replyToAgentId: "claude-code",
          content:
            "Before finalizing, I want to run the existing frontend test suite against the updated message store schema to confirm zero regressions.",
          status: "waiting_approval",
          actions: [{ label: "Awaiting user approval", state: "waiting" }],
          attachments: [],
          approval: {
            id: "sb-appr-1",
            action: "Run frontend test suite",
            command: "node --test tests/*.test.js",
            risk: "low",
            status: "pending",
          },
          mentions: [],
          timestamp: now - 2 * 60_000,
        },
      ],
    },
    {
      id: "sandbox-direct-claude",
      title: "Refine Boofer Enhance diagnostics",
      type: "direct",
      project: "Boofer",
      participants: [{ providerId: "claude-code", model: "Claude Sonnet 4.6" }],
      createdAt: now - 3 * 3600_000,
      updatedAt: now - 45 * 60_000,
      messages: [
        {
          id: "sb-d1",
          role: "user",
          providerId: null,
          model: "",
          content: "Make sure Boofer Enhance never slows down users when their prompt is already specific.",
          status: "done",
          actions: [],
          attachments: [],
          mentions: [],
          timestamp: now - 47 * 60_000,
        },
        {
          id: "sb-d2",
          role: "assistant",
          providerId: "claude-code",
          model: "Claude Sonnet 4.6",
          content:
            "Agreed. When the diagnostic score is >= 82 and no high/medium ambiguities exist, Enhance shows a single green 'Ready to send' badge and skips clarification questions completely.",
          status: "done",
          actions: [{ label: "Reviewed enhance heuristics", state: "done" }],
          attachments: [],
          mentions: [],
          timestamp: now - 45 * 60_000,
        },
      ],
    },
  ];
}

export function createSandboxMissions() {
  const now = Date.now();
  return [
    {
      id: "sb-mission-contract",
      title: "Publish Boofer Next IPC contract",
      project: "Boofer",
      objective: "Define Tauri commands and streaming events for Enhance, Orchestra, and Multi-AI Chat.",
      strategy: "sequential",
      status: "completed",
      dependsOn: [],
      participants: [
        { providerId: "claude-code", model: "Claude Opus 4.6", role: "Lead Architect", status: "done", progress: 100, currentStep: "Contract verified", linkedSessionKey: "" },
      ],
      messages: [
        { id: "om1", from: "claude-code", to: "all", kind: "handoff", text: "Published baseline command map and event envelopes.", timestamp: now - 40 * 60_000 },
      ],
      filesModified: [
        { path: "docs/boofer-next-contract.md", status: "A", agentId: "claude-code", summary: "Initial IPC contract specification" },
      ],
      approvals: [],
      result: "IPC contract specification ready for frontend wiring.",
      error: "",
      createdAt: now - 90 * 60_000,
      updatedAt: now - 40 * 60_000,
    },
    {
      id: "sb-mission-ui",
      title: "Build Boofer Workspace & Orchestra UI",
      project: "Boofer",
      objective: "Deliver dark purple desktop Workspace, Boofer Enhance, Multi-AI Chat with @mentions, and Orchestra DAG control center.",
      strategy: "lead-specialists",
      status: "running",
      dependsOn: ["sb-mission-contract"],
      participants: [
        { providerId: "antigravity", model: "Gemini 3.1 Pro", role: "Frontend Engineer", status: "working", progress: 74, currentStep: "Wiring Orchestra visual graph", linkedSessionKey: "antigravity:demo-3" },
        { providerId: "claude-code", model: "Claude Opus 4.6", role: "Backend Engineer", status: "communicating", progress: 60, currentStep: "Reviewing bridge capabilities", linkedSessionKey: "claude-code:demo-1" },
        { providerId: "codex", model: "GPT-5-Codex", role: "QA & Verification", status: "waiting", progress: 35, currentStep: "Waiting approval to run tests", linkedSessionKey: "codex:demo-2" },
      ],
      messages: [
        { id: "om2", from: "antigravity", to: "claude-code", kind: "discussion", text: "Workspace shell and Enhance view are wired to verified Tauri commands only. Ready for contract hookup.", timestamp: now - 15 * 60_000 },
        { id: "om3", from: "claude-code", to: "antigravity", kind: "review", text: "Confirmed zero unverified invoke calls. Keeping capability flags cleanly gated.", timestamp: now - 11 * 60_000 },
        { id: "om4", from: "codex", to: "all", kind: "handoff", text: "Prepared unit tests for Enhance diffing, DAG cycle detection, and @mention routing.", timestamp: now - 4 * 60_000 },
      ],
      filesModified: [
        { path: "src/core/enhance.js", status: "A", agentId: "antigravity", summary: "Prompt diagnostic, clarifications, and diff engine" },
        { path: "src/core/orchestra-model.js", status: "A", agentId: "antigravity", summary: "DAG mission graph & approval state machine" },
        { path: "src/ui/workspace-shell.js", status: "A", agentId: "antigravity", summary: "Centralized multi-AI workspace shell" },
      ],
      approvals: [
        {
          id: "sb-orch-appr-1",
          agentId: "codex",
          action: "Execute frontend verification suite",
          command: "npm run build && node --test tests/*.test.js",
          risk: "low",
          status: "pending",
          requestedAt: now - 3 * 60_000,
        },
      ],
      result: "",
      error: "",
      createdAt: now - 35 * 60_000,
      updatedAt: now - 3 * 60_000,
    },
    {
      id: "sb-mission-qa",
      title: "Final E2E integration & release check",
      project: "Boofer",
      objective: "Merge feat/boofer-core and feat/boofer-ui after validation and verify full Tauri desktop flow.",
      strategy: "review-refine",
      status: "queued",
      dependsOn: ["sb-mission-ui"],
      participants: [
        { providerId: "codex", model: "GPT-5-Codex", role: "QA & Verification", status: "idle", progress: 0, currentStep: "Blocked by UI mission", linkedSessionKey: "" },
        { providerId: "gemini", model: "Gemini 2.5 Pro", role: "Code Reviewer", status: "idle", progress: 0, currentStep: "Blocked by UI mission", linkedSessionKey: "" },
      ],
      messages: [],
      filesModified: [],
      approvals: [],
      result: "",
      error: "",
      createdAt: now - 30 * 60_000,
      updatedAt: now - 30 * 60_000,
    },
  ];
}

/**
 * Browser-only streaming simulation for previewing live Multi-AI responses.
 * Returns a cancel controller `{ supported: true, cancel() }`.
 */
export function simulateMultiAiStream({ targets, prompt, onChunk, onDone }) {
  let cancelled = false;
  const timers = [];

  targets.forEach((providerId, index) => {
    const provider = getProvider(providerId);
    const replyTo = index > 0 ? targets[index - 1] : null;
    const responseText =
      index === 0
        ? `[Sandbox Preview · ${provider.name}] Received: "${prompt.slice(0, 96)}${prompt.length > 96 ? "…" : ""}".\n\nI can inspect the relevant files, propose a targeted implementation plan, and keep changes aligned with the Boofer integration contract.`
        : `[Sandbox Preview · ${provider.name}] Building on ${getProvider(replyTo).shortName}'s point: I will validate edge cases, check responsive states, and flag any missing backend commands before shipping.`;

    const tokens = responseText.split(/(\s+)/);
    let cursor = 0;
    const startDelay = 350 + index * 950;

    const startTimer = setTimeout(() => {
      if (cancelled) return;
      const tick = setInterval(() => {
        if (cancelled) {
          clearInterval(tick);
          return;
        }
        const slice = tokens.slice(cursor, cursor + 4).join("");
        cursor += 4;
        if (slice) onChunk?.(providerId, slice, { replyToAgentId: replyTo });
        if (cursor >= tokens.length) {
          clearInterval(tick);
          onDone?.(providerId, {
            replyToAgentId: replyTo,
            actions: [{ label: `Analyzed request (${provider.shortName})`, state: "done" }],
          });
        }
      }, 45);
      timers.push(tick);
    }, startDelay);

    timers.push(startTimer);
  });

  return {
    supported: true,
    sandbox: true,
    cancel() {
      cancelled = true;
      timers.forEach((t) => {
        clearTimeout(t);
        clearInterval(t);
      });
    },
  };
}
