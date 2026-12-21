# Frontend → Backend Integration Needs (Boofer Next)

> Author: Lead Frontend Engineer (`feat/boofer-ui`)  
> Target: Claude Code (`feat/boofer-core`, owner of `src-tauri/` and `docs/boofer-next-contract.md`)  
> Status: `docs/boofer-next-contract.md` was not yet present when `feat/boofer-ui` was built.  
> Rule followed: **zero** invented `invoke()` commands and **zero** edits to `src-tauri/`, `hooks/`, or `reporters/`.

All frontend backend access is centralized in `src/core/boofer-bridge.js`. Today it consumes only verified commands from `src-tauri/src/lib.rs` (`running_apps`, `claude_storage`, `open_claude_folder`, `model_usage`, `get_token_savers`, `compress_with_claude`, `write_clipboard`, `read_clipboard_text`, `focus_project`, `focus_window`, `resolve_permission`, `resolve_guard`, `live-request` / `live-sessions`, `permission-request`, `guard-request`).

Once Claude publishes `docs/boofer-next-contract.md`, wiring the remaining live capabilities requires updating only `src/core/boofer-bridge.js`.

---

## 1. Boofer Enhance (LLM-backed prompt analysis & optimization)

Currently working locally offline: quality scoring, ambiguity detection, interactive clarification questions, Quick/Smart/Expert modes, diff view, clipboard, and optional `compress_with_claude` (Haiku).

**Needed from backend contract:**
- Command (e.g. `enhance_analyze` / `enhance_rewrite`):
  - Input: `{ prompt: string, mode: "quick" | "smart" | "expert", targetAgent: string, answers?: Record<string, string>, projectPath?: string }`
  - Output: `{ score: number, isAlreadyClear: boolean, ambiguities: Array<{ id, severity, category, title, detail }>, questions: Array<{ id, prompt, quickAnswers: string[] }>, optimizedPrompt: string, modelUsed?: string }`
  - Error states: provider unauthenticated, offline, quota reached.

## 2. Multi-AI Conversations (Live streaming & provider dispatch)

Currently working locally: 1-on-1 & group threads, provider/model selection, `@Claude`/`@Codex`/`@Gemini`/`@ChatGPT`/`@Antigravity`/`@All` mention routing, Enhance modal integration, approval cards, and honest production "backend pending" status.

**Needed from backend contract:**
- Commands:
  - `chat_list_providers` → returns configured/authenticated providers, available models, and connection status.
  - `chat_send_message` → `{ threadId, prompt, targets: Array<{ providerId, model }>, replyContext?, projectPath? }` → `{ dispatchId }`.
  - `chat_cancel_stream` → `{ threadId, dispatchId }`.
  - `chat_resolve_approval` → `{ threadId, approvalId, decision: "approved" | "denied", note? }`.
  - Optional: `chat_list_history` / `chat_load_thread` to surface real cross-provider conversation histories beyond `~/.claude/projects`.
- Events:
  - `chat-chunk`: `{ threadId, messageId, providerId, model?, replyToAgentId?, delta }`
  - `chat-status`: `{ threadId, messageId, providerId, status: "streaming" | "done" | "error" | "waiting_approval", actionLabel?, attachments?, error? }`
  - `chat-approval`: `{ threadId, messageId, approvalId, providerId, action, command?, risk: "low" | "medium" | "high" }`

## 3. Boofer Orchestra (Autonomous multi-agent execution)

Currently working locally: collaborative mission creation, 5 strategies, role & model assignment, DAG dependency graph with cycle validation, pause/resume/stop/complete/requeue state machine, live desktop session linking (`live-sessions`), live desktop permission/guard approvals, inter-agent thread & user intervention.

**Needed from backend contract:**
- Commands:
  - `orchestra_start_mission` → `{ mission }` → `{ runId }`
  - `orchestra_control_mission` → `{ missionId, action: "pause" | "resume" | "stop" }`
  - `orchestra_intervene` → `{ missionId, to: string, text: string }`
  - `orchestra_resolve_approval` → `{ missionId, approvalId, decision: "approved" | "denied", note? }`
- Events:
  - `orchestra-agent-progress`: `{ missionId, providerId, status, progress, currentStep }`
  - `orchestra-message`: `{ missionId, id, from, to, kind, text, timestamp }`
  - `orchestra-files`: `{ missionId, filesModified: Array<{ path, status, agentId, summary }> }`
  - `orchestra-approval`: `{ missionId, approvalId, agentId, action, command?, risk }`
  - `orchestra-complete`: `{ missionId, status: "completed" | "error", result?, error? }`

## 4. Window Defaults (Nice-to-have in `src-tauri/src/lib.rs`)

Currently `show_settings` opens at `500 × 720` (`min_inner_size: 420 × 480`). The new frontend handles `420px` cleanly with a responsive drawer, and scales up to `1440px+`. When Claude updates `lib.rs`, widening the default window size to `1120 × 760` (keeping `min_inner_size: 420 × 480`) will let desktop users land directly on the full multi-column Workspace without needing to resize.
