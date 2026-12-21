import { getProvider, normalizeProviderId, parseMentions } from "./providers.js";

/**
 * Multi-AI conversation state store (`boofer.chats.v1`).
 * Supports 1-on-1 (direct) and multi-agent (group) conversations, @mentions,
 * streaming message lifecycle, agent action logs, file attachments, and
 * inline authorization cards.
 */

export const CHAT_STORE_KEY = "boofer.chats.v1";

const makeId = () =>
  typeof crypto !== "undefined" && crypto.randomUUID
    ? crypto.randomUUID()
    : `c-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;

export function readConversations(storage) {
  const raw = storage?.getItem?.(CHAT_STORE_KEY);
  if (!raw) return [];
  const parsed = JSON.parse(raw);
  if (!Array.isArray(parsed)) throw new Error("Saved conversations could not be read.");
  return parsed.filter((c) => c && typeof c.id === "string" && typeof c.title === "string");
}

export function writeConversations(storage, conversations) {
  storage.setItem(CHAT_STORE_KEY, JSON.stringify(conversations));
}

export function createConversation({ title, type, project = "", participants = [] } = {}) {
  const normalized = [];
  const seen = new Set();
  for (const p of participants) {
    const providerId = normalizeProviderId(p.providerId ?? p.id ?? p);
    if (seen.has(providerId)) continue;
    seen.add(providerId);
    const meta = getProvider(providerId);
    normalized.push({
      providerId,
      model: String(p.model || meta.defaultModel || ""),
    });
  }
  if (!normalized.length) {
    const def = getProvider("claude-code");
    normalized.push({ providerId: def.id, model: def.defaultModel });
  }

  const mode = type === "group" || normalized.length > 1 ? "group" : "direct";
  const defaultTitle = mode === "group"
    ? normalized.map((p) => getProvider(p.providerId).shortName).join(" + ")
    : getProvider(normalized[0].providerId).name;

  const now = Date.now();
  return {
    id: makeId(),
    title: String(title ?? "").trim() || defaultTitle,
    type: mode,
    project: String(project ?? "").trim(),
    participants: normalized,
    messages: [],
    createdAt: now,
    updatedAt: now,
  };
}

export function appendChatMessage(conversations, conversationId, msg) {
  const now = Date.now();
  const entry = {
    id: msg.id || makeId(),
    role: msg.role || "user", // "user" | "assistant" | "system"
    providerId: msg.providerId ? normalizeProviderId(msg.providerId) : null,
    model: msg.model || "",
    replyToAgentId: msg.replyToAgentId ? normalizeProviderId(msg.replyToAgentId) : null,
    content: String(msg.content ?? ""),
    status: msg.status || "done", // "streaming" | "done" | "error" | "waiting_approval" | "unavailable"
    actions: Array.isArray(msg.actions) ? msg.actions : [],
    attachments: Array.isArray(msg.attachments) ? msg.attachments : [],
    approval: msg.approval ?? null,
    mentions: Array.isArray(msg.mentions) ? msg.mentions : [],
    timestamp: msg.timestamp || now,
  };

  return conversations.map((c) => {
    if (c.id !== conversationId) return c;
    const shouldAutoTitle =
      c.messages.length === 0 &&
      entry.role === "user" &&
      entry.content.trim().length > 0 &&
      (c.title === getProvider(c.participants[0]?.providerId).name || c.title.includes(" + ") || c.title === "New conversation");
    const nextTitle = shouldAutoTitle ? entry.content.trim().replace(/\s+/g, " ").slice(0, 48) : c.title;
    return {
      ...c,
      title: nextTitle,
      updatedAt: now,
      messages: [...c.messages, entry],
    };
  });
}

export function updateChatMessage(conversations, conversationId, messageId, patch) {
  const now = Date.now();
  return conversations.map((c) => {
    if (c.id !== conversationId) return c;
    return {
      ...c,
      updatedAt: now,
      messages: c.messages.map((m) => (m.id !== messageId ? m : { ...m, ...(typeof patch === "function" ? patch(m) : patch) })),
    };
  });
}

export function resolveConversationTargets(conversation, text) {
  const participantIds = (conversation?.participants ?? []).map((p) => p.providerId);
  return parseMentions(text, participantIds);
}

export function updateParticipantModel(conversations, conversationId, providerId, model) {
  const targetId = normalizeProviderId(providerId);
  return conversations.map((c) =>
    c.id !== conversationId
      ? c
      : {
          ...c,
          participants: c.participants.map((p) => (p.providerId === targetId ? { ...p, model } : p)),
        },
  );
}

export function toggleConversationParticipant(conversations, conversationId, providerId) {
  const targetId = normalizeProviderId(providerId);
  return conversations.map((c) => {
    if (c.id !== conversationId) return c;
    const exists = c.participants.some((p) => p.providerId === targetId);
    let next;
    if (exists) {
      if (c.participants.length <= 1) return c; // Always keep at least 1 participant
      next = c.participants.filter((p) => p.providerId !== targetId);
    } else {
      const meta = getProvider(targetId);
      next = [...c.participants, { providerId: targetId, model: meta.defaultModel }];
    }
    return {
      ...c,
      type: next.length > 1 ? "group" : "direct",
      participants: next,
      updatedAt: Date.now(),
    };
  });
}

export function searchWorkspaceIndex({ query, conversations = [], storageProjects = [], missions = [], sessions = [] }) {
  const q = String(query ?? "").trim().toLowerCase();
  if (!q) return { conversations: [], projects: [], missions: [], sessions: [] };

  const match = (...values) => values.some((v) => String(v ?? "").toLowerCase().includes(q));

  return {
    conversations: conversations.filter(
      (c) =>
        match(c.title, c.project) ||
        c.participants.some((p) => match(p.providerId, p.model, getProvider(p.providerId).name)) ||
        c.messages.some((m) => match(m.content)),
    ),
    projects: storageProjects.filter(
      (p) => match(p.name, p.path) || (p.chats ?? []).some((ch) => match(ch.title)),
    ),
    missions: missions.filter(
      (m) =>
        match(m.title, m.project, m.objective, m.strategy) ||
        (m.participants ?? []).some((p) => match(p.providerId, p.role)),
    ),
    sessions: sessions.filter((s) => match(s.project, s.agent, s.model, s.label, s.prompt)),
  };
}
