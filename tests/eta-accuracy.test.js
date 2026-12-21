import test from "node:test";
import assert from "node:assert/strict";
import { EtaEstimator, classifyComplexity } from "../src/core/eta.js";

/**
 * Realistic mixed history spanning quick, standard, and complex tasks
 * to benchmark ETA accuracy across diverse workloads.
 */
function sampleHistory() {
  return [
    // Quick tasks (~18-26s)
    { agent: "Claude Code · Claude Sonnet 4.6", ms: 18_000, steps: 2, files: 1, avgToolMs: 1_200, complexityTier: "quick" },
    { agent: "Claude Code · Claude Sonnet 4.6", ms: 22_000, steps: 3, files: 1, avgToolMs: 1_400, complexityTier: "quick" },
    { agent: "Claude Code · Claude Sonnet 4.6", ms: 25_000, steps: 3, files: 1, avgToolMs: 1_500, complexityTier: "quick" },
    { agent: "Claude Code · Claude Sonnet 4.6", ms: 21_000, steps: 2, files: 1, avgToolMs: 1_300, complexityTier: "quick" },
    // Standard tasks (~75-110s)
    { agent: "Claude Code · Claude Opus 4.6", ms: 78_000, steps: 8, files: 2, avgToolMs: 2_800, complexityTier: "standard" },
    { agent: "Claude Code · Claude Opus 4.6", ms: 90_000, steps: 9, files: 3, avgToolMs: 3_000, complexityTier: "standard" },
    { agent: "Claude Code · Claude Opus 4.6", ms: 96_000, steps: 10, files: 2, avgToolMs: 3_100, complexityTier: "standard" },
    { agent: "Claude Code · Claude Opus 4.6", ms: 108_000, steps: 11, files: 3, avgToolMs: 3_300, complexityTier: "standard" },
    // Complex tasks (~220-310s)
    { agent: "Claude Code · Claude Opus 4.6", ms: 225_000, steps: 18, files: 6, avgToolMs: 4_500, complexityTier: "complex" },
    { agent: "Claude Code · Claude Opus 4.6", ms: 260_000, steps: 22, files: 7, avgToolMs: 4_900, complexityTier: "complex" },
    { agent: "Claude Code · Claude Opus 4.6", ms: 290_000, steps: 25, files: 8, avgToolMs: 5_100, complexityTier: "complex" },
    { agent: "Claude Code · Claude Opus 4.6", ms: 245_000, steps: 20, files: 5, avgToolMs: 4_700, complexityTier: "complex" },
    // Streaming web tasks (~28-40s at ~40 tok/s)
    { agent: "ChatGPT · GPT-5.2", ms: 28_000, steps: 0, files: 0, tokensPerSec: 42, complexityTier: "standard" },
    { agent: "ChatGPT · GPT-5.2", ms: 34_000, steps: 0, files: 0, tokensPerSec: 38, complexityTier: "standard" },
    { agent: "ChatGPT · GPT-5.2", ms: 38_000, steps: 0, files: 0, tokensPerSec: 40, complexityTier: "standard" },
  ];
}

test("Scenario 1 (Quick task): complexity stratification prevents slow refactor history from poisoning quick ETA", () => {
  const eta = new EtaEstimator({ historyProvider: sampleHistory });
  const start = 1_000_000;
  const session = {
    key: "claude-code:quick-1",
    agent: "Claude Code",
    state: "tool",
    updatedAt: start + 6_000,
    details: {
      prompt: "Quick typo fix in README",
      startedAt: start,
      steps: 2,
      files: 1,
      avgToolMs: 1_350,
    },
  };

  assert.equal(classifyComplexity(session).tier, "quick");
  const est = eta.estimate(session, start + 6_000);
  const trueRemaining = 16_000; // true total ~22s, elapsed 6s

  assert.ok(est.pointMs !== null);
  assert.ok(Math.abs(est.pointMs - trueRemaining) / trueRemaining < 0.35, `Expected ETA near ${trueRemaining}ms, got ${est.pointMs}ms`);
  // Progress MUST stay indeterminate because no step plan exists
  const prog = eta.progressInfo(session);
  assert.equal(prog.kind, "indeterminate");
  assert.equal(prog.value, null);
});

test("Scenario 2 (Multi-step planned task): dynamic recalculation converges accurately & narrows range", () => {
  const eta = new EtaEstimator({ historyProvider: sampleHistory });
  const start = 2_000_000;
  const trueStepDurs = [24_000, 28_000, 22_000, 26_000, 25_000]; // true total = 125_000 ms
  const trueTotal = trueStepDurs.reduce((a, b) => a + b, 0);

  let elapsed = 0;
  const completedDurs = [];
  const errorsAtSteps = [];
  let spreadAtStep1 = 0;
  let spreadAtStep3 = 0;

  for (let done = 1; done <= 4; done++) {
    elapsed += trueStepDurs[done - 1];
    completedDurs.push(trueStepDurs[done - 1]);
    const now = start + elapsed;
    const session = {
      key: "claude-code:plan-1",
      agent: "Claude Code",
      state: "tool",
      updatedAt: now,
      details: {
        prompt: "Refactor the ETA system and test across all scenarios",
        startedAt: start,
        steps: done * 3,
        files: done,
        avgToolMs: 2_600,
        stepDurationsMs: [...completedDurs],
        step: { index: done + 1, done, count: 5, name: `Step ${done + 1}`, startedAt: now },
      },
    };

    const prog = eta.progressInfo(session);
    assert.equal(prog.kind, "exact");
    assert.equal(prog.value, done / 5);
    assert.equal(prog.remainingSteps, 5 - done);

    const est = eta.estimate(session, now);
    const trueRem = trueTotal - elapsed;
    const relErr = Math.abs(est.pointMs - trueRem) / trueRem;
    errorsAtSteps.push({ done, relErr, est, trueRem });

    assert.ok(est.minMs <= est.pointMs && est.pointMs <= est.maxMs);
    if (done === 1) spreadAtStep1 = est.maxMs - est.minMs;
    if (done === 3) spreadAtStep3 = est.maxMs - est.minMs;
  }

  // By step 2 and step 3, central ETA error should be well under 20%
  assert.ok(errorsAtSteps[1].relErr < 0.2, `Step 2 relative error too high: ${(errorsAtSteps[1].relErr * 100).toFixed(1)}%`);
  assert.ok(errorsAtSteps[2].relErr < 0.2, `Step 3 relative error too high: ${(errorsAtSteps[2].relErr * 100).toFixed(1)}%`);
  // Uncertainty interval should tighten as more steps finish
  assert.ok(spreadAtStep3 < spreadAtStep1, `Expected spread to tighten (${spreadAtStep3} < ${spreadAtStep1})`);
});

test("Scenario 3 (Slow-tool heavy task): higher observed tool latency increases ETA coherently", () => {
  const etaFast = new EtaEstimator({ historyProvider: sampleHistory });
  const etaSlow = new EtaEstimator({ historyProvider: sampleHistory });
  const start = 3_000_000;
  const now = start + 20_000;

  const base = {
    agent: "Claude Code",
    state: "tool",
    updatedAt: now,
    details: { prompt: "Update the dashboard layout and run checks", startedAt: start, steps: 6, files: 2 },
  };

  const fastEst = etaFast.estimate({ ...base, key: "fast", details: { ...base.details, avgToolMs: 1_500 } }, now);
  const slowEst = etaSlow.estimate({ ...base, key: "slow", details: { ...base.details, avgToolMs: 11_000 } }, now);

  assert.ok(slowEst.pointMs > fastEst.pointMs * 1.4, `Expected slow-tool ETA (${slowEst.pointMs}) >> fast-tool ETA (${fastEst.pointMs})`);
  assert.equal(slowEst.showRange, true);
});

test("Scenario 4 (Errors & retries): tool failures adjust remaining time upward", () => {
  const etaClean = new EtaEstimator({ historyProvider: sampleHistory });
  const etaErr = new EtaEstimator({ historyProvider: sampleHistory });
  const start = 4_000_000;
  const now = start + 25_000;

  const clean = etaClean.estimate(
    { key: "c", agent: "Claude Code", state: "tool", updatedAt: now, details: { prompt: "Fix widget", startedAt: start, steps: 5, files: 2, avgToolMs: 3_000, errors: 0 } },
    now,
  );
  const withErrors = etaErr.estimate(
    { key: "e", agent: "Claude Code", state: "tool", updatedAt: now, details: { prompt: "Fix widget", startedAt: start, steps: 5, files: 2, avgToolMs: 3_000, errors: 3 } },
    now,
  );

  assert.ok(withErrors.pointMs > clean.pointMs * 1.25, `Expected error retries to raise ETA (${withErrors.pointMs} vs ${clean.pointMs})`);
  assert.match(withErrors.basis, /3 erreurs/);
});

test("Scenario 5 (Streaming generation velocity): slower tok/s extends ETA while keeping progress indeterminate", () => {
  const etaFast = new EtaEstimator({ historyProvider: sampleHistory });
  const etaSlow = new EtaEstimator({ historyProvider: sampleHistory });
  const start = 5_000_000;
  const now = start + 10_000;

  const fastSession = {
    key: "web:fast",
    agent: "ChatGPT",
    state: "streaming",
    updatedAt: now,
    details: { prompt: "Explain the architecture in detail", startedAt: start, tokensPerSec: 65, generatedChars: 2400 },
  };
  const slowSession = {
    key: "web:slow",
    agent: "ChatGPT",
    state: "streaming",
    updatedAt: now,
    details: { prompt: "Explain the architecture in detail", startedAt: start, tokensPerSec: 18, generatedChars: 700 },
  };

  const f = etaFast.estimate(fastSession, now);
  const s = etaSlow.estimate(slowSession, now);
  assert.ok(s.pointMs > f.pointMs * 1.4, `Expected slower streaming (${s.pointMs}) > faster streaming (${f.pointMs})`);
  assert.equal(etaFast.progressInfo(fastSession).kind, "indeterminate");
  assert.equal(etaSlow.progressInfo(slowSession).value, null);
});

test("Scenario 6 (Terminal native progress): exact percentage and tight accurate ETA", () => {
  const eta = new EtaEstimator({ historyProvider: () => [] });
  const start = 6_000_000;
  const now = start + 30_000;
  const session = {
    key: "terminal:1",
    agent: "Terminal",
    state: "tool",
    updatedAt: now,
    details: { startedAt: start, percent: 0.5 },
  };

  const prog = eta.progressInfo(session);
  assert.equal(prog.kind, "exact");
  assert.equal(prog.value, 0.5);

  const est = eta.estimate(session, now);
  assert.equal(est.confidence, "high");
  assert.ok(Math.abs(est.pointMs - 30_000) < 1_000);
  assert.equal(est.showRange, false);
});

test("Scenario 7 (Overrun task): exceeds median smoothly without hitting 0 or jumping incoherently", () => {
  const eta = new EtaEstimator({ historyProvider: sampleHistory });
  const start = 7_000_000;
  const points = [];
  for (let sec = 20; sec <= 180; sec += 20) {
    const now = start + sec * 1000;
    const est = eta.estimate(
      {
        key: "claude-code:overrun",
        agent: "Claude Code",
        state: "tool",
        updatedAt: now,
        details: { prompt: "Update module", startedAt: start, steps: Math.min(8, Math.floor(sec / 10)), files: 2, avgToolMs: 3_100 },
      },
      now,
    );
    assert.ok(est.pointMs > 0, `Overrun task should not prematurely report 0ms at ${sec}s`);
    assert.ok(est.minMs <= est.pointMs && est.pointMs <= est.maxMs);
    points.push(est);
  }
  // Overrun past standard p75 (~105s) should explicitly signal low confidence + uncertainty range
  const last = points[points.length - 1];
  assert.equal(last.confidence, "low");
  assert.equal(last.showRange, true);
});

test("Scenario 8 (Anti-jitter stability): alternating noisy tool latencies stay bounded with zero wild spikes", () => {
  const eta = new EtaEstimator({ historyProvider: sampleHistory });
  const start = 8_000_000;
  let prevPoint = null;

  for (let i = 1; i <= 18; i++) {
    const now = start + i * 5_000;
    const noisyToolMs = i % 2 === 0 ? 1_200 : 9_500;
    const est = eta.estimate(
      {
        key: "claude-code:jitter",
        agent: "Claude Code",
        state: "tool",
        updatedAt: now,
        details: {
          prompt: "Implement feature with mixed read and test steps",
          startedAt: start,
          steps: i,
          files: 2,
          avgToolMs: noisyToolMs,
        },
      },
      now,
    );
    assert.ok(est.minMs <= est.pointMs && est.pointMs <= est.maxMs);
    if (prevPoint !== null) {
      const swing = Math.abs(est.pointMs - prevPoint);
      const allowed = Math.max(25_000, prevPoint * 0.4);
      assert.ok(swing <= allowed, `Excessive ETA jitter at step ${i}: prev=${prevPoint}ms, next=${est.pointMs}ms (swing=${swing}ms)`);
    }
    prevPoint = est.pointMs;
  }
});
