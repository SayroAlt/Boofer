import { AgentAdapter } from "./base-adapter.js";
import { compact } from "../core/models.js";
import { duration } from "../core/format.js";
import { State } from "../core/states.js";
import { createTurnTelemetry, recordStreamChars, summarizeTelemetry } from "../core/telemetry.js";

/** The sites src-tauri/src/web.rs recognizes, with their color in Boofer. */
export const WEB_SITES = [
  { id: "chatgpt", name: "ChatGPT", color: "#10A37F" },
  { id: "gemini", name: "Gemini", color: "#4285F4" },
  { id: "aistudio", name: "AI Studio", color: "#4285F4" },
  { id: "claude", name: "Claude", color: "#D97757" },
  { id: "grok", name: "Grok", color: "#6366F1" },
  { id: "perplexity", name: "Perplexity", color: "#20808D" },
  { id: "deepseek", name: "DeepSeek", color: "#4D6BFE" },
  { id: "mistral", name: "Le Chat", color: "#FA520F" },
  { id: "copilot", name: "Copilot", color: "#0078D4" },
];

function modelName(shown, site) {
  if (!shown) return site;
  return /gemini|gpt|claude|grok|deepseek|mistral|copilot|perplexity|sonar/i.test(shown) ? shown : `${site} ${shown}`;
}

const cleanLine = (text, n) => {
  const s = String(text ?? "").replace(/\s+/g, " ").trim();
  return s.length > n ? `${s.slice(0, n - 1)}…` : s;
};

/**
 * Browser AI chat adapter (src-tauri/src/web.rs).
 * Tracks real streaming generation velocity (`charsPerSec` / `tokensPerSec`).
 * Progress stays honestly indeterminate (web chats do not expose total output length).
 */
export class WebAdapter extends AgentAdapter {
  #turns = new Map();

  constructor({ id, name, color }) {
    super();
    Object.assign(this, { source: `web-${id}`, name, color, site: id });
  }

  normalize(p) {
    const id = p?.id;
    if (!id) return null;
    if (p.kind === "closed") {
      this.#turns.delete(id);
      return { id, state: State.IDLE };
    }
    const now = Date.now();
    const project = cleanLine(p.title, 80);
    let turn = this.#turns.get(id);
    if (p.kind === "start" || !turn) {
      turn = {
        startedAt: now,
        prompt: cleanLine(p.prompt, 200),
        model: modelName(p.model, this.name),
        telemetry: createTurnTelemetry(now),
      };
      this.#turns.set(id, turn);
    }
    if (p.model) turn.model = modelName(p.model, this.name);
    if (typeof p.chars === "number" && p.chars > 0) {
      recordStreamChars(turn.telemetry, p.chars, now);
    }

    const telem = summarizeTelemetry(turn.telemetry);
    const details = {
      prompt: turn.prompt || undefined,
      startedAt: turn.startedAt,
      model: turn.model,
      progressKind: "indeterminate",
      stepsList: [],
      remainingSteps: [],
      ...telem,
    };

    switch (p.kind) {
      case "start":
        return { id, project, state: State.THINKING, label: "Thinking…", progress: null, details };
      case "progress":
        return {
          id,
          project,
          state: State.STREAMING,
          label: p.chars
            ? `Streaming response · ${compact(p.chars)} chars${telem.tokensPerSec ? ` (${telem.tokensPerSec} tok/s)` : ""}`
            : "Streaming response…",
          progress: null,
          details,
        };
      case "done": {
        this.#turns.delete(id);
        const usage = {
          site: this.site,
          tool: this.name,
          model: turn.model,
          input: Math.round((p.promptChars ?? 0) / 4),
          output: Math.round((p.chars ?? 0) / 4),
        };
        return {
          id,
          project,
          state: State.DONE,
          headline: `${this.name} answered!`,
          label: `Answered in ${duration(p.tookMs || now - turn.startedAt)}`,
          details: { ...details, webUsage: usage },
        };
      }
      default:
        return null;
    }
  }
}
