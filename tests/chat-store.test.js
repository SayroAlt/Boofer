import test from "node:test";
import assert from "node:assert/strict";
import {
  appendChatMessage,
  createConversation,
  resolveConversationTargets,
  searchWorkspaceIndex,
  toggleConversationParticipant,
  updateParticipantModel,
} from "../src/core/chat-store.js";

test("creates direct and multi-AI group conversations and resolves @mentions", () => {
  const group = createConversation({
    title: "Architecture",
    type: "group",
    project: "Boofer",
    participants: ["claude-code", "codex", "gemini"],
  });

  assert.equal(group.type, "group");
  assert.equal(group.participants.length, 3);

  const targeted = resolveConversationTargets(group, "@Claude @Codex review the bridge");
  assert.deepEqual(targeted.targets, ["claude-code", "codex"]);
  assert.equal(targeted.isBroadcast, false);

  const broadcast = resolveConversationTargets(group, "@All align on the release checklist");
  assert.deepEqual(broadcast.targets, ["claude-code", "codex", "gemini"]);
  assert.equal(broadcast.isBroadcast, true);

  const frenchBroadcast = resolveConversationTargets(group, "@Tous vérifiez les états d'erreur");
  assert.equal(frenchBroadcast.isBroadcast, true);
  assert.equal(frenchBroadcast.targets.length, 3);
});

test("participant toggle switches between 1-on-1 and group without allowing 0 participants", () => {
  let list = [createConversation({ participants: ["claude-code"] })];
  const id = list[0].id;
  assert.equal(list[0].type, "direct");

  // Cannot remove the sole participant
  list = toggleConversationParticipant(list, id, "claude-code");
  assert.equal(list[0].participants.length, 1);

  // Adding Gemini upgrades thread to group
  list = toggleConversationParticipant(list, id, "gemini");
  assert.equal(list[0].type, "group");
  assert.equal(list[0].participants.length, 2);

  // Updating model updates only target provider
  list = updateParticipantModel(list, id, "gemini", "Gemini 2.5 Flash");
  assert.equal(list[0].participants.find((p) => p.providerId === "gemini").model, "Gemini 2.5 Flash");
});

test("global search matches conversations, projects, missions, and sessions", () => {
  let convs = [createConversation({ title: "Prompt Enhance UX", project: "Boofer", participants: ["gemini"] })];
  convs = appendChatMessage(convs, convs[0].id, { role: "user", content: "Check dark mode contrast" });

  const hits = searchWorkspaceIndex({
    query: "contrast",
    conversations: convs,
    storageProjects: [{ name: "Boofer", path: "/boofer", chats: [] }],
    missions: [{ title: "Contrast audit", project: "Boofer", objective: "Audit dark theme", strategy: "parallel", participants: [] }],
    sessions: [{ project: "Boofer", agent: "Claude Code", label: "Running checks" }],
  });

  assert.equal(hits.conversations.length, 1);
  assert.equal(hits.missions.length, 1);
  assert.equal(hits.projects.length, 0);
  assert.equal(hits.sessions.length, 0);
});
