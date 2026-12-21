import test from "node:test";
import assert from "node:assert/strict";
import { ClaudeCodeAdapter } from "../src/agents/claude-code.js";
import { AntigravityAdapter } from "../src/agents/antigravity.js";
import { CodexAdapter } from "../src/agents/codex.js";
import { WebAdapter } from "../src/agents/web.js";
import { formatEta } from "../src/core/format.js";

test("ClaudeCodeAdapter reports indeterminate progress without TodoWrite and exact progress with TodoWrite", () => {
  const adapter = new ClaudeCodeAdapter();
  const base = { session_id: "s1", cwd: "E:/Dev/Boofer" };

  const start = adapter.normalize({ ...base, hook_event_name: "UserPromptSubmit", prompt: "Fix bug in src/core/eta.js" });
  assert.equal(start.progress, null);
  assert.equal(start.details.progressKind, "indeterminate");

  const editStart = adapter.normalize({
    ...base,
    hook_event_name: "PreToolUse",
    tool_name: "Edit",
    tool_input: { file_path: "E:/Dev/Boofer/src/core/eta.js" },
  });
  assert.equal(editStart.progress, null);
  assert.equal(editStart.details.modifiedFiles.length, 1);
  assert.equal(editStart.details.modifiedFiles[0].name, "eta.js");
  assert.equal(editStart.details.activeTool.tool, "Edit");

  const editDone = adapter.normalize({ ...base, hook_event_name: "PostToolUse" });
  assert.equal(editDone.details.tools.length, 1);
  assert.equal(editDone.details.tools[0].name, "Edit");
  assert.equal(editDone.details.tools[0].count, 1);
  assert.equal(editDone.details.actionHistory.length, 1);

  // Now provide a real TodoWrite plan (1 completed, 1 in_progress, 2 pending => exact 25%)
  const plan = adapter.normalize({
    ...base,
    hook_event_name: "PreToolUse",
    tool_name: "TodoWrite",
    tool_input: {
      todos: [
        { content: "Audit ETA", status: "completed" },
        { content: "Implement ETA engine", status: "in_progress" },
        { content: "Update card UI", status: "pending" },
        { content: "Run accuracy tests", status: "pending" },
      ],
    },
  });
  assert.equal(plan.progress, 0.25);
  assert.equal(plan.details.progressKind, "exact");
  assert.equal(plan.details.stepsList.length, 4);
  assert.equal(plan.details.remainingSteps.length, 3);
});

test("AntigravityAdapter never fabricates progress and extracts real steps from update_steps", () => {
  const adapter = new AntigravityAdapter();

  const u1 = adapter.normalize({
    session_id: "agy-1",
    type: "USER_INPUT",
    content: "<USER_REQUEST>Improve execution card</USER_REQUEST>",
  });
  assert.equal(u1.progress, null);
  assert.equal(u1.details.progressKind, "indeterminate");

  const edit = adapter.normalize({
    session_id: "agy-1",
    type: "PLANNER_RESPONSE",
    output_tokens: 320,
    tool_calls: [{ name: "edit_file", args: { Path: "e:/Dev/Boofer/src/ui/bubble.js" } }],
  });
  assert.equal(edit.progress, null);
  assert.equal(edit.details.modifiedFiles.length, 1);
  assert.equal(edit.details.modifiedFiles[0].name, "bubble.js");

  const withPlan = adapter.normalize({
    session_id: "agy-1",
    type: "PLANNER_RESPONSE",
    tool_calls: [
      {
        name: "update_steps",
        args: {
          steps: [
            { title: "Audit", status: "done" },
            { title: "Build", status: "done" },
            { title: "Test", status: "in_progress" },
            { title: "Ship", status: "pending" },
          ],
        },
      },
    ],
  });
  assert.equal(withPlan.progress, 0.5);
  assert.equal(withPlan.details.progressKind, "exact");
  assert.equal(withPlan.details.remainingSteps.length, 2);
});

test("CodexAdapter and WebAdapter report indeterminate progress and real telemetry", () => {
  const codex = new CodexAdapter();
  codex.normalize({ session_id: "cx-1", kind: "start", project: "Boofer", model: "gpt-5-codex" });
  const toolEv = codex.normalize({
    session_id: "cx-1",
    kind: "tool",
    project: "Boofer",
    model: "gpt-5-codex",
    name: "apply_patch",
    input: "*** Update File: src/core/eta.js\n@@",
  });
  assert.equal(toolEv.progress, null);
  assert.equal(toolEv.details.modifiedFiles[0].name, "eta.js");

  const web = new WebAdapter({ id: "chatgpt", name: "ChatGPT", color: "#10A37F" });
  const w1 = web.normalize({ id: "w1", kind: "start", title: "Architecture", prompt: "Compare approaches" });
  assert.equal(w1.progress, null);
  const w2 = web.normalize({ id: "w1", kind: "progress", title: "Architecture", chars: 1200 });
  assert.equal(w2.progress, null);
  assert.equal(w2.details.progressKind, "indeterminate");
});

test("formatEta displays explicit range under uncertainty and point estimate when high confidence", () => {
  assert.equal(formatEta({ pointMs: null, confidence: "unknown" }), "En calibration…");
  assert.equal(formatEta({ pointMs: 3_000, confidence: "high", showRange: false }), "Bientôt terminé");
  assert.equal(
    formatEta({ pointMs: 75_000, minMs: 50_000, maxMs: 110_000, showRange: true, confidence: "medium" }),
    "50 s – 1 min 50",
  );
  assert.equal(
    formatEta({ pointMs: 45_000, minMs: 42_000, maxMs: 49_000, showRange: false, confidence: "high" }),
    "≈ 45 s",
  );
});
