import { loadHistory } from "./history.js";

/**
 * Intelligent multi-factor ETA & truthful progress engine.
 *
 * Design guarantees:
 * 1. ZERO artificial percentages: `progressInfo()` returns a numeric percentage
 *    ONLY when backed by ground-truth data (explicit step plan, terminal %,
 *    or DONE state). Otherwise it explicitly returns `kind: "indeterminate"`.
 * 2. Multi-factor ETA: combines real execution metrics (elapsed time, task
 *    complexity, complexity-stratified history, per-tool latency, generation
 *    velocity, errors/retries, and remaining steps).
 * 3. Dynamic recalculation on every new action with bounded adaptive damping
 *    to eliminate erratic jumps and incoherent fluctuations.
 * 4. Honest uncertainty ranges (`minMs`..`maxMs`) whenever uncertainty is real.
 */

const MIN_CALIBRATION_MS = 4_000;
const MIN_HISTORY_SAMPLES = 3;
const MAX_HISTORY_SAMPLES = 50;
const HEAVY_TOOL_RE = /^(bash|powershell|run_command|exec_command|shell|local_shell|edit|multiedit|write|edit_file|multi_edit|write_file|apply_patch|agent|task|invoke_subagent)$/i;
const COMPLEX_PROMPT_RE = /\b(refactor|refonte|migrate|migration|architect|architecture|complete|complet|entire|entièrement|system|système|all\s+\w+|multi[- ]|orchestr|test\s+suite|end-to-end|e2e)\b/i;
const QUICK_PROMPT_RE = /\b(typo|rename|renomme|explain|explique|what\s+is|qu'est-ce|check|vérifie|quick|rapide|small|petit|fix\s+one)\b/i;

const DEFAULT_PRIORS_MS = {
  quick: { p25: 12_000, p50: 24_000, p75: 42_000, p90: 65_000, toolMs: 1_800 },
  standard: { p25: 45_000, p50: 85_000, p75: 145_000, p90: 230_000, toolMs: 3_200 },
  complex: { p25: 130_000, p50: 240_000, p75: 400_000, p90: 620_000, toolMs: 5_200 },
};

const TIER_SCALE = { quick: 0.4, standard: 1.0, complex: 2.35 };

function clamp(v, min, max) {
  return Math.max(min, Math.min(max, v));
}

function percentile(sorted, p) {
  if (!sorted.length) return null;
  const idx = clamp((sorted.length - 1) * p, 0, sorted.length - 1);
  const lo = Math.floor(idx);
  const hi = Math.ceil(idx);
  if (lo === hi) return sorted[lo];
  return sorted[lo] + (sorted[hi] - sorted[lo]) * (idx - lo);
}

/**
 * Classifies live task complexity from real execution signals.
 * @returns {{ tier: "quick" | "standard" | "complex", score: number }}
 */
export function classifyComplexity(session) {
  const d = session?.details ?? {};
  let score = 1.25;

  const prompt = String(d.prompt ?? "");
  const words = prompt.trim() ? prompt.trim().split(/\s+/).length : 0;
  if (words >= 35 || COMPLEX_PROMPT_RE.test(prompt)) score += 0.55;
  else if (words > 0 && words <= 10 && QUICK_PROMPT_RE.test(prompt)) score -= 0.45;

  const planCount = d.step?.count ?? (Array.isArray(d.stepsList) ? d.stepsList.length : 0);
  if (planCount >= 5) score += 0.75;
  else if (planCount >= 3) score += 0.25;
  else if (planCount > 0 && planCount <= 2) score -= 0.35;

  const files = d.files ?? (Array.isArray(d.modifiedFiles) ? d.modifiedFiles.length : 0);
  if (files >= 4) score += 0.65;
  else if (files >= 2) score += 0.25;

  const actions = d.steps ?? 0;
  if (actions >= 14) score += 0.55;
  else if (actions >= 7) score += 0.2;
  else if (actions > 0 && actions <= 2 && planCount === 0 && files <= 1) score -= 0.15;

  const tools = Array.isArray(d.tools) ? d.tools : [];
  if (tools.length) {
    const totalCalls = tools.reduce((s, t) => s + (t.count || 0), 0) || 1;
    const heavyCalls = tools.filter((t) => HEAVY_TOOL_RE.test(t.name)).reduce((s, t) => s + (t.count || 0), 0);
    if (heavyCalls / totalCalls >= 0.5 && totalCalls >= 3) score += 0.25;
  }

  if ((d.subagents ?? 0) > 0) score += 0.45;
  if ((d.errors ?? 0) >= 2) score += 0.3;

  score = Math.round(clamp(score, 0.5, 3.0) * 100) / 100;
  const tier = score < 1.15 ? "quick" : score < 2.0 ? "standard" : "complex";
  return { tier, score };
}

export class EtaEstimator {
  #byKey = new Map();
  #historyCache = { at: 0, entries: [] };
  #historyProvider;

  constructor({ historyProvider = loadHistory } = {}) {
    this.#historyProvider = historyProvider;
  }

  /**
   * Truthful progress information.
   * NEVER invents percentages when step count / native % is unknown.
   */
  progressInfo(session) {
    const d = session?.details ?? {};
    if (session?.state === "done") {
      return { value: 1, kind: "exact", label: "100%", completedSteps: d.step?.count ?? null, totalSteps: d.step?.count ?? null, remainingSteps: 0 };
    }
    if (typeof d.percent === "number") {
      const value = clamp(d.percent, 0, 1);
      return { value, kind: "exact", label: `${Math.round(value * 100)}%`, completedSteps: null, totalSteps: null, remainingSteps: null };
    }
    if (d.step && d.step.count >= 1) {
      const done = typeof d.step.done === "number" ? d.step.done : Math.max(0, (d.step.index ?? 1) - 1);
      const count = d.step.count;
      const value = clamp(done / count, 0, 0.99);
      return {
        value,
        kind: "exact",
        label: `${done}/${count} étapes`,
        completedSteps: done,
        totalSteps: count,
        remainingSteps: Math.max(0, count - done),
      };
    }
    if (d.progressKind === "exact" && typeof session.progress === "number") {
      const value = clamp(session.progress, 0, 0.99);
      return { value, kind: "exact", label: `${Math.round(value * 100)}%`, completedSteps: null, totalSteps: null, remainingSteps: null };
    }
    return {
      value: null,
      kind: "indeterminate",
      label: "Indéterminée",
      completedSteps: null,
      totalSteps: null,
      remainingSteps: null,
    };
  }

  /** Backward-compatible real progress accessor (0..1 or null if indeterminate). */
  progress(session) {
    return this.progressInfo(session).value;
  }

  /** Backward-compatible central ETA in ms (or null if unknown/calibrating). */
  remaining(session, now = Date.now()) {
    return this.estimate(session, now).pointMs;
  }

  /**
   * Computes a full, damped, jitter-resistant multi-factor ETA with explicit
   * uncertainty range (`minMs`..`maxMs`), confidence level, and explanation.
   */
  estimate(session, now = Date.now()) {
    const d = session?.details ?? {};
    const complexity = classifyComplexity(session);
    const elapsedMs = d.startedAt ? Math.max(0, now - d.startedAt) : 0;
    const progress = this.progressInfo(session);
    const errorCount = d.errors ?? 0;
    const errorFactor = 1 + Math.min(0.6, errorCount * 0.14);

    if (!session || session.state === "done" || session.state === "idle") {
      return {
        pointMs: session?.state === "done" ? 0 : null,
        minMs: session?.state === "done" ? 0 : null,
        maxMs: session?.state === "done" ? 0 : null,
        showRange: false,
        confidence: session?.state === "done" ? "high" : "unknown",
        basis: session?.state === "done" ? "Exécution terminée" : "En attente",
        complexity,
        factors: { elapsedMs, avgToolMs: d.avgToolMs ?? null, tokensPerSec: d.tokensPerSec ?? null, remainingSteps: 0, historySamples: 0, errorFactor },
      };
    }

    const turn = d.startedAt ?? 0;
    let entry = this.#byKey.get(session.key);
    if (!entry || entry.turn !== turn) {
      entry = {
        turn,
        fingerprint: "",
        estimatedAt: 0,
        finishAt: null,
        lowAt: null,
        highAt: null,
        confidence: "unknown",
        basis: "En calibration…",
        historySamples: 0,
        lastStepCount: progress.totalSteps ?? 0,
        lastErrors: errorCount,
      };
      this.#byKey.set(session.key, entry);
    }

    const fingerprint = [
      session.updatedAt ?? 0,
      session.state,
      d.steps ?? 0,
      errorCount,
      progress.completedSteps ?? "",
      progress.totalSteps ?? "",
      d.avgToolMs ?? "",
      d.tokensPerSec ?? "",
      d.generatedChars ?? "",
      d.percent ?? "",
      d.etaMs ?? "",
    ].join("|");

    const structuralShift =
      (progress.totalSteps ?? 0) !== entry.lastStepCount ||
      errorCount > entry.lastErrors;

    // Recalculate immediately on every new action/event, or every 3 s while ticking.
    if (entry.fingerprint !== fingerprint || now - entry.estimatedAt >= 3_000) {
      entry.fingerprint = fingerprint;
      entry.estimatedAt = now;
      entry.lastStepCount = progress.totalSteps ?? 0;
      entry.lastErrors = errorCount;

      const raw = this.#computeRaw(session, d, now, elapsedMs, complexity, progress, errorFactor);
      entry.confidence = raw.confidence;
      entry.basis = raw.basis;
      entry.historySamples = raw.historySamples;

      if (raw.pointMs === null) {
        entry.finishAt = null;
        entry.lowAt = null;
        entry.highAt = null;
      } else {
        const targetFinish = now + raw.pointMs;
        const targetLow = now + raw.minMs;
        const targetHigh = now + raw.maxMs;

        if (entry.finishAt === null) {
          entry.finishAt = targetFinish;
          entry.lowAt = targetLow;
          entry.highAt = targetHigh;
        } else {
          // If the previous projected finish already passed while the task is still
          // actively running, re-anchor from `now` so EMA never drags behind the present.
          const baseFinish = Math.max(entry.finishAt, now);
          const baseLow = Math.max(entry.lowAt, now);
          const baseHigh = Math.max(entry.highAt, baseFinish);

          // Adaptive EMA + bounded per-update delta prevents erratic oscillations
          const alpha = raw.confidence === "high" ? 0.45 : raw.confidence === "medium" ? 0.30 : 0.24;
          const prevRem = Math.max(5_000, baseFinish - now);
          const maxShift = structuralShift ? prevRem * 0.65 + 20_000 : prevRem * 0.25 + 12_000;

          const floorFinish = raw.pointMs > 0 ? now + Math.min(raw.pointMs, 4_000) : now;
          const delta = clamp((targetFinish - baseFinish) * alpha, -maxShift, maxShift);
          entry.finishAt = Math.max(floorFinish, baseFinish + delta);

          const lowDelta = clamp((targetLow - baseLow) * alpha, -maxShift, maxShift);
          const highDelta = clamp((targetHigh - baseHigh) * alpha, -maxShift, maxShift);
          entry.lowAt = Math.max(now, Math.min(entry.finishAt, baseLow + lowDelta));
          entry.highAt = Math.max(entry.finishAt, baseHigh + highDelta);
        }
      }
    }

    if (entry.finishAt === null) {
      return {
        pointMs: null,
        minMs: null,
        maxMs: null,
        showRange: false,
        confidence: entry.confidence,
        basis: entry.basis,
        complexity,
        factors: {
          elapsedMs,
          avgToolMs: d.avgToolMs ?? null,
          tokensPerSec: d.tokensPerSec ?? null,
          remainingSteps: progress.remainingSteps,
          historySamples: entry.historySamples,
          errorFactor,
        },
      };
    }

    const pointMs = Math.max(0, Math.round(entry.finishAt - now));
    const minMs = Math.max(0, Math.min(pointMs, Math.round(entry.lowAt - now)));
    const maxMs = Math.max(pointMs, Math.round(entry.highAt - now));
    const spreadRatio = minMs > 0 ? maxMs / minMs : maxMs > 15_000 ? 2 : 1;
    const showRange = entry.confidence !== "high" || (spreadRatio >= 1.38 && maxMs - minMs >= 10_000);

    return {
      pointMs,
      minMs,
      maxMs,
      showRange,
      confidence: entry.confidence,
      basis: entry.basis,
      complexity,
      factors: {
        elapsedMs,
        avgToolMs: d.avgToolMs ?? null,
        tokensPerSec: d.tokensPerSec ?? null,
        remainingSteps: progress.remainingSteps,
        historySamples: entry.historySamples,
        errorFactor,
      },
    };
  }

  #computeRaw(session, d, now, elapsedMs, complexity, progress, errorFactor) {
    // 0. Native command ETA (e.g. terminal command reporting its own remaining time)
    if (typeof d.etaMs === "number") {
      const rem = Math.max(0, d.etaMs - (now - (d.etaAt ?? now)));
      return {
        pointMs: rem,
        minMs: Math.round(rem * 0.88),
        maxMs: Math.round(rem * 1.15),
        confidence: "high",
        basis: "ETA natif de la commande",
        historySamples: 0,
      };
    }

    // 1. Exact terminal percentage with real observed pace
    if (typeof d.percent === "number") {
      if (d.percent < 0.04 || elapsedMs < 2_000) {
        return { pointMs: null, minMs: null, maxMs: null, confidence: "unknown", basis: "Mesure de la cadence…", historySamples: 0 };
      }
      const rem = (elapsedMs * (1 - d.percent)) / d.percent;
      const band = d.percent >= 0.25 ? 0.14 : 0.28;
      return {
        pointMs: rem,
        minMs: Math.round(rem * (1 - band)),
        maxMs: Math.round(rem * (1 + band)),
        confidence: d.percent >= 0.25 ? "high" : "medium",
        basis: `Cadence réelle (${Math.round(d.percent * 100)}%)`,
        historySamples: 0,
      };
    }

    if (!d.startedAt) {
      return { pointMs: null, minMs: null, maxMs: null, confidence: "unknown", basis: "Horodatage indisponible", historySamples: 0 };
    }

    const hist = this.#historyDistribution(session.agent, complexity.tier, now);
    const activeToolElapsed = d.activeTool?.startedAt ? Math.max(0, now - d.activeTool.startedAt) : 0;
    const recentToolDrift = this.#recentToolDrift(d);
    const latencyMultiplier = this.#toolLatencyMultiplier(d, hist.toolMs, activeToolElapsed);

    // 2. Real step plan (Claude TodoWrite / Antigravity update_steps)
    if (progress.kind === "exact" && progress.totalSteps >= 2 && progress.completedSteps >= 1) {
      const done = progress.completedSteps;
      const remaining = Math.max(0, progress.totalSteps - done);
      const stepDurs = Array.isArray(d.stepDurationsMs) ? d.stepDurationsMs.filter((x) => x > 0) : [];

      let activeStepSpent = d.step?.startedAt ? Math.max(0, now - d.step.startedAt) : 0;
      let perStepMs;
      let spread = 0.25;

      if (stepDurs.length >= 2) {
        const sorted = [...stepDurs].sort((a, b) => a - b);
        const med = percentile(sorted, 0.5);
        const mean = sorted.reduce((s, v) => s + v, 0) / sorted.length;
        perStepMs = med * 0.55 + mean * 0.45;
        const variance = sorted.reduce((s, v) => s + (v - mean) ** 2, 0) / sorted.length;
        const cv = mean > 0 ? Math.sqrt(variance) / mean : 0.25;
        spread = clamp(cv * 0.85, 0.14, 0.45);
      } else if (stepDurs.length === 1) {
        perStepMs = stepDurs[0];
        spread = 0.32;
      } else {
        const completedElapsed = Math.max(1_000, elapsedMs - Math.min(activeStepSpent, elapsedMs * 0.6));
        perStepMs = completedElapsed / done;
        spread = done >= 3 ? 0.20 : 0.34;
      }

      const adjustedPerStep = perStepMs * recentToolDrift * (1 + Math.min(0.35, (errorFactor - 1) * 0.6));
      // Credit time already invested in the currently active step (capped at 70% of 1 step)
      const activeCredit = Math.min(activeStepSpent, adjustedPerStep * 0.7);
      const rawRem = Math.max(
        activeToolElapsed ? Math.max(3_000, (d.avgToolMs ?? 2_500) - activeToolElapsed) : 3_000,
        adjustedPerStep * remaining - activeCredit,
      );

      // Slightly tighten uncertainty as more steps finish
      const maturity = clamp(done / progress.totalSteps, 0, 1);
      const effectiveSpread = clamp(spread * (1.15 - maturity * 0.4), 0.12, 0.45);
      const confidence = done >= 2 && maturity >= 0.35 && effectiveSpread <= 0.26 ? "high" : "medium";

      return {
        pointMs: rawRem,
        minMs: Math.round(rawRem * (1 - effectiveSpread)),
        maxMs: Math.round(rawRem * (1 + effectiveSpread * 1.15)),
        confidence,
        basis: `${done}/${progress.totalSteps} étapes terminées · cadence réelle${d.avgToolMs ? " + latence outils" : ""}`,
        historySamples: hist.samples,
      };
    }

    // Wait briefly before guessing on brand-new tasks without a step plan
    const hasActions = (d.steps ?? 0) >= 1 || (d.generatedChars ?? 0) > 40 || (d.tokensPerSec ?? 0) > 0;
    if (elapsedMs < MIN_CALIBRATION_MS && !hasActions && hist.samples < MIN_HISTORY_SAMPLES) {
      return {
        pointMs: null,
        minMs: null,
        maxMs: null,
        confidence: "unknown",
        basis: "Collecte des premières actions…",
        historySamples: hist.samples,
      };
    }

    // 3. Streaming generation velocity (Web AIs / long text generation without tool plan)
    if (session.state === "streaming" && (d.tokensPerSec || d.charsPerSec)) {
      const baselineTokPerSec = hist.tokensPerSec ?? 38;
      const speedRatio = clamp(baselineTokPerSec / Math.max(4, d.tokensPerSec ?? (d.charsPerSec / 4)), 0.5, 2.4);
      const targetTotal = hist.p50 * speedRatio * errorFactor;
      const rem = this.#survivalRemaining(elapsedMs, targetTotal, hist.p25 * speedRatio, hist.p75 * speedRatio, hist.p90 * speedRatio, 2_000);
      return {
        pointMs: rem.pointMs,
        minMs: rem.minMs,
        maxMs: rem.maxMs,
        confidence: hist.samples >= MIN_HISTORY_SAMPLES ? "medium" : "low",
        basis: `Vitesse de génération (${d.tokensPerSec ?? Math.round(d.charsPerSec / 4)} tok/s) + historique`,
        historySamples: hist.samples,
      };
    }

    // 4. Multi-factor complexity + history + tool latency + error survival model
    const scale = latencyMultiplier * errorFactor;
    const p25 = hist.p25 * scale;
    const p50 = hist.p50 * scale;
    const p75 = hist.p75 * scale;
    const p90 = hist.p90 * scale;

    // If we know total planned steps (even while still on step 1), refine the prior
    let targetP50 = p50;
    let targetP25 = p25;
    let targetP75 = p75;
    let targetP90 = p90;
    if (progress.kind === "exact" && progress.totalSteps >= 2 && progress.completedSteps === 0) {
      const stepPrior = Math.max(12_000, (d.avgToolMs ?? hist.toolMs) * 4) * progress.totalSteps;
      targetP50 = p50 * 0.55 + stepPrior * 0.45;
      targetP25 = targetP50 * 0.65;
      targetP75 = targetP50 * 1.45;
      targetP90 = targetP50 * 1.95;
    }

    // Minimum floor from any tool currently in flight
    const inFlightFloor = activeToolElapsed > 0
      ? Math.max(3_000, Math.round((d.avgToolMs ?? hist.toolMs) * 1.15 - activeToolElapsed))
      : 4_000;

    const rem = this.#survivalRemaining(elapsedMs, targetP50, targetP25, targetP75, targetP90, inFlightFloor);
    const hasSolidHistory = hist.samples >= MIN_HISTORY_SAMPLES;
    const overrun = elapsedMs > targetP75;
    const confidence = !hasSolidHistory || overrun ? "low" : (d.steps ?? 0) >= 3 ? "medium" : "low";

    const reasons = [];
    reasons.push(hasSolidHistory ? `historique ${complexity.tier} (${hist.samples} tâches)` : `modèle ${complexity.tier}`);
    if (d.avgToolMs) reasons.push(`latence outils`);
    if ((d.errors ?? 0) > 0) reasons.push(`${d.errors} erreur${d.errors > 1 ? "s" : ""}`);

    return {
      pointMs: rem.pointMs,
      minMs: rem.minMs,
      maxMs: rem.maxMs,
      confidence,
      basis: `Basé sur ${reasons.join(" + ")}`,
      historySamples: hist.samples,
    };
  }

  /**
   * Smooth conditional remaining time that degrades gracefully when a task
   * exceeds p50/p75 (never abruptly hits 0 and never snaps upward wildly).
   */
  #survivalRemaining(elapsedMs, p50, p25, p75, p90, floorMs) {
    let pointMs;
    let minMs;
    let maxMs;

    if (elapsedMs < p50 * 0.85) {
      pointMs = Math.max(floorMs, p50 - elapsedMs);
      minMs = Math.max(floorMs, Math.min(pointMs * 0.72, p25 - elapsedMs));
      maxMs = Math.max(pointMs * 1.25, p75 - elapsedMs);
    } else if (elapsedMs < p75) {
      // Smooth interpolation from p50 toward p75 tail
      const t = clamp((elapsedMs - p50 * 0.85) / Math.max(1, p75 - p50 * 0.85), 0, 1);
      const projectedTotal = p50 + (p75 - p50) * (0.35 + 0.65 * t);
      pointMs = Math.max(floorMs, projectedTotal - elapsedMs);
      minMs = Math.max(floorMs, pointMs * 0.55);
      maxMs = Math.max(pointMs * 1.45, p90 - elapsedMs);
    } else {
      // Overrun tail: remaining grows gently with uncertainty widened honestly
      const excess = elapsedMs - p75;
      const tailSpan = Math.max(20_000, p90 - p75);
      pointMs = Math.max(floorMs, tailSpan * 0.65 + Math.min(excess * 0.22, 120_000));
      minMs = Math.max(floorMs, pointMs * 0.45);
      maxMs = Math.round(pointMs * 1.85);
    }

    return {
      pointMs: Math.round(pointMs),
      minMs: Math.round(Math.min(minMs, pointMs)),
      maxMs: Math.round(Math.max(maxMs, pointMs)),
    };
  }

  #toolLatencyMultiplier(d, baselineToolMs, activeToolElapsed) {
    const observed = d.avgToolMs ?? (activeToolElapsed > baselineToolMs ? activeToolElapsed : null);
    if (!observed || !baselineToolMs) return 1;
    const ratio = observed / Math.max(500, baselineToolMs);
    return clamp(Math.pow(ratio, 0.52), 0.68, 2.35);
  }

  #recentToolDrift(d) {
    const hist = Array.isArray(d.actionHistory) ? d.actionHistory : [];
    if (hist.length < 4 || !d.avgToolMs) return 1;
    const recent = hist.slice(-3);
    const recentAvg = recent.reduce((s, a) => s + (a.durationMs ?? 0), 0) / recent.length;
    if (!recentAvg) return 1;
    return clamp(Math.pow(recentAvg / Math.max(400, d.avgToolMs), 0.35), 0.8, 1.45);
  }

  #historyDistribution(agent, tier, now) {
    if (now - this.#historyCache.at > 30_000) {
      let entries = [];
      try {
        entries = this.#historyProvider() ?? [];
      } catch {
        entries = [];
      }
      this.#historyCache = { at: now, entries: Array.isArray(entries) ? entries : [] };
    }

    const entries = this.#historyCache.entries;
    const sameAgent = entries.filter((e) => e && e.ms > 1_000 && String(e.agent ?? "").split(" · ")[0] === agent);
    const sameTier = sameAgent.filter((e) => (e.complexityTier ?? this.#legacyTier(e)) === tier).slice(0, MAX_HISTORY_SAMPLES);

    const prior = DEFAULT_PRIORS_MS[tier] ?? DEFAULT_PRIORS_MS.standard;

    const toStats = (list, scale = 1) => {
      const durs = list.map((e) => e.ms * scale).sort((a, b) => a - b);
      const toolLats = list.map((e) => e.avgToolMs).filter((x) => typeof x === "number" && x > 0).sort((a, b) => a - b);
      const speeds = list.map((e) => e.tokensPerSec).filter((x) => typeof x === "number" && x > 0).sort((a, b) => a - b);
      return {
        samples: list.length,
        p25: percentile(durs, 0.25),
        p50: percentile(durs, 0.5),
        p75: percentile(durs, 0.75),
        p90: percentile(durs, 0.9),
        toolMs: toolLats.length >= 2 ? percentile(toolLats, 0.5) : prior.toolMs,
        tokensPerSec: speeds.length >= 2 ? percentile(speeds, 0.5) : null,
      };
    };

    if (sameTier.length >= MIN_HISTORY_SAMPLES) {
      return toStats(sameTier, 1);
    }

    if (sameAgent.length >= MIN_HISTORY_SAMPLES) {
      // Blend agent's overall baseline scaled by complexity tier with tier prior
      const base = toStats(sameAgent.slice(0, MAX_HISTORY_SAMPLES), 1);
      const scale = TIER_SCALE[tier] ?? 1;
      const w = clamp(sameAgent.length / 10, 0.35, 0.75);
      return {
        samples: sameAgent.length,
        p25: base.p25 * scale * w + prior.p25 * (1 - w),
        p50: base.p50 * scale * w + prior.p50 * (1 - w),
        p75: base.p75 * scale * w + prior.p75 * (1 - w),
        p90: base.p90 * scale * w + prior.p90 * (1 - w),
        toolMs: base.toolMs,
        tokensPerSec: base.tokensPerSec,
      };
    }

    return {
      samples: sameTier.length,
      ...prior,
      tokensPerSec: null,
    };
  }

  #legacyTier(e) {
    if ((e.files ?? 0) >= 4 || (e.steps ?? 0) >= 14 || e.ms >= 240_000) return "complex";
    if ((e.files ?? 0) <= 1 && (e.steps ?? 0) <= 4 && e.ms <= 45_000) return "quick";
    return "standard";
  }
}
