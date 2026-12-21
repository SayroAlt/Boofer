import { AgentAdapter } from "./base-adapter.js";
import { duration } from "../core/format.js";
import { State } from "../core/states.js";
import {
  beginToolAction,
  createTurnTelemetry,
  finishToolAction,
  recordModifiedFile,
  summarizeTelemetry,
} from "../core/telemetry.js";

/**
 * Codex adapter (events from src-tauri/src/codex.rs).
 * Never fabricates percentages; tracks modified files, tool latencies, and action timeline.
 */
export class CodexAdapter extends AgentAdapter {
  source = "codex";
  name = "Codex";
  color = "#10A37F";

  #turns = new Map();

  normalize(p) {
    if (!p) return null;
    if (Object.values(State).includes(p.state)) {
      return { id: p.id ?? "default", state: p.state, label: p.label, progress: p.progress ?? null, project: p.project ?? "" };
    }
    const id = p.session_id;
    if (!id || /auto-review/.test(p.model ?? "")) return null;
    const now = Date.now();
    const out = (turn, rest) => ({ id, project: p.project ?? "", details: this.#details(turn, p.model), ...rest });

    switch (p.kind) {
      case "start": {
        const turn = this.#newTurn(id, now);
        return out(turn, { state: State.THINKING, label: turn.label, progress: null });
      }
      case "prompt": {
        const turn = this.#turn(id, now);
        turn.prompt = cleanLine(p.text, 240);
        return out(turn, { state: State.THINKING, label: turn.label, progress: null });
      }
      case "thinking": {
        const turn = this.#turn(id, now);
        finishToolAction(turn.telemetry, { status: "done", now });
        return out(turn, { state: State.THINKING, label: "Thinking…", progress: null });
      }
      case "tool": {
        const turn = this.#turn(id, now);
        turn.steps++;
        const desc = describe(p.name, p.input ?? "", turn, now);
        turn.label = desc.label;
        turn.actionDetail = desc.detail;
        beginToolAction(turn.telemetry, {
          tool: desc.tool,
          label: desc.label,
          detail: desc.detail,
          file: desc.file,
          now,
        });
        return out(turn, { state: State.TOOL, label: turn.label, progress: null });
      }
      case "compacted": {
        const turn = this.#turn(id, now);
        return out(turn, { state: State.THINKING, label: "Context compacted, resuming…", progress: null });
      }
      case "done":
      case "aborted": {
        const turn = this.#turn(id, now);
        finishToolAction(turn.telemetry, { status: p.kind === "aborted" ? "error" : "done", now });
        this.#turns.delete(id);
        const took = duration(now - turn.startedAt);
        if (p.kind === "aborted") {
          return {
            ...out(turn, { state: State.DONE, headline: "Codex stopped", label: `Interrupted after ${took}` }),
            details: { ...this.#details(turn, p.model), interrupted: true },
          };
        }
        return out(turn, { state: State.DONE, headline: `${p.project || this.name} is done!`, label: `Done in ${took}` });
      }
      default:
        return null;
    }
  }

  #newTurn(id, now = Date.now()) {
    const turn = {
      startedAt: now,
      prompt: "",
      steps: 0,
      files: new Set(),
      label: "Thinking…",
      actionDetail: "",
      telemetry: createTurnTelemetry(now),
    };
    this.#turns.set(id, turn);
    return turn;
  }

  #turn(id, now = Date.now()) {
    return this.#turns.get(id) ?? this.#newTurn(id, now);
  }

  #details(turn, model) {
    return {
      prompt: turn.prompt,
      model: model || null,
      startedAt: turn.startedAt,
      steps: turn.steps,
      files: turn.files.size,
      errors: 0,
      subagents: 0,
      actionDetail: turn.actionDetail || "",
      progressKind: "indeterminate",
      stepsList: [],
      remainingSteps: [],
      step: null,
      ...summarizeTelemetry(turn.telemetry),
    };
  }
}

function describe(name, input, turn, now) {
  const tool = input.match(/tools\.(\w+)/)?.[1] ?? name ?? "tool";
  const fileMatch = input.match(/\*\*\* (Update|Add) File: (.+)/);
  const file = fileMatch?.[2]?.trim() ?? "";
  if (file) {
    turn.files.add(file);
    recordModifiedFile(turn.telemetry, file, fileMatch[1] === "Add" ? "write" : "edit", now);
  }
  switch (tool) {
    case "apply_patch":
      return { tool, label: file ? `Editing ${basename(file)}` : "Editing files", detail: file, file };
    case "exec_command":
    case "shell":
    case "local_shell": {
      const cmd = input.match(/cmd\s*:\s*"((?:[^"\\]|\\.)*)"/)?.[1] ?? input.match(/"command"\s*:\s*\[?"([^"]*)/)?.[1];
      const cleaned = cmd ? cleanLine(cmd.replace(/\\\\/g, "\\"), 120) : "";
      return { tool, label: cleaned ? `Running: ${cleaned}` : "Running command", detail: cleaned, file: "" };
    }
    case "web__run":
    case "web_search":
      return { tool, label: "Searching the web", detail: "", file: "" };
    case "view_image":
      return { tool, label: "Inspecting image", detail: "", file: "" };
    default:
      return { tool, label: tool ? `Using ${tool.replace(/__/g, " ")}` : "Working…", detail: "", file: "" };
  }
}

function basename(path) {
  return path ? path.split(/[\\/]/).filter(Boolean).pop() : "";
}

function cleanLine(text, max = 120) {
  const line = String(text ?? "").replace(/\s+/g, " ").trim();
  return line.length > max ? `${line.slice(0, max - 1)}…` : line;
}
