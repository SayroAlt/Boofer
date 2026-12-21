# Boofer Next — integration contract (v1.0.1)

The shared reference between the backend (`src-tauri/`, owner: Claude) and the
frontend (`src/`, HTML pages, styles, owner: Gemini). It covers three features:

- **Boofer Enhance**: analyses a prompt and rebuilds it for a target AI.
- **Boofer Orchestra**: runs missions across several real AI agents.
- **Boofer Workspace**: conversations with agents, history, search, approvals.

Everything here is **frozen for v1**. A change to a name, a type, a state or an
error code needs explicit coordination: open a section in the "Change log" at the
end of this file, bump the version, and wait for the other side to acknowledge.
Additions (a new optional field, a new event, a new command) are allowed in a minor
version as long as existing callers keep working.

Nothing in this contract replaces what Boofer already does: the `agent-event`,
`permission-request`, `guard-request` events and every existing command keep their
current behaviour.

---

## 1. Conventions

| Topic | Rule |
| --- | --- |
| Transport | Tauri 2 `invoke` for requests, Tauri events (`listen`) for pushes. |
| Field names | `camelCase` in every JSON object. Enum values are `camelCase` strings. |
| Command names | `snake_case`, as listed in section 3. Arguments are passed as named keys (Tauri converts them). |
| Optional fields | **Always present**. A missing value is `null`, never an absent key. Empty lists are `[]`. |
| IDs | Opaque strings with a prefix: `conv_`, `msg_`, `run_`, `mis_`, `agt_`, `bus_`, `apr_`, `imp_`. Never parse them. |
| Times | Unix epoch **milliseconds** (`number`). Durations are named `…Ms` or `…Sec`. |
| Money | US dollars as `number` (`costUsd`). `null` means "unknown", never "free". |
| Tokens | Integers. `null` means "the connector does not report it". |
| Text | UTF-8, Markdown allowed in agent messages. The frontend must render it as untrusted (no raw HTML). |
| Errors | Every command rejects with a `BooferError` object (section 7), never a bare string. |

Calling from the frontend:

```js
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

const result = await invoke("enhance_run", { request: { text, mode: "smart", target: { family: "claude", model: null, connectorId: null }, answers: [], provider: "auto", context: null } });
const stop = await listen("next:message-delta", ({ payload }) => { /* payload: MessageDelta */ });
```

```js
try { await invoke("conversation_send", { request }); }
catch (err) { /* err is a BooferError: err.code, err.message, err.details */ }
```

---

## 2. Feature detection

### `next_contract_info() → ContractInfo`

Call once at startup. `features` lists what this build implements; hide UI for a
feature that is not listed instead of showing an error.

```json ContractInfo
{
  "version": "1.0.1",
  "features": ["enhance", "enhanceAi", "orchestra", "workspace", "import", "approvals", "export", "search"]
}
```

---

## 3. Commands

All commands are `async` and may take time; none blocks the UI thread.

### 3.1 Connectors and models

| Command | Arguments | Returns |
| --- | --- | --- |
| `connectors_list` | — | `ConnectorInfo[]` (cached detection, instant) |
| `connectors_refresh` | — | `ConnectorInfo[]` (detects again: runs `--version`, pings local servers; ~1–5 s) |
| `connector_configure` | `id: string`, `config: ConnectorConfig` | `ConnectorInfo` |
| `models_list` | `connectorId: string \| null` | `ModelInfo[]` (all connectors when `null`) |

### 3.2 Enhance

| Command | Arguments | Returns |
| --- | --- | --- |
| `enhance_analyze` | `request: EnhanceRequest` | `EnhanceAnalysis` (local, instant, never calls an AI) |
| `enhance_run` | `request: EnhanceRequest` | `EnhanceResult` |
| `enhance_providers` | — | `EnhanceProviderInfo[]` |

### 3.3 Orchestra

| Command | Arguments | Returns |
| --- | --- | --- |
| `orchestra_create_run` | `spec: RunSpec` | `Run` (status `draft`) |
| `orchestra_start_run` | `runId: string` | `Run` |
| `orchestra_pause_run` | `runId: string` | `Run` (running turns finish, no new turn starts) |
| `orchestra_resume_run` | `runId: string` | `Run` (also resumes `interrupted` and limit-stopped runs) |
| `orchestra_cancel_run` | `runId: string` | `Run` (running agent processes are stopped) |
| `orchestra_update_limits` | `runId: string`, `limits: RunLimits` | `Run` |
| `orchestra_get_run` | `runId: string` | `RunDetail` |
| `orchestra_list_runs` | `filter: RunFilter` | `Run[]` (newest first) |
| `orchestra_post_message` | `runId: string`, `to: string`, `text: string` | `BusMessage` (the user talks to an agent, or `"all"`) |
| `orchestra_submit_handoff` | `runId: string`, `missionId: string`, `result: string` | `Mission` (result of a mission done by hand, see 5.4) |
| `orchestra_delete_run` | `runId: string` | `null` (only when not running) |

### 3.4 Workspace

| Command | Arguments | Returns |
| --- | --- | --- |
| `conversations_list` | `filter: ConversationFilter` | `ConversationPage` |
| `conversation_get` | `id: string`, `before: number \| null`, `limit: number \| null` | `ConversationDetail` (messages oldest first; `before` = a `seq` for paging back) |
| `conversation_create` | `request: ConversationCreate` | `Conversation` |
| `conversation_send` | `request: SendRequest` | `SendAccepted` (the replies arrive as events) |
| `conversation_cancel` | `id: string` | `null` (stops every running turn of that conversation) |
| `conversation_update` | `id: string`, `patch: ConversationPatch` | `Conversation` (rename, archive, pin, participants) |
| `conversation_delete` | `id: string` | `null` (native: deleted; imported/external: removed from Boofer only, the original files are never touched) |
| `conversation_export` | `id: string`, `format: "markdown" \| "json"`, `save: boolean` | `ExportResult` |
| `conversations_search` | `query: string`, `limit: number \| null` | `SearchHit[]` |
| `sessions_scan` | — | `ImportCandidate[]` (local sessions of installed agents that can be imported) |
| `sessions_import` | `candidateId: string` | `Conversation` (kind `imported`) |
| `conversation_add_link` | `request: LinkCreate` | `Conversation` (kind `external`) |
| `conversation_open_external` | `id: string` | `null` (opens the link in the browser) |

### 3.5 Approvals

| Command | Arguments | Returns |
| --- | --- | --- |
| `approvals_list` | — | `Approval[]` (pending only) |
| `approvals_resolve` | `id: string`, `decision: "allow" \| "deny"`, `note: string \| null` | `Approval` |

### 3.6 Settings

| Command | Arguments | Returns |
| --- | --- | --- |
| `next_config_get` | — | `NextConfig` |
| `next_config_set` | `config: NextConfig` | `NextConfig` (validated and clamped) |

---

## 4. Events

Event names are prefixed `next:`. Payloads are objects. The frontend must tolerate
events about objects it has not loaded yet (fetch them, or ignore them).

| Event | Payload | When |
| --- | --- | --- |
| `next:connectors-changed` | `ConnectorInfo[]` | Detection or configuration changed |
| `next:conversation-updated` | `Conversation` | Created, renamed, archived, new message, status change |
| `next:message` | `Message` | A message was created (user, agent placeholder, system) |
| `next:message-delta` | `MessageDelta` | Streamed text for an agent message |
| `next:message-done` | `Message` | The message reached `complete`, `error` or `cancelled` |
| `next:agent-activity` | `AgentActivity` | An agent's live state (thinking, tool, …) |
| `next:run-updated` | `Run` | Any change of a run (status, usage, missions summary) |
| `next:mission-updated` | `Mission` | A mission changed state or got a result |
| `next:bus-message` | `BusMessage` | A message on a run's inter-agent bus |
| `next:approval-requested` | `Approval` | The backend waits for the user's decision |
| `next:approval-resolved` | `Approval` | Decided, expired or cancelled |
| `next:limit-warning` | `LimitWarning` | A run reached 80 % (`warning`) or 100 % (`reached`) of a limit |

Ordering guarantee: for one message, `next:message` comes before any
`next:message-delta`, deltas come in `seq` order, and `next:message-done` comes last.
`MessageDelta.seq` starts at 0 and increases by 1; a gap means an event was missed
and the frontend should reload the message with `conversation_get`.

---

## 5. Data models

TypeScript notation, for reading only. The JSON examples below are checked by the
backend tests against the real Rust types (`src-tauri/src/next/contract_tests.rs`):
an example that no longer matches the code fails the build.

### 5.1 Connectors

```ts
type ConnectorId = "claude-code" | "codex" | "antigravity" | "anthropic-api" | "openai-compatible" | "manual";

type ConnectorKind = "cli" | "api" | "observer" | "manual";

type Capability =
  | "chat"            // can receive a prompt and answer it
  | "stream"          // pushes the answer while it is written (see streaming)
  | "resume"          // can continue a previous session of its own
  | "history"         // its local sessions can be imported
  | "tools"           // runs tools (shell, search…) on its own
  | "fileEdit"        // can modify files in the project
  | "cancel"          // a running turn can be stopped
  | "usage"           // reports token usage
  | "cost"            // reports cost in USD
  | "models"          // the model can be chosen
  | "enhance"         // can be used as an Enhance provider
  | "observe"         // Boofer only watches its sessions, cannot drive it
  | "handoff";        // missions are copied to the user who runs them by hand

type ConnectorStatus =
  | "ready"           // installed and usable
  | "notInstalled"    // the CLI or server was not found
  | "authRequired"    // installed but not signed in / no API key
  | "disabled"        // turned off by the user
  | "error";          // detection failed, see statusDetail

interface ConnectorInfo {
  id: ConnectorId;
  name: string;                 // "Claude Code"
  kind: ConnectorKind;
  status: ConnectorStatus;
  statusDetail: string | null;  // human readable, English
  version: string | null;       // "2.1.284 (Claude Code)"
  capabilities: Capability[];
  streaming: "token" | "message" | "none";
  permissionModes: PermissionMode[]; // what can be requested from it, [] if no tools
  auth: { kind: "cliLogin" | "apiKey" | "none"; configured: boolean; source: "env" | "boofer" | "cli" | null };
  limitations: string[];        // honest list, shown in the UI as-is
  defaultModel: string | null;
  enabled: boolean;
  config: ConnectorConfigView;
}

type PermissionMode =
  | "readOnly"        // may read files and answer; no edits, no commands with side effects
  | "workspaceWrite"; // may edit files inside the project folder; dangerous commands still go through Boofer's Stop! guard

interface ConnectorConfig {           // input of connector_configure
  enabled: boolean;
  baseUrl: string | null;             // openai-compatible only
  defaultModel: string | null;
  apiKey: string | null;              // write-only; "" removes the stored key; null keeps it
}

interface ConnectorConfigView {       // output: the key itself is never returned
  baseUrl: string | null;
  defaultModel: string | null;
  hasStoredKey: boolean;
}

interface ModelInfo {
  id: string;            // value to pass as `model`
  label: string;
  connectorId: ConnectorId;
  source: "api" | "alias" | "config";  // api: listed by the provider; alias: accepted by the CLI; config: from the user's config
  isDefault: boolean;
}
```

Connector matrix (what v1 really does):

| Connector | Kind | Drives the agent | Streaming | Resume | History import | Permission modes | Cost |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `claude-code` | cli | `claude -p --output-format stream-json` | token | `--resume <session>` | `~/.claude/projects/*/*.jsonl` | readOnly (`plan`), workspaceWrite (`acceptEdits`) | yes |
| `codex` | cli | `codex exec --json` | message | `codex exec resume <thread>` | `~/.codex/sessions/**/rollout-*.jsonl` | readOnly (`--sandbox read-only`), workspaceWrite (`--sandbox workspace-write`) | no (tokens only) |
| `antigravity` | observer | no (no supported interface) | none | no | read-only, `~/.gemini/antigravity/brain/*` transcripts | — | no |
| `anthropic-api` | api | Messages API, your key | token | via Boofer's history | — | — (no tools) | estimated from the price table |
| `openai-compatible` | api | `/v1/chat/completions` (Ollama, LM Studio, OpenAI, …) | token | via Boofer's history | — | — (no tools) | no |
| `manual` | manual | the user copies the prompt and pastes the result | none | — | — | — | no |

Boofer never uses `bypassPermissions`, `--dangerously-bypass-approvals-and-sandbox`
or any equivalent. Claude Code runs keep the user's own hooks, so Boofer's existing
approval cards and Stop! guard still apply to them.

```json ConnectorInfo
{
  "id": "claude-code",
  "name": "Claude Code",
  "kind": "cli",
  "status": "ready",
  "statusDetail": null,
  "version": "2.1.284 (Claude Code)",
  "capabilities": ["chat", "stream", "resume", "history", "tools", "fileEdit", "cancel", "usage", "cost", "models", "enhance"],
  "streaming": "token",
  "permissionModes": ["readOnly", "workspaceWrite"],
  "auth": { "kind": "cliLogin", "configured": true, "source": "cli" },
  "limitations": [
    "Runs on your Claude Code account and its plan limits.",
    "Tool permissions it does not have are refused, not asked: Boofer offers to retry with more rights."
  ],
  "defaultModel": null,
  "enabled": true,
  "config": { "baseUrl": null, "defaultModel": null, "hasStoredKey": false }
}
```

```json ModelInfo
{ "id": "sonnet", "label": "Claude Sonnet (latest)", "connectorId": "claude-code", "source": "alias", "isDefault": false }
```

### 5.2 Enhance

```ts
type EnhanceMode =
  | "quick"   // local rewrite only, no questions, < 50 ms
  | "smart"   // analysis + at most 3 blocking questions + rewrite (AI provider if available)
  | "expert"; // full analysis, up to 6 questions, structured rebuild, challenge when needed

type TargetFamily = "claude" | "gpt" | "gemini" | "generic";

interface EnhanceRequest {
  text: string;                        // 1 to 50 000 characters
  mode: EnhanceMode;
  target: { family: TargetFamily; model: string | null; connectorId: ConnectorId | null };
  answers: QuestionAnswer[];           // answers to questions of a previous analysis
  provider: "auto" | "local" | ConnectorId; // auto: best ready AI provider, else local
  context: { project: string | null; files: string[] } | null; // hints only, never read from disk
}

interface QuestionAnswer { questionId: string; answer: string }

type IssueKind = "ambiguity" | "missingInfo" | "conflict" | "unfeasible" | "vague" | "risky" | "tooBroad";

interface EnhanceIssue {
  id: string;                          // stable for the same text: "iss_missing_target"
  kind: IssueKind;
  severity: "info" | "warning" | "blocking";
  message: string;                     // in the prompt's language
  excerpt: string | null;              // the words concerned
}

interface EnhanceQuestion {
  id: string;                          // "q_scope"
  text: string;                        // in the prompt's language
  why: string;                         // one line, in the prompt's language
  kind: "choice" | "text";
  options: string[];                   // [] for "text"
  blocking: boolean;                   // the rewrite would have to guess without it
  defaultAnswer: string | null;        // used when the user skips a non-blocking question
}

interface EnhanceAnalysis {
  language: "fr" | "en" | "es" | "de" | "it" | "pt" | "other";
  register: "formal" | "casual" | "slang" | "telegraphic";
  task: "code" | "debug" | "refactor" | "review" | "explain" | "write" | "translate" | "research" | "data" | "design" | "plan" | "other";
  summary: string;                     // one line: what the user wants, in their language
  scores: { precision: number; context: number; feasibility: number; overall: number }; // 0–100
  issues: EnhanceIssue[];
  questions: EnhanceQuestion[];        // [] in quick mode
  verdict: "ready" | "improvable" | "needsAnswers" | "challenge";
  challenge: string | null;            // set when verdict = "challenge": why the request is a bad idea / impossible, and a better ask
  keyTerms: string[];                  // words the rewrite must keep (files, names, numbers, code)
}

interface EnhanceResult {
  status: "done" | "needsAnswers" | "challenged";
  analysis: EnhanceAnalysis;
  prompt: string | null;               // null when status = "needsAnswers"
  format: "markdown" | "xml" | "plain";// xml for claude, markdown for gpt/gemini/generic, plain in quick mode
  provider: EnhanceProviderUsed;
  validation: IntentValidation | null; // null when prompt is null
  stats: { tokensBefore: number; tokensAfter: number | null; durationMs: number };
}

interface EnhanceProviderUsed {
  id: "local" | ConnectorId;
  model: string | null;
  degraded: boolean;                   // true: an AI provider was asked for and the local engine answered instead
  reason: string | null;               // why it degraded
}

interface IntentValidation {
  preserved: boolean;                  // false: the rewrite was rejected and the local one returned
  intentScore: number;                 // 0–100
  missingTerms: string[];              // key terms the AI rewrite dropped
  addedConstraints: string[];          // constraints in the rewrite that were in neither the text nor the answers
  warnings: string[];
}

interface EnhanceProviderInfo {
  id: "local" | ConnectorId;
  name: string;
  available: boolean;
  detail: string | null;
  costs: "free" | "plan" | "apiKey";   // plan: uses the user's subscription; apiKey: billed by the provider
}
```

Rules the engine follows (the UI can rely on them):

- `quick` never asks questions and never calls an AI.
- `smart` and `expert` return `needsAnswers` only when at least one **blocking**
  question is unanswered. Non-blocking questions are offered with a `defaultAnswer`
  and never stop the rewrite.
- `challenge` is returned when the request is contradictory, impossible as written,
  or would cause obvious harm to the user's own project (for example "delete
  everything and keep everything"). The `challenge` text explains why and proposes a
  better request. A `challenged` result still contains a rewrite of the better
  request when one can be built without guessing; otherwise `prompt` is `null`.
- The rewrite never adds requirements the user did not express or answer. Inferred
  defaults are written as assumptions ("Assume … unless told otherwise") only in
  `expert` mode.
- An AI rewrite that drops a key term, or whose `intentScore` is below 70, is
  rejected; the local rewrite is returned with `validation.preserved = false`.

```json EnhanceRequest
{
  "text": "fix le bug du login stp ça marche pas sur mobile",
  "mode": "smart",
  "target": { "family": "claude", "model": null, "connectorId": "claude-code" },
  "answers": [],
  "provider": "auto",
  "context": { "project": "Boofer", "files": [] }
}
```

```json EnhanceResult
{
  "status": "needsAnswers",
  "analysis": {
    "language": "fr",
    "register": "casual",
    "task": "debug",
    "summary": "Corriger un bug de connexion qui se produit sur mobile.",
    "scores": { "precision": 35, "context": 20, "feasibility": 80, "overall": 42 },
    "issues": [
      { "id": "iss_missing_symptom", "kind": "missingInfo", "severity": "blocking", "message": "Le symptôme n'est pas décrit : erreur affichée, page blanche, redirection ?", "excerpt": "ça marche pas" },
      { "id": "iss_missing_location", "kind": "missingInfo", "severity": "warning", "message": "Aucun fichier ou composant n'est cité.", "excerpt": null }
    ],
    "questions": [
      { "id": "q_symptom", "text": "Que se passe-t-il exactement sur mobile ?", "why": "Sans symptôme, l'agent devra deviner la cause.", "kind": "text", "options": [], "blocking": true, "defaultAnswer": null },
      { "id": "q_platform", "text": "Sur quelle plateforme ?", "why": "Le correctif peut dépendre du navigateur.", "kind": "choice", "options": ["iOS Safari", "Android Chrome", "Les deux", "Je ne sais pas"], "blocking": false, "defaultAnswer": "Je ne sais pas" }
    ],
    "verdict": "needsAnswers",
    "challenge": null,
    "keyTerms": ["login", "mobile"]
  },
  "prompt": null,
  "format": "xml",
  "provider": { "id": "local", "model": null, "degraded": false, "reason": null },
  "validation": null,
  "stats": { "tokensBefore": 13, "tokensAfter": null, "durationMs": 4 }
}
```

```json EnhanceProviderInfo
{ "id": "claude-code", "name": "Claude Code (Haiku)", "available": true, "detail": null, "costs": "plan" }
```

### 5.3 Sessions and agent activity

An **agent session** is one agent working inside a conversation or a run. Its state
uses the same vocabulary as the ghost (`src/core/states.js`) plus three states the
ghost does not need:

```ts
type SessionState =
  | "idle" | "thinking" | "tool" | "streaming" | "compacting" | "attention" | "done" | "error" // same as states.js
  | "starting"      // process launched, nothing received yet
  | "cancelled"     // stopped by the user or by a limit
  | "interrupted";  // Boofer closed while it was working; resumable when the connector has "resume"

interface AgentActivity {
  conversationId: string | null;
  runId: string | null;
  missionId: string | null;
  participantId: string;     // alias in the conversation / agent id in the run
  connectorId: ConnectorId;
  state: SessionState;
  detail: string | null;     // "Editing src/pet.rs", "Running: npm test"
  tool: string | null;       // "Edit", "Bash", "command_execution"
  at: number;
}
```

```json AgentActivity
{
  "conversationId": null,
  "runId": "run_01JFG8K2M3",
  "missionId": "mis_01JFG8K2N0",
  "participantId": "agt_builder",
  "connectorId": "codex",
  "state": "tool",
  "detail": "Running: cargo test",
  "tool": "command_execution",
  "at": 1797871234567
}
```

### 5.4 Orchestra

```ts
type RunMode =
  | "sequential"  // missions one after the other, in order, each receiving the results it depends on
  | "parallel"    // every mission whose dependencies are done starts, up to maxParallel, without file overlap
  | "debate"      // every agent answers the goal; then rounds where each sees the others' positions; the judge concludes
  | "review"      // the author agent produces, reviewers critique, the author revises, until approved or maxIterations
  | "supervisor"; // the supervisor plans missions (JSON), Boofer checks and runs them, the supervisor checks results

type RunStatus =
  | "draft" | "running" | "paused"
  | "waitingApproval"   // at least one approval is pending; other work continues where possible
  | "completed" | "failed" | "cancelled"
  | "interrupted";      // Boofer closed during the run

type MissionStatus =
  | "blocked"           // a dependency is not done
  | "queued"            // can start
  | "running"
  | "waitingApproval"
  | "waitingHandoff"    // a manual / observer agent: the user runs it by hand and submits the result
  | "done" | "failed" | "cancelled" | "skipped"
  | "interrupted";

type ContextShare =
  | "isolated"   // the mission prompt + results of its own dependencies
  | "summaries"  // + the run goal + a short summary of every finished mission (default)
  | "full";      // + every bus message addressed to this agent or to "all"

interface AgentSpec {
  id: string | null;            // given by the client ("builder") or generated; unique in the run
  role: string;                 // free text: "builder", "reviewer", "judge", "supervisor"
  connectorId: ConnectorId;
  model: string | null;
  permission: PermissionMode;   // must be in the connector's permissionModes (ignored for api/manual)
  instructions: string | null;  // appended to every prompt of this agent
}

interface MissionSpec {
  key: string;                  // client key, unique in the spec, used by dependsOn
  title: string;
  prompt: string;
  agentId: string | null;       // null: assigned by the mode (supervisor plans, others round-robin)
  dependsOn: string[];          // keys of other missions
  files: string[];              // paths or globs this mission expects to change, relative to the project
}

interface RunLimits {
  maxDurationSec: number | null;   // whole run, wall clock
  turnTimeoutSec: number;          // one agent turn; default 900
  maxTokens: number | null;        // input + output, all agents
  maxIterations: number;           // agent turns in total; default 20; also bounds debate rounds and review loops
  maxCostUsd: number | null;       // only connectors with "cost" count; others are tracked in tokens
  maxParallel: number;             // default 2, max 6
}

interface RunSpec {
  title: string;
  goal: string;
  mode: RunMode;
  projectPath: string;            // absolute; agents run with this working directory
  agents: AgentSpec[];            // 1–8
  missions: MissionSpec[];        // required for sequential/parallel; optional for debate/review (built from goal); ignored for supervisor
  limits: RunLimits;
  contextShare: ContextShare;
  enhancePrompts: boolean;        // run Enhance (smart, local provider) on each mission prompt before sending
}

interface RunUsage {
  inputTokens: number;
  outputTokens: number;
  costUsd: number | null;          // sum of what connectors with "cost" reported
  iterations: number;              // agent turns started
  elapsedMs: number;
}

interface Run {
  id: string;
  title: string;
  goal: string;
  mode: RunMode;
  status: RunStatus;
  statusReason: string | null;     // "Limit reached: maxTokens", "Cancelled by you", error text
  projectPath: string;
  agents: Agent[];
  missionCounts: { total: number; done: number; running: number; failed: number; waiting: number };
  limits: RunLimits;
  usage: RunUsage;
  contextShare: ContextShare;
  conversationId: string;          // every run has a conversation (kind "native") holding its transcript
  createdAt: number;
  startedAt: number | null;
  endedAt: number | null;
}

interface Agent extends AgentSpec {
  id: string;
  state: SessionState;
  externalSessionId: string | null; // Claude session id / Codex thread id, when known
}

interface Mission {
  id: string;
  runId: string;
  key: string;
  title: string;
  prompt: string;
  agentId: string | null;
  dependsOn: string[];             // mission ids
  files: string[];
  status: MissionStatus;
  attempt: number;                 // 1 for the first try
  result: string | null;           // the agent's final answer
  changedFiles: string[];          // from git status before/after, when the project is a git repository
  error: BooferError | null;
  startedAt: number | null;
  endedAt: number | null;
}

interface RunDetail {
  run: Run;
  missions: Mission[];
  bus: BusMessage[];               // oldest first, last 500
  approvals: Approval[];           // pending ones of this run
}

interface BusMessage {
  id: string;
  runId: string;
  from: string;                    // agent id, "user" or "boofer"
  to: string;                      // agent id or "all"
  kind: "task" | "result" | "critique" | "verdict" | "plan" | "note" | "question" | "system";
  text: string;
  missionId: string | null;
  at: number;
}

interface RunFilter { status: RunStatus[] | null; limit: number | null }

interface LimitWarning {
  runId: string;
  limit: "maxDurationSec" | "maxTokens" | "maxIterations" | "maxCostUsd";
  level: "warning" | "reached";
  used: number;
  max: number;
}
```

Behaviour the UI can rely on:

- **Dependencies** are checked at `orchestra_create_run`: unknown keys and cycles are
  rejected (`E_DEPENDENCY_CYCLE`, `E_INVALID_INPUT`). A failed mission marks the
  missions depending on it `skipped`.
- **File coordination**: two missions whose `files` overlap never run at the same
  time. After each mission, files it changed that another *running* mission declared
  raise an approval of kind `fileConflict`.
- **Agent mentions**: when an agent writes `@<agentId>` in its answer, the text is
  posted on the bus to that agent (kind `note`) and is part of its next prompt when
  `contextShare` is not `isolated`.
- **Limits**: at 80 % a `next:limit-warning` (`warning`) is sent. At 100 % no new turn
  starts, running turns are stopped, the run goes `paused` with `statusReason`
  `"Limit reached: <name>"`. Raise the limit with `orchestra_update_limits`, then
  `orchestra_resume_run`.
- **Interruption**: if Boofer closes, running runs become `interrupted` at the next
  start. `orchestra_resume_run` restarts their interrupted missions; connectors with
  `resume` continue their own session, the others start the mission again
  (`attempt` + 1).
- **Handoff** (`manual`, `antigravity`): the mission goes `waitingHandoff`; the UI
  shows the prompt (it is in `Mission.prompt`, already with its context) for the user
  to copy, then calls `orchestra_submit_handoff` with what the agent produced.
- **Permission**: a mission whose agent was refused a tool by its connector (Claude
  Code reports refused tools) raises an approval `permissionEscalation`. *Allow*
  re-runs the turn with `workspaceWrite`; *Deny* finishes the mission with what it has.
- **Supervisor plan format**: the supervisor is asked to answer with a JSON block
  `{"missions":[{"key","title","prompt","agentId","dependsOn","files"}]}`. An invalid
  plan is sent back once with the validation error; a second invalid plan fails the run.
- **Review verdict**: reviewers end with a line `VERDICT: APPROVED` or
  `VERDICT: CHANGES_REQUESTED`. Anything else counts as changes requested.

```json RunSpec
{
  "title": "Add CSV export",
  "goal": "Let users export the Today page as CSV.",
  "mode": "review",
  "projectPath": "E:\\Dev\\Boofer",
  "agents": [
    { "id": "author", "role": "builder", "connectorId": "claude-code", "model": "sonnet", "permission": "workspaceWrite", "instructions": null },
    { "id": "reviewer", "role": "reviewer", "connectorId": "codex", "model": null, "permission": "readOnly", "instructions": "Focus on edge cases and tests." }
  ],
  "missions": [
    { "key": "export", "title": "CSV export of the Today page", "prompt": "Add a CSV export button backend command for the Today page data.", "agentId": "author", "dependsOn": [], "files": ["src-tauri/src/session_stats.rs"] }
  ],
  "limits": { "maxDurationSec": 3600, "turnTimeoutSec": 900, "maxTokens": 2000000, "maxIterations": 8, "maxCostUsd": 5.0, "maxParallel": 2 },
  "contextShare": "summaries",
  "enhancePrompts": false
}
```

```json Run
{
  "id": "run_01JFG8K2M3",
  "title": "Add CSV export",
  "goal": "Let users export the Today page as CSV.",
  "mode": "review",
  "status": "running",
  "statusReason": null,
  "projectPath": "E:\\Dev\\Boofer",
  "agents": [
    { "id": "author", "role": "builder", "connectorId": "claude-code", "model": "sonnet", "permission": "workspaceWrite", "instructions": null, "state": "tool", "externalSessionId": "b664171c-978e-4eec-87f1-aa29436e3aeb" },
    { "id": "reviewer", "role": "reviewer", "connectorId": "codex", "model": null, "permission": "readOnly", "instructions": "Focus on edge cases and tests.", "state": "idle", "externalSessionId": null }
  ],
  "missionCounts": { "total": 1, "done": 0, "running": 1, "failed": 0, "waiting": 0 },
  "limits": { "maxDurationSec": 3600, "turnTimeoutSec": 900, "maxTokens": 2000000, "maxIterations": 8, "maxCostUsd": 5.0, "maxParallel": 2 },
  "usage": { "inputTokens": 48210, "outputTokens": 1830, "costUsd": 0.21, "iterations": 1, "elapsedMs": 64000 },
  "contextShare": "summaries",
  "conversationId": "conv_01JFG8K2M4",
  "createdAt": 1797871100000,
  "startedAt": 1797871170000,
  "endedAt": null
}
```

```json Mission
{
  "id": "mis_01JFG8K2N0",
  "runId": "run_01JFG8K2M3",
  "key": "export",
  "title": "CSV export of the Today page",
  "prompt": "Add a CSV export button backend command for the Today page data.",
  "agentId": "author",
  "dependsOn": [],
  "files": ["src-tauri/src/session_stats.rs"],
  "status": "done",
  "attempt": 1,
  "result": "Added `export_today_csv` in session_stats.rs with 3 tests.",
  "changedFiles": ["src-tauri/src/session_stats.rs", "src-tauri/src/lib.rs"],
  "error": null,
  "startedAt": 1797871170000,
  "endedAt": 1797871290000
}
```

```json BusMessage
{
  "id": "bus_01JFG8M0A1",
  "runId": "run_01JFG8K2M3",
  "from": "reviewer",
  "to": "author",
  "kind": "critique",
  "text": "The export ignores rows with an empty project. Add a test.\n\nVERDICT: CHANGES_REQUESTED",
  "missionId": "mis_01JFG8K2N0",
  "at": 1797871350000
}
```

```json LimitWarning
{ "runId": "run_01JFG8K2M3", "limit": "maxCostUsd", "level": "warning", "used": 4.1, "max": 5.0 }
```

### 5.5 Workspace

```ts
type ConversationKind =
  | "native"     // created in Boofer; Boofer stores every message
  | "imported"   // copied from an agent's local history; continuable when its connector has "resume"
  | "external";  // only a link (claude.ai, chatgpt.com, gemini…); Boofer never reads its content

interface Participant {
  id: string;                  // alias used in @mentions: "claude", "codex", "reviewer"; [a-z0-9-]{1,24}
  connectorId: ConnectorId;
  model: string | null;
  displayName: string;
  permission: PermissionMode;
  externalSessionId: string | null; // the agent's own session, reused for every turn
}

interface Conversation {
  id: string;
  kind: ConversationKind;
  title: string;
  participants: Participant[];
  defaultParticipantId: string | null; // who answers a message without mention
  projectPath: string | null;
  archived: boolean;
  pinned: boolean;
  source: { connectorId: ConnectorId; externalId: string; path: string | null; url: string | null } | null; // imported/external
  runId: string | null;        // set for a run's transcript
  capabilities: { canSend: boolean; canResume: boolean; canExport: boolean; canDelete: boolean };
  busy: boolean;               // a turn is running
  messageCount: number;
  lastMessagePreview: string | null; // first 140 characters
  createdAt: number;
  updatedAt: number;
}

interface Message {
  id: string;
  conversationId: string;
  seq: number;                 // 1, 2, 3… in the conversation
  author: { kind: "user" | "agent" | "system"; participantId: string | null; connectorId: ConnectorId | null; model: string | null };
  text: string;                // full text so far (complete when status is final)
  status: "pending" | "streaming" | "complete" | "error" | "cancelled";
  mentions: string[];          // participant ids
  replyTo: string | null;      // message id that triggered this agent message
  tools: ToolUse[];            // what the agent did during this turn
  usage: { inputTokens: number | null; outputTokens: number | null; costUsd: number | null } | null;
  error: BooferError | null;
  createdAt: number;
  completedAt: number | null;
}

interface ToolUse { name: string; summary: string; status: "running" | "ok" | "error" }

interface MessageDelta { conversationId: string; messageId: string; seq: number; text: string }

interface ConversationFilter {
  kinds: ConversationKind[] | null;
  archived: boolean | null;    // null: both
  connectorId: ConnectorId | null;
  query: string | null;        // title and message text
  limit: number | null;        // default 50, max 200
  cursor: string | null;       // from ConversationPage.nextCursor
}

interface ConversationPage { items: Conversation[]; nextCursor: string | null }

interface ConversationDetail { conversation: Conversation; messages: Message[]; hasMore: boolean }

interface ConversationCreate {
  title: string | null;        // null: from the first message
  participants: ParticipantSpec[]; // 1–6
  projectPath: string | null;  // required when a participant has "tools"
}

interface ParticipantSpec { id: string | null; connectorId: ConnectorId; model: string | null; permission: PermissionMode | null }

interface SendRequest {
  conversationId: string;
  text: string;                // @mentions are parsed from the text
  enhance: EnhanceMode | null; // run Enhance first; the enhanced text is what is sent and stored
}

interface SendAccepted { userMessage: Message; agentMessageIds: string[] } // one placeholder per responding participant

interface ConversationPatch {
  title: string | null;
  archived: boolean | null;
  pinned: boolean | null;
  defaultParticipantId: string | null;
  addParticipants: ParticipantSpec[];
  removeParticipantIds: string[];
}

interface ExportResult { fileName: string; mime: string; content: string; savedPath: string | null } // savedPath set when save = true (Downloads/Boofer)

interface SearchHit { conversationId: string; messageId: string | null; title: string; snippet: string; at: number }

interface ImportCandidate {
  id: string;                  // "imp_…", pass to sessions_import
  connectorId: ConnectorId;
  externalId: string;          // the agent's session id
  title: string;
  projectPath: string | null;
  messageCount: number;
  updatedAt: number;
  alreadyImported: boolean;
  resumable: boolean;
}

interface LinkCreate { url: string; title: string | null; connectorId: ConnectorId | null }
```

Routing rules of `conversation_send`:

1. Mentions `@<participantId>` choose who answers, in the order written.
   `@all` means every participant, one after the other.
2. Without a mention: the `defaultParticipantId` answers (the first participant when null).
3. Each responding agent sees the messages since its own last turn (its connector
   session keeps the rest), including the other agents' answers.
4. An agent that mentions another participant in its answer triggers that
   participant's turn (`replyTo` = that answer). Chains stop after
   `NextConfig.workspace.maxMentionHops` (default 3) hops.
5. Sending to a busy conversation is refused with `E_BUSY`.
6. `external` conversations cannot send (`E_READ_ONLY`); `imported` ones can when
   `capabilities.canSend` is true (their agent session is resumed).

Allowed external links: `https://` only, on `claude.ai`, `chatgpt.com`,
`chat.openai.com`, `gemini.google.com`, `aistudio.google.com`, `grok.com`,
`perplexity.ai`, `chat.deepseek.com`, `chat.mistral.ai`, `copilot.microsoft.com`.
Others are refused (`E_INVALID_INPUT`).

```json Conversation
{
  "id": "conv_01JFG9A0B1",
  "kind": "native",
  "title": "Login bug on mobile",
  "participants": [
    { "id": "claude", "connectorId": "claude-code", "model": "sonnet", "displayName": "Claude Code", "permission": "readOnly", "externalSessionId": "b664171c-978e-4eec-87f1-aa29436e3aeb" },
    { "id": "codex", "connectorId": "codex", "model": null, "displayName": "Codex", "permission": "readOnly", "externalSessionId": null }
  ],
  "defaultParticipantId": "claude",
  "projectPath": "E:\\Dev\\Boofer",
  "archived": false,
  "pinned": false,
  "source": null,
  "runId": null,
  "capabilities": { "canSend": true, "canResume": true, "canExport": true, "canDelete": true },
  "busy": false,
  "messageCount": 4,
  "lastMessagePreview": "@codex can you double-check the cookie flags?",
  "createdAt": 1797871000000,
  "updatedAt": 1797871400000
}
```

```json Message
{
  "id": "msg_01JFG9A0C7",
  "conversationId": "conv_01JFG9A0B1",
  "seq": 3,
  "author": { "kind": "agent", "participantId": "claude", "connectorId": "claude-code", "model": "claude-sonnet-5-5" },
  "text": "The session cookie is set with `SameSite=Strict`, which Safari drops after the OAuth redirect. @codex can you double-check the cookie flags?",
  "status": "complete",
  "mentions": ["codex"],
  "replyTo": "msg_01JFG9A0C2",
  "tools": [ { "name": "Grep", "summary": "Searched \"SameSite\"", "status": "ok" } ],
  "usage": { "inputTokens": 21033, "outputTokens": 412, "costUsd": 0.071 },
  "error": null,
  "createdAt": 1797871300000,
  "completedAt": 1797871340000
}
```

```json MessageDelta
{ "conversationId": "conv_01JFG9A0B1", "messageId": "msg_01JFG9A0C7", "seq": 0, "text": "The session cookie" }
```

```json ImportCandidate
{
  "id": "imp_claude-code_b664171c-978e-4eec-87f1-aa29436e3aeb",
  "connectorId": "claude-code",
  "externalId": "b664171c-978e-4eec-87f1-aa29436e3aeb",
  "title": "Contrat d'intégration backend Boofer",
  "projectPath": "e:\\Dev\\Boofer",
  "messageCount": 42,
  "updatedAt": 1797871400000,
  "alreadyImported": false,
  "resumable": true
}
```

```json ExportResult
{ "fileName": "Login bug on mobile.md", "mime": "text/markdown", "content": "# Login bug on mobile\n\n…", "savedPath": null }
```

```json SearchHit
{ "conversationId": "conv_01JFG9A0B1", "messageId": "msg_01JFG9A0C7", "title": "Login bug on mobile", "snippet": "…cookie is set with `SameSite=Strict`, which Safari drops…", "at": 1797871300000 }
```

### 5.6 Approvals

```ts
type ApprovalKind =
  | "permissionEscalation" // an agent was refused a tool and asks for more rights
  | "fileConflict"         // a mission changed files another running mission declared
  | "runStart"             // a run with workspaceWrite agents is about to start (only when NextConfig.orchestra.confirmWrites)
  | "planReview";          // supervisor mode: the plan waits for the user (only when NextConfig.orchestra.reviewPlans)

interface Approval {
  id: string;
  kind: ApprovalKind;
  status: "pending" | "allowed" | "denied" | "expired" | "cancelled";
  title: string;
  detail: string;            // what exactly is allowed if the user clicks Allow
  runId: string | null;
  missionId: string | null;
  conversationId: string | null;
  connectorId: ConnectorId | null;
  data: Record<string, unknown> | null; // kind-specific: { tools: ["Bash"] }, { files: [...] }, { plan: {...} }
  createdAt: number;
  expiresAt: number | null;  // null: waits until answered or the run ends
  decidedAt: number | null;
  note: string | null;
}
```

These approvals belong to Boofer Next. Claude Code's own permission prompts keep
going through the existing `permission-request` card, unchanged.

```json Approval
{
  "id": "apr_01JFG9C3D4",
  "kind": "permissionEscalation",
  "status": "pending",
  "title": "Claude Code wants to edit files",
  "detail": "The mission \"CSV export of the Today page\" was refused: Edit, Write. Allow re-runs it with permission to edit files in E:\\Dev\\Boofer.",
  "runId": "run_01JFG8K2M3",
  "missionId": "mis_01JFG8K2N0",
  "conversationId": null,
  "connectorId": "claude-code",
  "data": { "tools": ["Edit", "Write"] },
  "createdAt": 1797871300000,
  "expiresAt": null,
  "decidedAt": null,
  "note": null
}
```

### 5.7 Settings

```ts
interface NextConfig {
  enhance: { defaultMode: EnhanceMode; provider: "auto" | "local" | ConnectorId; targetFamily: TargetFamily };
  orchestra: { defaultLimits: RunLimits; confirmWrites: boolean; reviewPlans: boolean };
  workspace: { maxMentionHops: number; defaultPermission: PermissionMode };
}
```

```json NextConfig
{
  "enhance": { "defaultMode": "smart", "provider": "auto", "targetFamily": "claude" },
  "orchestra": {
    "defaultLimits": { "maxDurationSec": 3600, "turnTimeoutSec": 900, "maxTokens": 2000000, "maxIterations": 20, "maxCostUsd": 5.0, "maxParallel": 2 },
    "confirmWrites": true,
    "reviewPlans": false
  },
  "workspace": { "maxMentionHops": 3, "defaultPermission": "readOnly" }
}
```

---

## 6. State machines

### Agent session

```
idle ─▶ starting ─▶ thinking ⇄ tool ⇄ streaming ─▶ done
                        │                         ├─▶ error
                        └──── (any) ──────────────┼─▶ cancelled
                                                  └─▶ interrupted ─▶ starting (resume)
attention: waiting for an approval; returns to thinking when decided.
```

### Mission

```
blocked ─▶ queued ─▶ running ─▶ done
                        │  ├─▶ failed ─▶ (dependents) skipped
                        │  ├─▶ waitingApproval ─▶ running | done
                        │  └─▶ cancelled | interrupted ─▶ queued (resume, attempt+1)
queued ─▶ waitingHandoff ─▶ done            (manual / observer agents)
```

### Run

```
draft ─▶ running ⇄ paused
            │  ⇄ waitingApproval
            ├─▶ completed   (every mission done or skipped, at least one done)
            ├─▶ failed      (a mission failed and nothing else can progress)
            ├─▶ cancelled
            └─▶ interrupted ─▶ running (resume)
```

---

## 7. Errors

```ts
interface BooferError {
  code: ErrorCode;
  message: string;                       // English, can be shown to the user
  details: Record<string, unknown> | null;
  retryable: boolean;
}
```

| Code | Meaning | Retryable |
| --- | --- | --- |
| `E_INVALID_INPUT` | A field is missing, too long, or not allowed. `details.field` names it. | no |
| `E_NOT_FOUND` | Unknown id. | no |
| `E_CONFLICT` | The object is in a state that does not allow this (start a completed run…). | no |
| `E_BUSY` | The conversation or agent is already working. | yes |
| `E_READ_ONLY` | External or non-resumable imported conversation. | no |
| `E_CONNECTOR_UNAVAILABLE` | Not installed, disabled, or not ready. `details.connectorId`, `details.status`. | yes |
| `E_CONNECTOR_UNSUPPORTED` | The connector lacks the capability. `details.capability`. | no |
| `E_AUTH_REQUIRED` | Not signed in, or no API key. | no |
| `E_CONNECTOR_FAILED` | The agent process / API failed. `details.exitCode`, `details.stderr` (last 500 chars). | yes |
| `E_RATE_LIMITED` | The provider refused for quota or rate. `details.resetsAt` when known. | yes |
| `E_PERMISSION_DENIED` | The user or the agent's permission mode refused it. | no |
| `E_LIMIT_EXCEEDED` | A run limit was reached. `details.limit`. | no |
| `E_TIMEOUT` | A turn exceeded `turnTimeoutSec`. | yes |
| `E_CANCELLED` | Stopped by the user. | no |
| `E_DEPENDENCY_CYCLE` | Missions depend on each other in a loop. `details.cycle` lists keys. | no |
| `E_FILE_CONFLICT` | Overlapping file claims. `details.files`. | no |
| `E_STORAGE` | The local database could not be read or written. | yes |
| `E_INTERNAL` | A bug. `message` has the detail. | no |

```json BooferError
{ "code": "E_CONNECTOR_UNAVAILABLE", "message": "Codex is not installed.", "details": { "connectorId": "codex", "status": "notInstalled" }, "retryable": true }
```

---

## 8. Storage and privacy

- Everything is stored locally in `<app data>/boofer-next.sqlite`. Nothing is sent
  anywhere except to the agent or provider the user chose for that message.
- Imported sessions are **copied**; the agent's own files are only read, never written
  or deleted.
- API keys given through `connector_configure` are stored in
  `<app config>/next-secrets.json` (owner-only permissions on Linux/macOS) and never
  returned to the frontend. When no key is stored, `ANTHROPIC_API_KEY` is used for the
  Anthropic API, and `OPENAI_API_KEY` only when the OpenAI-compatible base URL is
  `https://api.openai.com/…`: an environment key is never sent to another server.
- Boofer never reads browser cookies, browser storage or any credential of another
  application. External conversations are links only.

---

## 9. Out of the backend's scope (requests to the frontend / integrator)

The backend does not change `src/`, the HTML pages or the styles. These are needed
for the integration and belong to the frontend or the integrator:

1. **UI for every command above** (Enhance panel, Orchestra board, Workspace pages).
2. **Existing Reprompt entry points** (`Ctrl+Alt+P`, ghost menu) keep calling
   `src/core/compress.js` today. Switching them to `enhance_run` (mode `quick`, which
   gives the same instant local behaviour, or the user's default mode) is a frontend
   change.
3. **Existing mission board** (`src/core/orchestrator.js`, localStorage
   `boofer.missions.v1`) is unchanged. Migrating its missions into Orchestra runs, if
   wanted, is a frontend change: read the board, call `orchestra_create_run` with mode
   `sequential` and the `manual` connector for missions assigned to "Other".
4. **Markdown rendering** of agent messages must escape HTML.

---

## 10. Change log

- **1.0.0** — first version.
- **1.0.1** — § 8: `OPENAI_API_KEY` from the environment goes to api.openai.com only (security fix). No change to commands, events or types.
