import { AgentAdapter } from "./base-adapter.js";
import { duration } from "../core/format.js";
import { State } from "../core/states.js";
import {
  beginToolAction,
  createTurnTelemetry,
  finishToolAction,
  recordModifiedFile,
  recordOutputTokens,
  summarizeTelemetry,
} from "../core/telemetry.js";

const VALID_STATES = new Set(Object.values(State));
const EDIT_TOOLS = new Set([
  "edit_file",
  "multi_edit",
  "write_file",
  "replace_file_content",
  "multi_replace_file_content",
  "write_to_file",
]);

/**
 * Antigravity IDE / Antigravity 2.0 adapter.
 *
 * Truthful progress & real telemetry:
 * - Never invents exponential percentages from step counts.
 * - Extracts real progress ONLY when `update_steps` supplies an explicit plan
 *   (or when a direct payload explicitly provides `progress`).
 * - Tracks modified files, real tool latency, recent actions, and token/s generation rate.
 */
export class AntigravityAdapter extends AgentAdapter {
  source = "antigravity";
  name = "Antigravity";
  color = "#4285F4";

  #turns = new Map();
  #meta = new Map();

  normalize(p) {
    if (!p) return null;

    if (VALID_STATES.has(p.state)) {
      const progress = typeof p.progress === "number" ? Math.min(Math.max(p.progress, 0), 1) : null;
      const model = p.model ? formatModelName(p.model) : null;
      return {
        id: p.id ?? p.session_id ?? "default",
        state: p.state,
        label: p.label,
        progress,
        tokens: p.tokens ?? null,
        project: p.project ?? "",
        headline: p.headline ?? null,
        details: p.details ? { ...p.details, ...(model ? { model } : {}) } : model ? { model } : null,
      };
    }

    const id = p.session_id ?? p.id;
    if (!id) return null;
    const prev = this.#meta.get(id) ?? { model: "Gemini 4 Argon (f3.8)", project: "" };
    const saved = {
      model: p._model ? formatModelName(p._model) : prev.model,
      project: p._project || prev.project,
    };
    this.#meta.set(id, saved);

    const now = Date.now();

    switch (p.type) {
      case "USER_INPUT": {
        const content = String(p.content ?? "");
        const prompt = extractTag(content, "USER_REQUEST");
        const model = extractModelSelection(content) ?? (p.model ? formatModelName(p.model) : saved.model);
        const project = extractProjectFromMetadata(content) || saved.project;
        this.#meta.set(id, { model, project });
        const turn = this.#newTurn(id, prompt, model, project, now);
        return this.#out(id, turn, { state: State.THINKING, label: turn.label, progress: null });
      }

      case "CHECKPOINT": {
        const turn = this.#turn(id, saved, now);
        turn.label = "Compacting the context…";
        return this.#out(id, turn, { state: State.THINKING, label: turn.label, progress: this.#realProgress(turn) });
      }

      case "PLANNER_RESPONSE": {
        const turn = this.#turn(id, saved, now);
        if (p.model) {
          turn.model = formatModelName(p.model);
          this.#meta.set(id, { model: turn.model, project: turn.project });
        }
        const inTok = (p.input_tokens ?? 0) + (p.cache_read_tokens ?? 0);
        const outTok = p.output_tokens ?? 0;
        if (inTok || outTok) {
          turn.tokens += inTok + outTok;
          if (outTok > 0) {
            turn.outputTokens += outTok;
            recordOutputTokens(turn.telemetry, turn.outputTokens, now);
          }
        }

        const calls = Array.isArray(p.tool_calls) ? p.tool_calls : [];
        if (calls.length > 0) {
          for (const tc of calls) {
            turn.steps++;
            const args = parseArgs(tc.args);
            const path = args.Path ?? args.TargetFile ?? args.AbsolutePath ?? args.DirectoryPath ?? "";
            if (!turn.project && path) {
              turn.project = inferProjectFromPath(path);
              this.#meta.set(id, { model: turn.model, project: turn.project });
            }
            if (tc.name === "update_steps" && Array.isArray(args.steps)) {
              this.#applySteps(turn, args.steps, now);
            }
            if (EDIT_TOOLS.has(tc.name) && path) {
              turn.files.add(path);
              recordModifiedFile(
                turn.telemetry,
                path,
                tc.name === "write_file" || tc.name === "write_to_file" ? "write" : "edit",
                now,
              );
            }
            if (tc.name === "invoke_subagent") turn.subagents++;
            const desc = this.#describeTool(tc.name, args);
            turn.label = desc.label;
            turn.actionDetail = desc.detail;
            beginToolAction(turn.telemetry, {
              tool: tc.name || "tool",
              label: desc.label,
              detail: desc.detail,
              file: path,
              now,
            });
          }
          if (calls.some((tc) => tc.name === "ask_question")) {
            return this.#out(id, turn, { state: State.ATTENTION, label: "Waiting for your answer" });
          }
          return this.#out(id, turn, { state: State.TOOL, label: turn.label, progress: this.#realProgress(turn) });
        }

        if (turn.backgroundRunning) {
          return this.#out(id, turn, { state: State.TOOL, label: turn.label, progress: this.#realProgress(turn) });
        }

        if (p.status === "DONE") {
          finishToolAction(turn.telemetry, { status: "done", now });
          this.#turns.delete(id);
          const who = turn.project || turn.model || this.name;
          return this.#out(id, turn, {
            state: State.DONE,
            headline: `${who} a fini !`,
            label: `Done in ${duration(now - turn.startedAt)}`,
          });
        }
        return this.#out(id, turn, { state: State.STREAMING, label: "Writing response…", progress: this.#realProgress(turn) });
      }

      case "SYSTEM_MESSAGE": {
        const turn = this.#turn(id, saved, now);
        turn.backgroundRunning = false;
        finishToolAction(turn.telemetry, { status: "done", now });
        return this.#out(id, turn, { state: State.THINKING, label: "Processing tool result…", progress: this.#realProgress(turn) });
      }

      case "GENERIC":
      case "VIEW_FILE":
      case "LIST_DIRECTORY":
      case "GREP_SEARCH": {
        const turn = this.#turn(id, saved, now);
        if (p.status === "RUNNING") {
          turn.backgroundRunning = true;
          return this.#out(id, turn, { state: State.TOOL, label: turn.label, progress: this.#realProgress(turn) });
        }
        if (p.status === "ERROR") {
          turn.errors++;
          finishToolAction(turn.telemetry, { status: "error", errorLabel: `Failed: ${turn.label}`, now });
          return this.#out(id, turn, { state: State.THINKING, label: `Failed: ${turn.label}`, progress: this.#realProgress(turn) });
        }
        finishToolAction(turn.telemetry, { status: "done", now });
        return this.#out(id, turn, { state: State.THINKING, label: turn.label, progress: this.#realProgress(turn) });
      }

      default:
        return null;
    }
  }

  #applySteps(turn, steps, now) {
    const normalized = steps
      .filter((s) => s && typeof s.title === "string")
      .map((s) => ({
        title: cleanLine(s.title, 120),
        status: s.status === "done" ? "done" : s.status === "in_progress" ? "in_progress" : "pending",
      }));
    const prevDone = turn.stepsList.filter((s) => s.status === "done").length;
    const nextDone = normalized.filter((s) => s.status === "done").length;
    if (nextDone > prevDone && turn.activeStepStartedAt) {
      turn.completedStepDurations.push(Math.max(500, now - turn.activeStepStartedAt));
      turn.activeStepStartedAt = now;
    } else if (!turn.activeStepStartedAt && normalized.some((s) => s.status === "in_progress")) {
      turn.activeStepStartedAt = now;
    }
    turn.stepsList = normalized;
  }

  #realProgress(turn) {
    if (!turn.stepsList.length) return null;
    const done = turn.stepsList.filter((s) => s.status === "done").length;
    return Math.min(0.99, done / turn.stepsList.length);
  }

  #out(id, turn, rest) {
    return {
      id,
      project: turn.project,
      tokens: turn.tokens || null,
      details: this.#details(turn),
      ...rest,
    };
  }

  #newTurn(id, prompt, model, project, now = Date.now()) {
    const turn = {
      startedAt: now,
      prompt: prompt ? cleanLine(prompt, 240) : "",
      model: model || "Gemini 4 Argon (f3.8)",
      project: project || "",
      steps: 0,
      tokens: 0,
      outputTokens: 0,
      files: new Set(),
      errors: 0,
      subagents: 0,
      label: "Thinking…",
      actionDetail: "",
      backgroundRunning: false,
      stepsList: [],
      activeStepStartedAt: null,
      completedStepDurations: [],
      telemetry: createTurnTelemetry(now),
    };
    this.#turns.set(id, turn);
    return turn;
  }

  #turn(id, saved, now = Date.now()) {
    return this.#turns.get(id) ?? this.#newTurn(id, "", saved.model, saved.project, now);
  }

  #details(turn) {
    const stepsList = turn.stepsList;
    const done = stepsList.filter((s) => s.status === "done").length;
    const current = stepsList.find((s) => s.status === "in_progress");
    const remainingSteps = stepsList.filter((s) => s.status !== "done").map((s) => s.title);
    const telem = summarizeTelemetry(turn.telemetry);

    return {
      prompt: turn.prompt,
      model: turn.model,
      startedAt: turn.startedAt,
      steps: turn.steps,
      files: turn.files.size,
      errors: turn.errors,
      subagents: turn.subagents,
      actionDetail: turn.actionDetail || "",
      progressKind: stepsList.length ? "exact" : "indeterminate",
      stepDurationsMs: [...turn.completedStepDurations],
      stepsList: [...stepsList],
      remainingSteps,
      step: stepsList.length
        ? {
            index: Math.min(done + 1, stepsList.length),
            done,
            count: stepsList.length,
            name: current ? current.title : "",
            progress: null,
            startedAt: turn.activeStepStartedAt,
          }
        : null,
      ...telem,
    };
  }

  #describeTool(name, args) {
    const rawPath = args.Path ?? args.TargetFile ?? args.AbsolutePath ?? args.DirectoryPath ?? "";
    const file = basename(rawPath);
    switch (name) {
      case "edit_file":
      case "multi_edit":
      case "replace_file_content":
      case "multi_replace_file_content":
        return { label: `Editing ${file || "file"}`, detail: rawPath };
      case "write_file":
      case "write_to_file":
        return { label: `Writing ${file || "file"}`, detail: rawPath };
      case "read_file":
      case "view_file":
      case "view_file_outline":
      case "view_code_item":
        return { label: `Reading ${file || "file"}`, detail: rawPath };
      case "run_command":
        return {
          label: args.toolSummary ? cleanLine(args.toolSummary, 100) : `Running: ${cleanLine(args.CommandLine ?? "", 100)}`,
          detail: cleanLine(args.CommandLine ?? "", 160),
        };
      case "grep_search":
        return { label: `Searching “${cleanLine(args.Query ?? "", 60)}”`, detail: args.Query ?? "" };
      case "list_dir":
      case "find_by_name":
        return { label: `Exploring ${file || "folder"}`, detail: rawPath };
      case "search_web":
      case "read_url_content":
        return { label: `Searching: ${cleanLine(args.query ?? args.Url ?? "", 80)}`, detail: args.query ?? args.Url ?? "" };
      case "invoke_subagent":
        return { label: `Delegating: ${cleanLine(args.Role ?? args.TypeName ?? "subagent", 80)}`, detail: args.Role ?? "" };
      case "call_mcp_tool":
        return { label: `Using ${args.ServerName ?? args.ToolName ?? "MCP"}`, detail: `${args.ServerName ?? ""}:${args.ToolName ?? ""}` };
      case "update_steps":
        return { label: "Updating execution plan", detail: `${args.steps?.length ?? 0} steps` };
      default:
        return { label: args.toolSummary ? cleanLine(args.toolSummary, 100) : name ? `Using ${name}` : "Working…", detail: "" };
    }
  }
}

export function formatModelName(raw) {
  if (!raw) return "Gemini 4 Argon (f3.8)";
  const cleaned = String(raw).trim().replace(/\s*\((Medium|High|Low)\)$/i, "").trim();
  const lower = cleaned.toLowerCase();
  if (lower === "f3.8" || lower === "gemini 4 argon" || lower === "gemini-4-argon" || lower === "gemini 4 argon (f3.8)") {
    return "Gemini 4 Argon (f3.8)";
  }
  if (lower === "gemini 3.8 flash" || lower === "gemini-3.8-flash" || lower === "f3.8-flash" || lower === "f3.8 flash") {
    return "Gemini 3.8 Flash";
  }
  if (lower === "gemini 3.5 flash" || lower === "gemini-3.5-flash") return "Gemini 3.5 Flash";
  if (lower === "gemini 2.5 flash" || lower === "gemini-2.5-flash") return "Gemini 2.5 Flash";
  if (lower === "gemini 2.5 pro" || lower === "gemini-2.5-pro") return "Gemini 2.5 Pro";
  return cleaned;
}

function extractTag(text, tag) {
  const m = text.match(new RegExp(`<${tag}>\\s*([\\s\\S]*?)\\s*<\\/${tag}>`, "i"));
  return m ? m[1].trim() : "";
}

function extractModelSelection(text) {
  const m = text.match(/setting `Model Selection` from .+? to (.+?)(?:\.\s|\.?$|\r|\n)/im);
  if (!m) return null;
  const val = m[1].replace(/`/g, "").trim();
  return val && val.toLowerCase() !== "none" ? formatModelName(val) : null;
}

function extractProjectFromMetadata(text) {
  const meta = extractTag(text, "ADDITIONAL_METADATA");
  if (!meta) return "";
  const docMatch =
    meta.match(/(?:Active Document|-\s*)([A-Za-z]:[\\/][^\r\n(]+)/) ??
    meta.match(/(?:Active Document:?|-)[ \t]+(\/[^\r\n(]+)/);
  return docMatch ? inferProjectFromPath(docMatch[1].trim()) : "";
}

function inferProjectFromPath(path) {
  const parts = String(path).split(/[\\/]/).filter(Boolean);
  const devIdx = parts.findIndex((p) => /^(dev|projects|repos|workspace|workspaces)$/i.test(p));
  if (devIdx >= 0 && parts[devIdx + 1]) return parts[devIdx + 1];
  return parts.length >= 2 ? parts[parts.length - 2] : parts[0] ?? "";
}

function parseArgs(rawArgs) {
  if (!rawArgs || typeof rawArgs !== "object") return {};
  const out = {};
  for (const [k, v] of Object.entries(rawArgs)) {
    if (typeof v === "string" && ((v.startsWith('"') && v.endsWith('"')) || (v.startsWith("[") && v.endsWith("]")) || (v.startsWith("{") && v.endsWith("}")))) {
      try {
        out[k] = JSON.parse(v);
        continue;
      } catch {
        // keep raw string
      }
    }
    out[k] = v;
  }
  return out;
}

function basename(path) {
  return path ? String(path).split(/[\\/]/).filter(Boolean).pop() : "";
}

function cleanLine(text, max = 120) {
  const line = String(text ?? "").replace(/\s+/g, " ").trim();
  return line.length > max ? `${line.slice(0, max - 1)}…` : line;
}
