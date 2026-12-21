/**
 * Shared real-execution telemetry collector for JS agent adapters.
 * Captures modified files, tool usage + real latency, action history,
 * generation velocity, and real step plans — without fabricating percentages.
 */

export function createTurnTelemetry(startedAt = Date.now()) {
  return {
    startedAt,
    activeTool: null, // { tool, label, detail, file, startedAt }
    toolStats: {}, // toolName -> { count, totalMs, avgMs, maxMs, errors }
    actionHistory: [], // newest-last, capped at 24
    modifiedFiles: new Map(), // path -> { path, name, action, count, updatedAt }
    lastOutputTokens: 0,
    lastOutputAt: null,
    tokensPerSec: null,
    lastChars: 0,
    lastCharsAt: null,
    charsPerSec: null,
  };
}

export function beginToolAction(telemetry, { tool, label, detail = "", file = "", now = Date.now() }) {
  // Close any previous unclosed tool action first
  if (telemetry.activeTool) {
    finishToolAction(telemetry, { status: "done", now });
  }
  telemetry.activeTool = {
    tool: tool || "tool",
    label: label || "Working",
    detail: detail || "",
    file: file || "",
    startedAt: now,
    status: "running",
  };
}

export function finishToolAction(telemetry, { status = "done", errorLabel = "", now = Date.now() } = {}) {
  const active = telemetry.activeTool;
  if (!active) return null;
  const durationMs = Math.max(0, now - active.startedAt);
  const name = active.tool || "tool";
  const stat = telemetry.toolStats[name] ?? { count: 0, totalMs: 0, avgMs: 0, maxMs: 0, errors: 0 };
  stat.count += 1;
  stat.totalMs += durationMs;
  stat.avgMs = Math.round(stat.totalMs / stat.count);
  stat.maxMs = Math.max(stat.maxMs, durationMs);
  if (status === "error") stat.errors += 1;
  telemetry.toolStats[name] = stat;

  const entry = {
    tool: name,
    label: status === "error" && errorLabel ? errorLabel : active.label,
    detail: active.detail,
    file: active.file,
    startedAt: active.startedAt,
    durationMs,
    status,
  };
  telemetry.actionHistory.push(entry);
  if (telemetry.actionHistory.length > 24) telemetry.actionHistory.shift();
  telemetry.activeTool = null;
  return entry;
}

export function recordModifiedFile(telemetry, path, action = "edit", now = Date.now()) {
  if (!path) return;
  const clean = String(path).trim();
  if (!clean) return;
  const name = clean.split(/[\\/]/).filter(Boolean).pop() || clean;
  const existing = telemetry.modifiedFiles.get(clean);
  if (existing) {
    existing.count += 1;
    existing.updatedAt = now;
    if (action === "write" && existing.action !== "write") existing.action = "edit";
  } else {
    telemetry.modifiedFiles.set(clean, { path: clean, name, action, count: 1, updatedAt: now });
  }
}

export function recordOutputTokens(telemetry, totalOutputTokens, now = Date.now()) {
  if (typeof totalOutputTokens !== "number" || totalOutputTokens <= 0) return;
  if (telemetry.lastOutputAt && totalOutputTokens > telemetry.lastOutputTokens) {
    const dtSec = (now - telemetry.lastOutputAt) / 1000;
    if (dtSec >= 0.4) {
      const instant = (totalOutputTokens - telemetry.lastOutputTokens) / dtSec;
      telemetry.tokensPerSec = telemetry.tokensPerSec == null
        ? Math.round(instant * 10) / 10
        : Math.round((telemetry.tokensPerSec * 0.65 + instant * 0.35) * 10) / 10;
    }
  }
  telemetry.lastOutputTokens = totalOutputTokens;
  telemetry.lastOutputAt = now;
}

export function recordStreamChars(telemetry, totalChars, now = Date.now()) {
  if (typeof totalChars !== "number" || totalChars <= 0) return;
  if (telemetry.lastCharsAt && totalChars > telemetry.lastChars) {
    const dtSec = (now - telemetry.lastCharsAt) / 1000;
    if (dtSec >= 0.4) {
      const instant = (totalChars - telemetry.lastChars) / dtSec;
      telemetry.charsPerSec = telemetry.charsPerSec == null
        ? Math.round(instant)
        : Math.round(telemetry.charsPerSec * 0.65 + instant * 0.35);
      telemetry.tokensPerSec = Math.round((telemetry.charsPerSec / 4) * 10) / 10;
    }
  }
  telemetry.lastChars = totalChars;
  telemetry.lastCharsAt = now;
}

export function summarizeTelemetry(telemetry) {
  const toolEntries = Object.entries(telemetry.toolStats)
    .map(([name, s]) => ({ name, ...s }))
    .sort((a, b) => b.count - a.count || b.totalMs - a.totalMs);

  const totalToolCalls = toolEntries.reduce((sum, t) => sum + t.count, 0);
  const totalToolMs = toolEntries.reduce((sum, t) => sum + t.totalMs, 0);
  const avgToolMs = totalToolCalls ? Math.round(totalToolMs / totalToolCalls) : null;

  return {
    activeTool: telemetry.activeTool ? { ...telemetry.activeTool } : null,
    tools: toolEntries,
    avgToolMs,
    actionHistory: [...telemetry.actionHistory],
    modifiedFiles: [...telemetry.modifiedFiles.values()].sort((a, b) => b.updatedAt - a.updatedAt),
    tokensPerSec: telemetry.tokensPerSec,
    charsPerSec: telemetry.charsPerSec,
    generatedChars: telemetry.lastChars || 0,
  };
}
