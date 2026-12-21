/**
 * Canonical AI provider definitions, mention aliases, and model catalogs.
 * Used across Workspace, Multi-AI Chat, Enhance, and Orchestra.
 */

export const PROVIDERS = [
  {
    id: "claude-code",
    name: "Claude Code",
    shortName: "Claude",
    vendor: "Anthropic",
    mention: "@Claude",
    aliases: ["claude", "claude-code", "claudecode", "anthropic"],
    color: "#D97757",
    accentSoft: "rgba(217, 119, 87, 0.16)",
    defaultModel: "Claude Opus 4.6",
    models: ["Claude Opus 4.6", "Claude Sonnet 4.6", "Claude Haiku 4.5"],
    conventionHint: "Prefers concrete file paths, explicit constraints, and verification commands.",
  },
  {
    id: "codex",
    name: "Codex",
    shortName: "Codex",
    vendor: "OpenAI",
    mention: "@Codex",
    aliases: ["codex", "openai-codex"],
    color: "#10B981",
    accentSoft: "rgba(16, 185, 129, 0.16)",
    defaultModel: "GPT-5-Codex",
    models: ["GPT-5-Codex", "Codex Mini", "o4-mini"],
    conventionHint: "Excels with concise acceptance criteria, exact test targets, and diff scope.",
  },
  {
    id: "chatgpt",
    name: "ChatGPT",
    shortName: "ChatGPT",
    vendor: "OpenAI",
    mention: "@ChatGPT",
    aliases: ["chatgpt", "gpt", "openai"],
    color: "#10A37F",
    accentSoft: "rgba(16, 163, 127, 0.16)",
    defaultModel: "GPT-5.2",
    models: ["GPT-5.2", "GPT-4.1", "o3"],
    conventionHint: "Strong at synthesis, product specs, and structured multi-step reasoning.",
  },
  {
    id: "gemini",
    name: "Gemini",
    shortName: "Gemini",
    vendor: "Google",
    mention: "@Gemini",
    aliases: ["gemini", "google-gemini"],
    color: "#4285F4",
    accentSoft: "rgba(66, 133, 244, 0.16)",
    defaultModel: "Gemini 2.5 Pro",
    models: ["Gemini 2.5 Pro", "Gemini 2.5 Flash", "Gemini 3.1 Pro"],
    conventionHint: "Handles large codebase context, UI architecture, and multimodal specs cleanly.",
  },
  {
    id: "antigravity",
    name: "Antigravity",
    shortName: "Antigravity",
    vendor: "Google",
    mention: "@Antigravity",
    aliases: ["antigravity", "agy"],
    color: "#8B5CF6",
    accentSoft: "rgba(139, 92, 246, 0.18)",
    defaultModel: "Gemini 3.1 Pro",
    models: ["Gemini 3.1 Pro", "Claude Sonnet 4.6", "Gemini 2.5 Flash"],
    conventionHint: "Agentic IDE workflow: specify target workspace files, visual criteria, and checks.",
  },
];

export const PROVIDER_MAP = new Map(PROVIDERS.map((p) => [p.id, p]));

export function getProvider(idOrName) {
  const id = normalizeProviderId(idOrName);
  return PROVIDER_MAP.get(id) ?? {
    id: id || "other",
    name: String(idOrName || "Agent"),
    shortName: String(idOrName || "Agent"),
    vendor: "External",
    mention: `@${String(idOrName || "Agent").replace(/\s+/g, "")}`,
    aliases: [],
    color: "#963EFF",
    accentSoft: "rgba(150, 62, 255, 0.16)",
    defaultModel: "",
    models: [],
    conventionHint: "",
  };
}

export function normalizeProviderId(raw) {
  const value = String(raw ?? "").trim().toLowerCase();
  if (!value) return "claude-code";
  if (PROVIDER_MAP.has(value)) return value;
  const cleaned = value.replace(/^web-/, "");
  for (const p of PROVIDERS) {
    if (p.id === cleaned || p.name.toLowerCase() === cleaned || p.shortName.toLowerCase() === cleaned || p.aliases.includes(cleaned)) {
      return p.id;
    }
  }
  if (cleaned.includes("claude")) return "claude-code";
  if (cleaned.includes("codex")) return "codex";
  if (cleaned.includes("chatgpt") || cleaned.includes("gpt")) return "chatgpt";
  if (cleaned.includes("antigravity")) return "antigravity";
  if (cleaned.includes("gemini")) return "gemini";
  return cleaned;
}

/**
 * Extracts @mentions from a message and resolves them against active participants.
 * Supports @Claude, @Codex, @Gemini, @ChatGPT, @Antigravity, and @All / @Tous.
 */
export function parseMentions(text, participantIds = PROVIDERS.map((p) => p.id)) {
  const raw = String(text ?? "");
  const matches = [...raw.matchAll(/(?:^|[\s(])@([A-Za-zÀ-ÿ0-9_-]+)/g)].map((m) => m[1]);
  const validSet = new Set(participantIds);
  const targets = [];
  let isBroadcast = false;

  for (const token of matches) {
    const lower = token.toLowerCase();
    if (["all", "tous", "everyone", "team"].includes(lower)) {
      isBroadcast = true;
      continue;
    }
    const resolved = normalizeProviderId(lower);
    if (PROVIDER_MAP.has(resolved) && (validSet.size === 0 || validSet.has(resolved)) && !targets.includes(resolved)) {
      targets.push(resolved);
    }
  }

  if (isBroadcast) {
    return {
      targets: [...participantIds],
      isBroadcast: true,
      rawMentions: matches,
    };
  }

  return {
    targets: targets.length ? targets : [...participantIds],
    explicitTargets: targets,
    isBroadcast: false,
    rawMentions: matches,
  };
}
