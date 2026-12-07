export const MISSION_KEY = "boofer.missions.v1";
export const REVIEW_PREFIX = "boofer.mission-review.";

// Each link gets its own token. A late finish from an earlier run cannot confirm a new link.
export function noteMissionFinish(storage, key) {
  const linked = readMissions(storage).filter(m => m.status === "running" && m.sessionKey === key && m.linkToken);
  for (const m of linked) storage.setItem(REVIEW_PREFIX + m.id, m.linkToken);
  return linked;
}

export function needsReview(storage, mission) {
  return mission.status === "running" && Boolean(mission.linkToken) &&
    storage.getItem(REVIEW_PREFIX + mission.id) === mission.linkToken;
}
export const AGENTS = ["Claude Code", "Codex", "Antigravity", "Other"];
export const ACTIVE = new Set(["thinking", "tool", "streaming", "compacting"]);

export function readMissions(storage) {
  const data = JSON.parse(storage.getItem(MISSION_KEY) ?? "[]");
  if (!Array.isArray(data) || data.some((m) => !m || typeof m.id !== "string" ||
    typeof m.title !== "string" || typeof m.prompt !== "string" || typeof m.project !== "string" ||
    !AGENTS.includes(m.agent) || !["queued", "running", "done"].includes(m.status) ||
    typeof m.dependsOn !== "string") || new Set(data.map((m) => m.id)).size !== data.length) {
    throw new Error("Saved missions could not be read. Your saved data has been kept.");
  }
  return data;
}

export function blockedBy(mission, missions) {
  if (!mission.dependsOn) return null;
  const dependency = missions.find((m) => m.id === mission.dependsOn);
  return dependency?.status === "done" ? null : dependency?.title || "Missing mission";
}

export function transition(missions, id, status) {
  const mission = missions.find((m) => m.id === id);
  if (!mission || !["queued", "running", "done"].includes(status)) throw new Error("Unknown mission or status.");
  if (status !== "queued" && blockedBy(mission, missions)) throw new Error("Complete the dependency first.");
  if (status !== "done" && missions.some((m) => m.dependsOn === id && m.status !== "queued")) {
    throw new Error("Return dependent missions to the queue first.");
  }
  return missions.map((m) => m.id === id ? { ...m, status } : m);
}

export function removeMission(missions, id) {
  if (missions.some((m) => m.dependsOn === id)) throw new Error("This mission is a dependency. Remove its dependent missions first.");
  return missions.filter((m) => m.id !== id);
}

export function missionPrompt(mission, missions) {
  const dependency = missions.find((m) => m.id === mission.dependsOn);
  return [mission.title, mission.project && `Project: ${mission.project}`, `Assigned agent: ${mission.agent}`,
    dependency && `Prerequisite ${dependency.status === "done" ? "completed" : "not completed — wait before starting"}: ${dependency.title}`, mission.prompt].filter(Boolean).join("\n\n");
}

export function summarize(sessions, missions) {
  return {
    working: sessions.filter((s) => ACTIVE.has(s.state)).length,
    attention: sessions.filter((s) => ["attention", "error"].includes(s.state)).length,
    ready: missions.filter((m) => m.status === "queued" && !blockedBy(m, missions)).length,
    done: missions.filter((m) => m.status === "done").length,
  };
}
