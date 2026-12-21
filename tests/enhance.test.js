import test from "node:test";
import assert from "node:assert/strict";
import { analyzePrompt, buildEnhancedPrompt, computePromptDiff } from "../src/core/enhance.js";

test("empty prompt returns empty diagnostic without errors", () => {
  const res = analyzePrompt("   ");
  assert.equal(res.empty, true);
  assert.equal(res.score, 0);
  assert.deepEqual(res.ambiguities, []);
  assert.deepEqual(res.questions, []);
});

test("vague short prompt flags ambiguities and produces clarifying questions", () => {
  const res = analyzePrompt("please fix the ui", { targetAgent: "claude-code", mode: "smart" });
  assert.equal(res.empty, false);
  assert.equal(res.isAlreadyClear, false);
  assert.ok(res.score < 70, `expected low score for vague prompt, got ${res.score}`);
  assert.ok(res.ambiguities.length >= 2);
  assert.ok(res.questions.length >= 2);
});

test("precise prompt activates fast-path with zero clarifying questions", () => {
  const precise =
    "In src/ui/chat-view.js, fix the @mention popover keyboard selection bug when ArrowUp wraps past index 0. Must keep zero new dependencies, preserve dark mode styling, and verify with node --test tests/chat-store.test.js.";
  const res = analyzePrompt(precise, { targetAgent: "codex", mode: "smart" });
  assert.equal(res.isAlreadyClear, true);
  assert.ok(res.score >= 82, `expected high score >= 82, got ${res.score}`);
  assert.equal(res.questions.length, 0);
});

test("Quick, Smart, and Expert modes produce distinct target-aware prompts", () => {
  const raw = "Hi! Could you please improve the sidebar search in settings.html?";
  const answers = {
    scope: "src/ui/workspace-shell.js",
    constraints: "No new dependencies",
    output: "Run vite build and list touched files",
  };

  const quick = buildEnhancedPrompt(raw, { mode: "quick", targetAgent: "claude-code", answers });
  const smart = buildEnhancedPrompt(raw, { mode: "smart", targetAgent: "codex", answers });
  const expert = buildEnhancedPrompt(raw, { mode: "expert", targetAgent: "gemini", answers });

  assert.match(quick.text, /#ctx src\/ui\/workspace-shell\.js/);
  assert.match(smart.text, /Scope: src\/ui\/workspace-shell\.js/);
  assert.match(smart.text, /Constraints: No new dependencies/);
  assert.match(expert.text, /\[Target agent: Gemini/);
  assert.match(expert.text, /## Verification & Deliverable/);
  assert.equal(expert.appliedAnswers.length, 3);
});

test("computePromptDiff accurately reports added, removed, and unchanged lines", () => {
  const diff = computePromptDiff("line 1\nold line\nline 3", "line 1\nnew line\nextra line\nline 3");
  assert.equal(diff.unchangedLines, 2);
  assert.equal(diff.removedLines, 1);
  assert.equal(diff.addedLines, 2);
  assert.ok(diff.lines.some((l) => l.type === "removed" && l.text === "old line"));
  assert.ok(diff.lines.some((l) => l.type === "added" && l.text === "extra line"));
});
