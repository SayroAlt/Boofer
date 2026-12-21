import { getProvider, normalizeProviderId } from "./providers.js";

/**
 * Boofer Orchestra — collaborative multi-agent mission model, DAG dependency
 * validation, state transitions, inter-agent thread log, and approval records.
 *
 * Pure ES module (no DOM). Persists separately under `boofer.orchestra.v1`
 * while keeping legacy `boofer.missions.v1` (`src/core/orchestrator.js`) intact.
 */

export const ORCHESTRA_KEY = "boofer.orchestra.v1";

export const STRATEGIES = [
  {
    id: "lead-specialists",
    name: "Lead & Specialists",
    description: "One lead plans and delegates parallel sub-tracks to specialists, then reviews.",
  },
  {
    id: "sequential",
    name: "Sequential Pipeline",
    description: "Each agent completes its stage and hands off verified artifacts to the next.",
  },
  {
    id: "parallel",
    name: "Parallel Swarm",
    description: "All selected agents run concurrently on independent scopes, then merge outputs.",
  },
  {
    id: "review-refine",
    name: "Build & Peer Review",
    description: "Builder agents implement while a Reviewer/QA agent audits and requests fixes.",
  },
  {
    id: "consensus",
    name: "Multi-AI Debate",
    description: "Agents compare approaches, challenge assumptions, and converge on one plan.",
  },
];

export const ROLES = [
  "Lead Architect",
  "Frontend Engineer",
  "Backend Engineer",
  "Code Reviewer",
  "QA & Verification",
  "Researcher",
  "Security Auditor",
];

export const MISSION_STATUSES = [
  "queued",
  "running",
  "paused",
  "waiting_approval",
  "completed",
  "stopped",
  "error",
];

const STRATEGY_IDS = new Set(STRATEGIES.map((s) => s.id));
const STATUS_SET = new Set(MISSION_STATUSES);

const makeId = () => (typeof crypto !== "undefined" && crypto.randomUUID ? crypto.randomUUID() : `m-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`);

export function readOrchestraMissions(storage) {
  const raw = storage?.getItem?.(ORCHESTRA_KEY);
  if (!raw) return [];
  const parsed = JSON.parse(raw);
  if (!Array.isArray(parsed)) throw new Error("Saved Orchestra missions are corrupted.");
  const ids = new Set();
  for (const m of parsed) {
    if (!m || typeof m.id !== "string" || typeof m.title !== "string" || !STATUS_SET.has(m.status)) {
      throw new Error("Invalid Orchestra mission entry.");
    }
    if (ids.has(m.id)) throw new Error("Duplicate Orchestra mission id.");
    ids.add(m.id);
  }
  return parsed;
}

export function writeOrchestraMissions(storage, missions) {
  storage.setItem(ORCHESTRA_KEY, JSON.stringify(missions));
}

/**
 * Validates that adding `dependsOnIds` to `candidateId` introduces no cycles
 * and references only existing missions.
 */
export function validateDependencies(missions, candidateId, dependsOnIds = []) {
  const clean = [...new Set((dependsOnIds ?? []).filter(Boolean))];
  const byId = new Map(missions.map((m) => [m.id, m]));

  for (const depId of clean) {
    if (depId === candidateId) throw new Error("A mission cannot depend on itself.");
    if (!byId.has(depId)) throw new Error("Selected dependency mission does not exist.");
  }

  // DFS from each dependency to ensure `candidateId` is not reachable.
  const visited = new Set();
  const stack = [...clean];
  while (stack.length) {
    const curr = stack.pop();
    if (curr === candidateId) throw new Error("Circular dependency detected between missions.");
    if (visited.has(curr)) continue;
    visited.add(curr);
    const node = byId.get(curr);
    if (node?.dependsOn?.length) {
      for (const next of node.dependsOn) stack.push(next);
    }
  }
  return clean;
}

export function getBlockers(mission, missions) {
  const deps = Array.isArray(mission?.dependsOn) ? mission.dependsOn : [];
  if (!deps.length) return [];
  const byId = new Map(missions.map((m) => [m.id, m]));
  return deps
    .map((id) => {
      const target = byId.get(id);
      if (!target) return { id, title: "Missing mission", status: "missing" };
      if (target.status === "completed") return null;
      return { id: target.id, title: target.title, status: target.status };
    })
    .filter(Boolean);
}

export function createCollaborativeMission(input, existingMissions = []) {
  const title = String(input?.title ?? "").trim();
  const objective = String(input?.objective ?? "").trim();
  if (!title) throw new Error("Mission title is required.");
  if (!objective) throw new Error("Mission objective is required.");

  const strategy = STRATEGY_IDS.has(input?.strategy) ? input.strategy : "lead-specialists";
  const id = input?.id || makeId();
  const dependsOn = validateDependencies(existingMissions, id, input?.dependsOn ?? []);

  const rawParticipants = Array.isArray(input?.participants) && input.participants.length
    ? input.participants
    : [{ providerId: "claude-code", role: "Lead Architect" }];

  const seen = new Set();
  const participants = [];
  for (const p of rawParticipants) {
    const providerId = normalizeProviderId(p.providerId ?? p.id ?? p);
    if (seen.has(providerId)) continue;
    seen.add(providerId);
    const meta = getProvider(providerId);
    participants.push({
      providerId,
      model: String(p.model || meta.defaultModel || ""),
      role: String(p.role || ROLES[participants.length % ROLES.length]),
      status: "idle",
      progress: 0,
      currentStep: "Ready",
      linkedSessionKey: p.linkedSessionKey || "",
    });
  }

  const now = Date.now();
  return {
    id,
    title,
    project: String(input?.project ?? "").trim(),
    objective,
    strategy,
    status: "queued",
    dependsOn,
    participants,
    messages: [],
    filesModified: [],
    approvals: [],
    result: "",
    error: "",
    createdAt: now,
    updatedAt: now,
  };
}

/**
 * Controlled state transitions for a collaborative mission:
 * start | pause | resume | stop | complete | requeue | fail
 */
export function transitionOrchestraMission(missions, id, action, detail = "") {
  const mission = missions.find((m) => m.id === id);
  if (!mission) throw new Error("Mission not found.");

  const blockers = getBlockers(mission, missions);
  const now = Date.now();

  if (action === "start") {
    if (blockers.length) {
      throw new Error(`Waiting for prerequisite: ${blockers.map((b) => b.title).join(", ")}`);
    }
    if (!["queued", "stopped", "error"].includes(mission.status)) {
      throw new Error(`Cannot start mission from status "${mission.status}".`);
    }
    return missions.map((m) =>
      m.id !== id
        ? m
        : {
            ...m,
            status: "running",
            error: "",
            updatedAt: now,
            participants: m.participants.map((p, idx) => ({
              ...p,
              status: m.strategy === "sequential" && idx > 0 ? "waiting" : "working",
              currentStep: m.strategy === "sequential" && idx > 0 ? "Waiting for handoff" : "Active on mission",
            })),
          },
    );
  }

  if (action === "pause") {
    if (!["running", "waiting_approval"].includes(mission.status)) {
      throw new Error("Only a running mission can be paused.");
    }
    return missions.map((m) =>
      m.id !== id
        ? m
        : {
            ...m,
            status: "paused",
            updatedAt: now,
            participants: m.participants.map((p) => (p.status === "working" ? { ...p, status: "paused", currentStep: "Paused by user" } : p)),
          },
    );
  }

  if (action === "resume") {
    if (mission.status !== "paused") throw new Error("Only a paused mission can be resumed.");
    const hasPendingApproval = (mission.approvals ?? []).some((a) => a.status === "pending");
    return missions.map((m) =>
      m.id !== id
        ? m
        : {
            ...m,
            status: hasPendingApproval ? "waiting_approval" : "running",
            updatedAt: now,
            participants: m.participants.map((p) => (p.status === "paused" ? { ...p, status: "working", currentStep: "Resumed" } : p)),
          },
    );
  }

  if (action === "stop") {
    if (["completed", "queued"].includes(mission.status)) {
      throw new Error("Mission is not active.");
    }
    return missions.map((m) =>
      m.id !== id
        ? m
        : {
            ...m,
            status: "stopped",
            updatedAt: now,
            participants: m.participants.map((p) => (["working", "paused", "communicating", "waiting"].includes(p.status) ? { ...p, status: "stopped", currentStep: "Stopped" } : p)),
          },
    );
  }

  if (action === "complete") {
    if (blockers.length) throw new Error("Complete dependencies first.");
    return missions.map((m) =>
      m.id !== id
        ? m
        : {
            ...m,
            status: "completed",
            result: detail || m.result || "Mission completed.",
            updatedAt: now,
            participants: m.participants.map((p) => ({ ...p, status: "done", progress: 100, currentStep: "Completed" })),
          },
    );
  }

  if (action === "requeue") {
    const activeDependents = missions.filter((other) => (other.dependsOn ?? []).includes(id) && other.status !== "queued");
    if (activeDependents.length) {
      throw new Error("Requeue dependent missions first.");
    }
    return missions.map((m) =>
      m.id !== id
        ? m
        : {
            ...m,
            status: "queued",
            error: "",
            updatedAt: now,
            participants: m.participants.map((p) => ({ ...p, status: "idle", progress: 0, currentStep: "Ready" })),
          },
    );
  }

  if (action === "fail") {
    return missions.map((m) =>
      m.id !== id
        ? m
        : {
            ...m,
            status: "error",
            error: detail || "Mission encountered an error.",
            updatedAt: now,
          },
    );
  }

  throw new Error(`Unsupported Orchestra action: ${action}`);
}

export function deleteOrchestraMission(missions, id) {
  if (missions.some((m) => (m.dependsOn ?? []).includes(id))) {
    throw new Error("Other missions depend on this mission. Remove those dependencies first.");
  }
  return missions.filter((m) => m.id !== id);
}

export function appendOrchestraMessage(missions, missionId, message) {
  const now = Date.now();
  const entry = {
    id: message.id || makeId(),
    from: message.from || "user", // "user" or providerId
    to: message.to || "all", // "all" or providerId
    kind: message.kind || "discussion", // "discussion" | "handoff" | "intervention" | "system" | "review"
    text: String(message.text ?? "").trim(),
    timestamp: message.timestamp || now,
  };
  if (!entry.text) return missions;
  return missions.map((m) =>
    m.id !== missionId ? m : { ...m, updatedAt: now, messages: [...(m.messages ?? []), entry] },
  );
}

export function resolveApprovalItem(missions, missionId, approvalId, decision, note = "") {
  if (!["approved", "denied"].includes(decision)) throw new Error("Decision must be approved or denied.");
  const now = Date.now();
  return missions.map((m) => {
    if (m.id !== missionId) return m;
    const approvals = (m.approvals ?? []).map((a) =>
      a.id !== approvalId ? a : { ...a, status: decision, resolvedAt: now, note },
    );
    const stillPending = approvals.some((a) => a.status === "pending");
    const nextStatus = m.status === "waiting_approval" && !stillPending ? (decision === "denied" ? "paused" : "running") : m.status;
    return {
      ...m,
      status: nextStatus,
      approvals,
      updatedAt: now,
      messages: [
        ...(m.messages ?? []),
        {
          id: makeId(),
          from: "user",
          to: approvals.find((a) => a.id === approvalId)?.agentId || "all",
          kind: "system",
          text: `${decision === "approved" ? "Approved" : "Denied"} action: ${approvals.find((a) => a.id === approvalId)?.action ?? approvalId}${note ? ` (${note})` : ""}`,
          timestamp: now,
        },
      ],
    };
  });
}

/**
 * Computes topological columns (depth) for rendering a visual dependency DAG.
 */
export function computeMissionLayers(missions) {
  const byId = new Map(missions.map((m) => [m.id, m]));
  const memo = new Map();

  function depth(id, trail = new Set()) {
    if (memo.has(id)) return memo.get(id);
    if (trail.has(id)) return 0;
    const m = byId.get(id);
    if (!m?.dependsOn?.length) {
      memo.set(id, 0);
      return 0;
    }
    const nextTrail = new Set(trail);
    nextTrail.add(id);
    const d = 1 + Math.max(...m.dependsOn.map((dep) => (byId.has(dep) ? depth(dep, nextTrail) : 0)));
    memo.set(id, d);
    return d;
  }

  const layers = [];
  for (const m of missions) {
    const col = depth(m.id);
    while (layers.length <= col) layers.push([]);
    layers[col].push(m);
  }
  return layers;
}

export function buildMissionHandoffBrief(mission, missions = []) {
  const blockers = getBlockers(mission, missions);
  const strat = STRATEGIES.find((s) => s.id === mission.strategy)?.name ?? mission.strategy;
  const roster = (mission.participants ?? [])
    .map((p) => `- ${getProvider(p.providerId).name}${p.model ? ` (${p.model})` : ""}: ${p.role}`)
    .join("\n");
  return [
    `# Mission: ${mission.title}`,
    mission.project ? `Project: ${mission.project}` : "",
    `Strategy: ${strat}`,
    blockers.length ? `Pending prerequisites: ${blockers.map((b) => b.title).join(", ")}` : "",
    roster ? `Team:\n${roster}` : "",
    `Objective:\n${mission.objective}`,
  ].filter(Boolean).join("\n\n");
}
