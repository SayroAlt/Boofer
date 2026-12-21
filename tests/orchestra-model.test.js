import test from "node:test";
import assert from "node:assert/strict";
import {
  appendOrchestraMessage,
  computeMissionLayers,
  createCollaborativeMission,
  deleteOrchestraMission,
  getBlockers,
  resolveApprovalItem,
  transitionOrchestraMission,
  validateDependencies,
} from "../src/core/orchestra-model.js";

test("collaborative missions enforce DAG dependencies and prevent cycles", () => {
  const m1 = createCollaborativeMission({
    id: "m1",
    title: "Design contract",
    objective: "Define IPC contract",
    strategy: "sequential",
    participants: [{ providerId: "claude-code", role: "Lead Architect" }],
  });
  const m2 = createCollaborativeMission(
    {
      id: "m2",
      title: "Build UI",
      objective: "Implement frontend views",
      strategy: "lead-specialists",
      participants: [
        { providerId: "antigravity", role: "Frontend Engineer" },
        { providerId: "codex", role: "QA & Verification" },
      ],
      dependsOn: ["m1"],
    },
    [m1],
  );

  assert.equal(getBlockers(m2, [m1, m2]).length, 1);
  assert.throws(() => validateDependencies([m1, m2], "m1", ["m2"]), /Circular dependency/);
  assert.throws(() => validateDependencies([m1, m2], "m1", ["m1"]), /cannot depend on itself/);
  assert.throws(() => deleteOrchestraMission([m1, m2], "m1"), /Other missions depend/);
});

test("pause, resume, stop, complete, and requeue transitions enforce invariants", () => {
  let missions = [
    createCollaborativeMission({ id: "a", title: "Step A", objective: "Do A" }),
  ];
  missions = [
    ...missions,
    createCollaborativeMission({ id: "b", title: "Step B", objective: "Do B", dependsOn: ["a"] }, missions),
  ];

  // Blocked mission cannot start
  assert.throws(() => transitionOrchestraMission(missions, "b", "start"), /Waiting for prerequisite/);

  missions = transitionOrchestraMission(missions, "a", "start");
  assert.equal(missions[0].status, "running");

  missions = transitionOrchestraMission(missions, "a", "pause");
  assert.equal(missions[0].status, "paused");

  missions = transitionOrchestraMission(missions, "a", "resume");
  assert.equal(missions[0].status, "running");

  missions = transitionOrchestraMission(missions, "a", "stop");
  assert.equal(missions[0].status, "stopped");

  missions = transitionOrchestraMission(missions, "a", "start");
  missions = transitionOrchestraMission(missions, "a", "complete", "Verified");
  assert.equal(missions[0].status, "completed");

  // Dependent mission B is now unlocked
  missions = transitionOrchestraMission(missions, "b", "start");
  assert.equal(missions[1].status, "running");

  // Cannot requeue A while B is active
  assert.throws(() => transitionOrchestraMission(missions, "a", "requeue"), /Requeue dependent missions/);
});

test("approvals and user interventions update mission state and feed", () => {
  let missions = [
    {
      ...createCollaborativeMission({ id: "m1", title: "Deploy check", objective: "Run checks" }),
      status: "waiting_approval",
      approvals: [
        { id: "ap1", agentId: "codex", action: "Run tests", command: "node --test", risk: "low", status: "pending" },
      ],
    },
  ];

  missions = appendOrchestraMessage(missions, "m1", { from: "user", to: "codex", kind: "intervention", text: "Check mobile widths too" });
  assert.equal(missions[0].messages.length, 1);

  missions = resolveApprovalItem(missions, "m1", "ap1", "approved");
  assert.equal(missions[0].approvals[0].status, "approved");
  assert.equal(missions[0].status, "running");
  assert.equal(missions[0].messages.length, 2);
});

test("computeMissionLayers places dependent missions in sequential topological stages", () => {
  const a = createCollaborativeMission({ id: "a", title: "A", objective: "A" });
  const b = createCollaborativeMission({ id: "b", title: "B", objective: "B", dependsOn: ["a"] }, [a]);
  const c = createCollaborativeMission({ id: "c", title: "C", objective: "C", dependsOn: ["b"] }, [a, b]);
  const layers = computeMissionLayers([a, b, c]);
  assert.equal(layers.length, 3);
  assert.equal(layers[0][0].id, "a");
  assert.equal(layers[1][0].id, "b");
  assert.equal(layers[2][0].id, "c");
});
