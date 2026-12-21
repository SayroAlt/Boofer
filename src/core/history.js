/**
 * Finished tasks, kept in localStorage (shared by the ghost and settings windows,
 * which have the same origin). Stores execution telemetry (complexity tier, tool
 * count, average tool latency, errors) so the ETA engine learns from realistic
 * complexity-matched history.
 */
import { describeModel } from "./models.js";

const KEY = "booffer.history";
const MAX_ENTRIES = 250;

export function loadHistory() {
  try {
    const entries = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(entries) ? entries : [];
  } catch {
    return [];
  }
}

function inferHistoryComplexity(d, ms) {
  if (d.complexityTier) return d.complexityTier;
  const steps = d.steps ?? 0;
  const files = d.files ?? 0;
  const planCount = d.step?.count ?? 0;
  if (planCount >= 5 || files >= 4 || steps >= 14 || ms >= 240_000) return "complex";
  if (planCount <= 2 && files <= 1 && steps <= 4 && ms <= 45_000) return "quick";
  return "standard";
}

/** @param session a tracker session that just finished */
export function recordFinished(session) {
  const d = session.details ?? {};
  const ms = d.startedAt ? Math.max(0, Date.now() - d.startedAt) : 0;
  const entry = {
    at: Date.now(),
    project: session.project || "",
    agent: d.model ? `${session.agent} · ${describeModel(d.model).name}` : session.agent,
    color: session.color,
    prompt: d.prompt || "",
    ms,
    steps: d.steps ?? 0,
    files: d.files ?? 0,
    errors: d.errors ?? 0,
    avgToolMs: d.avgToolMs ?? null,
    tokensPerSec: d.tokensPerSec ?? null,
    complexityTier: inferHistoryComplexity(d, ms),
    tokens: d.cost?.tokens ?? 0,
    pct: d.cost?.pct ?? null,
  };
  try {
    localStorage.setItem(KEY, JSON.stringify([entry, ...loadHistory()].slice(0, MAX_ENTRIES)));
  } catch {
    // Storage unavailable or full: the history is a nice-to-have.
  }
}

export function clearHistory() {
  try {
    localStorage.removeItem(KEY);
  } catch {
    // nothing to clear
  }
}

export function todayStats(entries) {
  const midnight = new Date().setHours(0, 0, 0, 0);
  const today = entries.filter((e) => e.at >= midnight);
  return {
    tasks: today.length,
    ms: today.reduce((sum, e) => sum + e.ms, 0),
    files: today.reduce((sum, e) => sum + e.files, 0),
  };
}
