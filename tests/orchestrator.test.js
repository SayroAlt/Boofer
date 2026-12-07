import test from "node:test";
import assert from "node:assert/strict";
import { readMissions, blockedBy, transition, removeMission, missionPrompt, summarize } from "../src/core/orchestrator.js";

const mission = (id, dependsOn = "") => ({ id, title: `Mission ${id}`, prompt: "Implement and verify", project: "Boofer", agent: "Codex", dependsOn, status: "queued" });
test("dependencies prevent premature work and unlock after completion", () => {
  let missions = [mission("a"), mission("b", "a")];
  assert.equal(blockedBy(missions[1], missions), "Mission a");
  assert.throws(() => transition(missions, "b", "running"), /dependency/);
  assert.throws(() => transition(missions, "b", "done"), /dependency/);
  missions = transition(missions, "a", "running");
  missions = transition(missions, "a", "done");
  assert.equal(blockedBy(missions[1], missions), null);
  missions = transition(missions, "b", "running");
  assert.throws(() => transition(missions, "a", "queued"), /dependent/);
  assert.equal(missions[1].status, "running");
});
test("deletion preserves dependencies, missing prerequisites stay blocked", () => {
  const missions = [mission("a"), mission("b", "a")];
  assert.throws(() => removeMission(missions, "a"), /dependency/);
  assert.equal(removeMission(missions, "b").length, 1);
  assert.equal(blockedBy(mission("b", "missing"), missions), "Missing mission");
});
test("saved boards round-trip; corrupt storage is not silently discarded", () => {
  const missions = [mission("a")];
  assert.deepEqual(readMissions({ getItem: () => JSON.stringify(missions) }), missions);
  assert.deepEqual(readMissions({ getItem: () => null }), []);
  for (const data of ["{", "{}", '[null]', JSON.stringify([mission("a"), mission("a")])]) {
    assert.throws(() => readMissions({ getItem: () => data }));
  }
});
test("overview separates working agents from attention and ready missions", () => {
  const sessions = ["tool", "thinking", "attention", "error", "idle", "done"].map((state) => ({ state }));
  assert.deepEqual(summarize(sessions, [mission("a"), mission("b", "a")]), { working: 2, attention: 2, ready: 1, done: 0 });
});
test("handoff includes the brief and prerequisite, without changing mission state", () => {
  const missions = [mission("a"), mission("b", "a")];
  const text = missionPrompt(missions[1], missions);
  assert.match(text, /Project: Boofer/);
  assert.match(text, /Assigned agent: Codex/);
  assert.match(text, /Prerequisite not completed — wait before starting: Mission a/);
  assert.match(missionPrompt(missions[1], transition(missions, "a", "done")), /Prerequisite completed: Mission a/);
  assert.match(text, /Implement and verify/);
  assert.equal(missions[1].status, "queued");
});
