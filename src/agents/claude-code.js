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

const EDIT_TOOLS = new Set(["Edit", "MultiEdit", "Write", "NotebookEdit"]);

/**
 * Claude Code adapter (receives hook events at POST /event/claude-code).
 *
 * Strict truthfulness policy:
 * - Real progress is reported ONLY when Claude exposes an explicit TodoWrite
 *   plan (`completed / total`).
 * - Without a todo plan, `progress` is `null` (`progressKind: "indeterminate"`)
 *   so Boofer never displays an artificial percentage.
 * - Captures real per-tool latencies (PreToolUse → PostToolUse), modified files,
 *   full current action details, and remaining steps.
 */
export class ClaudeCodeAdapter extends AgentAdapter {
  source = "claude-code";
  name = "Claude Code";
  color = "#D97757";

  #turns = new Map();

  normalize(p) {
    const id = p?.session_id;
    const project = basename(p?.cwd);
    if (!id || project === "booffer-compress") return null;
    const out = (turn, rest) => ({ id, project, details: this.#details(turn), ...rest });

    switch (p.hook_event_name) {
      case "UserPromptSubmit": {
        const turn = this.#newTurn(id, p.prompt);
        return out(turn, { state: State.THINKING, label: turn.label, progress: null });
      }
      case "PreToolUse": {
        const turn = this.#turn(id);
        turn.compact = null;
        turn.steps++;
        const now = Date.now();
        if (p.tool_name === "TodoWrite" && Array.isArray(p.tool_input?.todos)) {
          turn.todos = p.tool_input.todos;
          this.#trackTask(turn, now);
        }
        const file = p.tool_input?.file_path ?? p.tool_input?.notebook_path ?? "";
        if (EDIT_TOOLS.has(p.tool_name) && file) {
          turn.files.add(file);
          recordModifiedFile(turn.telemetry, file, p.tool_name === "Write" ? "write" : "edit", now);
        }
        const desc = this.#describe(p.tool_name, p.tool_input ?? {}, turn);
        turn.label = desc.label;
        turn.actionDetail = desc.detail;
        beginToolAction(turn.telemetry, {
          tool: p.tool_name || "Tool",
          label: desc.label,
          detail: desc.detail,
          file,
          now,
        });
        return out(turn, { state: State.TOOL, label: turn.label, progress: this.#realProgress(turn) });
      }
      case "PostToolUse": {
        const turn = this.#turn(id);
        finishToolAction(turn.telemetry, { status: "done", now: Date.now() });
        return out(turn, { state: State.THINKING, label: turn.label, progress: this.#realProgress(turn) });
      }
      case "PostToolUseFailure": {
        const turn = this.#turn(id);
        turn.errors++;
        const failLabel = `Failed: ${turn.label}`;
        finishToolAction(turn.telemetry, { status: "error", errorLabel: failLabel, now: Date.now() });
        return out(turn, { state: State.THINKING, label: failLabel, progress: this.#realProgress(turn) });
      }
      case "SubagentStart":
      case "SubagentStop": {
        const turn = this.#turn(id);
        turn.subagents = Math.max(0, turn.subagents + (p.hook_event_name === "SubagentStart" ? 1 : -1));
        return out(turn, { state: State.THINKING, label: turn.label, progress: this.#realProgress(turn) });
      }
      case "Notification": {
        if (p.notification_type === "idle_prompt" || /waiting for your input/i.test(p.message ?? "")) return null;
        return out(this.#turn(id), { state: State.ATTENTION, label: p.message ? cleanLine(p.message, 120) : "Needs your attention" });
      }
      case "PreCompact": {
        const turn = this.#turn(id);
        if (p.trigger !== "auto") turn.compactOnly = true;
        turn.compact = { startedAt: Date.now(), trigger: p.trigger === "auto" ? "auto" : "manual" };
        return out(turn, { state: State.COMPACTING, label: "Compacting the context…", progress: this.#realProgress(turn) });
      }
      case "SessionStart": {
        const turn = this.#turns.get(id);
        if (p.source !== "compact" || !turn?.compact) return null;
        const took = duration(Date.now() - turn.compact.startedAt);
        turn.compact = null;
        if (turn.compactOnly) {
          this.#turns.delete(id);
          return out(turn, { state: State.DONE, headline: "Context compacted!", label: `Compacted in ${took}` });
        }
        turn.label = `Context compacted in ${took}, resuming…`;
        return out(turn, { state: State.THINKING, label: turn.label, progress: this.#realProgress(turn) });
      }
      case "Stop": {
        const turn = this.#turn(id);
        finishToolAction(turn.telemetry, { status: "done", now: Date.now() });
        this.#turns.delete(id);
        return out(turn, {
          state: State.DONE,
          headline: `${project || this.name} a fini !`,
          label: `Done in ${duration(Date.now() - turn.startedAt)}`,
        });
      }
      case "SessionEnd":
        this.#turns.delete(id);
        return { id, state: State.IDLE };
      default:
        return null;
    }
  }

  #newTurn(id, prompt) {
    const now = Date.now();
    const turn = {
      startedAt: now,
      prompt: prompt ? cleanLine(prompt, 240) : "",
      steps: 0,
      todos: null,
      files: new Set(),
      errors: 0,
      subagents: 0,
      label: "Thinking…",
      actionDetail: "",
      task: null, // { key, startedAt }
      completedStepDurations: [], // real durations (ms) of completed todo items
      telemetry: createTurnTelemetry(now),
    };
    this.#turns.set(id, turn);
    return turn;
  }

  #turn(id) {
    return this.#turns.get(id) ?? this.#newTurn(id, "");
  }

  #trackTask(turn, now) {
    const current = turn.todos.find((t) => t.status === "in_progress");
    const key = current ? (current.content ?? current.activeForm) : null;
    if (key !== turn.task?.key) {
      if (turn.task?.startedAt) {
        const prevTodo = turn.todos.find((t) => (t.content ?? t.activeForm) === turn.task.key);
        if (prevTodo?.status === "completed") {
          turn.completedStepDurations.push(Math.max(500, now - turn.task.startedAt));
        }
      }
      turn.task = key ? { key, startedAt: now } : null;
    }
  }

  #realProgress(turn) {
    if (!turn.todos?.length) return null;
    const done = turn.todos.filter((t) => t.status === "completed").length;
    return Math.min(0.99, done / turn.todos.length);
  }

  #details(turn) {
    const todos = turn.todos ?? [];
    const done = todos.filter((t) => t.status === "completed").length;
    const current = todos.find((t) => t.status === "in_progress");
    const stepsList = todos.map((t) => ({
      title: cleanLine(t.activeForm ?? t.content ?? "Step", 140),
      status: t.status === "completed" ? "done" : t.status === "in_progress" ? "in_progress" : "pending",
    }));
    const remainingSteps = stepsList.filter((s) => s.status !== "done").map((s) => s.title);
    const telem = summarizeTelemetry(turn.telemetry);

    return {
      prompt: turn.prompt,
      startedAt: turn.startedAt,
      compact: turn.compact ?? null,
      compactOnly: Boolean(turn.compactOnly),
      steps: turn.steps,
      files: turn.files.size,
      errors: turn.errors,
      subagents: turn.subagents,
      actionDetail: turn.actionDetail || "",
      progressKind: todos.length ? "exact" : "indeterminate",
      stepDurationsMs: [...turn.completedStepDurations],
      stepsList,
      remainingSteps,
      step: todos.length
        ? {
            index: Math.min(done + 1, todos.length),
            done,
            count: todos.length,
            name: current ? cleanLine(current.activeForm ?? current.content, 120) : "",
            progress: null, // intra-step progress is never fabricated
            startedAt: turn.task?.startedAt ?? null,
          }
        : null,
      ...telem,
    };
  }

  #describe(tool, input, turn) {
    const rawPath = input.file_path ?? input.notebook_path ?? "";
    const file = basename(rawPath);
    switch (tool) {
      case "Edit":
      case "MultiEdit":
      case "NotebookEdit":
        return { label: `Editing ${file || "file"}`, detail: rawPath };
      case "Write":
        return { label: `Writing ${file || "file"}`, detail: rawPath };
      case "Read":
        return { label: `Reading ${file || "file"}`, detail: rawPath };
      case "Bash":
      case "PowerShell": {
        const cmd = cleanLine(input.command ?? "", 140);
        return {
          label: input.description ? cleanLine(input.description, 100) : `Running: ${cmd || "command"}`,
          detail: cmd,
        };
      }
      case "Grep":
      case "Glob":
        return {
          label: `Searching “${cleanLine(input.pattern ?? "", 60)}”`,
          detail: input.path ? `${input.pattern ?? ""} in ${input.path}` : (input.pattern ?? ""),
        };
      case "WebSearch":
        return { label: `Searching: ${cleanLine(input.query ?? "", 80)}`, detail: input.query ?? "" };
      case "WebFetch":
        return { label: `Reading ${hostname(input.url)}`, detail: input.url ?? "" };
      case "Agent":
      case "Task":
        return { label: `Delegating: ${cleanLine(input.description ?? "subagent", 90)}`, detail: input.description ?? "" };
      case "TodoWrite": {
        const current = turn.todos?.find((t) => t.status === "in_progress");
        return {
          label: current ? cleanLine(current.activeForm ?? current.content, 100) : "Updating task plan",
          detail: `${turn.todos?.length ?? 0} planned steps`,
        };
      }
      default:
        if (tool?.startsWith("mcp__")) return { label: `Using ${tool.split("__")[1]}`, detail: tool };
        return { label: tool ? `Using ${tool}` : "Working…", detail: "" };
    }
  }
}

function basename(path) {
  return path ? path.split(/[\\/]/).filter(Boolean).pop() : "";
}

function hostname(url) {
  try {
    return new URL(url).hostname;
  } catch {
    return "a web page";
  }
}

function cleanLine(text, max = 120) {
  const line = String(text ?? "").replace(/\s+/g, " ").trim();
  return line.length > max ? `${line.slice(0, max - 1)}…` : line;
}
