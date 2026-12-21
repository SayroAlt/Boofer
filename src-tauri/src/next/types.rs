//! The data models of docs/boofer-next-contract.md, one Rust type per TypeScript type.
//! Field names and enum values are camelCase; optional fields always serialize (as null).
//! contract_tests.rs checks the JSON examples of the contract against these types.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::error::BooferError;

/// Structs of the contract: camelCase, and unknown keys refused in tests so an example
/// with a misspelt field fails.
macro_rules! models {
    ($($item:item)*) => {$(
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        #[cfg_attr(test, serde(deny_unknown_fields))]
        $item
    )*};
}

/// Plain string enums of the contract.
macro_rules! enums {
    ($($item:item)*) => {$(
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        $item
    )*};
}

// ---------- 2. Feature detection ----------

models! {
    pub struct ContractInfo {
        pub version: String,
        pub features: Vec<String>,
    }
}

// ---------- 5.1 Connectors ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectorId {
    ClaudeCode,
    Codex,
    Antigravity,
    AnthropicApi,
    OpenaiCompatible,
    Manual,
}

impl ConnectorId {
    pub const ALL: [ConnectorId; 6] = [
        ConnectorId::ClaudeCode,
        ConnectorId::Codex,
        ConnectorId::Antigravity,
        ConnectorId::AnthropicApi,
        ConnectorId::OpenaiCompatible,
        ConnectorId::Manual,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ConnectorId::ClaudeCode => "claude-code",
            ConnectorId::Codex => "codex",
            ConnectorId::Antigravity => "antigravity",
            ConnectorId::AnthropicApi => "anthropic-api",
            ConnectorId::OpenaiCompatible => "openai-compatible",
            ConnectorId::Manual => "manual",
        }
    }

    pub fn parse(s: &str) -> Option<ConnectorId> {
        ConnectorId::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

enums! {
    pub enum ConnectorKind { Cli, Api, Observer, Manual }

    pub enum Capability { Chat, Stream, Resume, History, Tools, FileEdit, Cancel, Usage, Cost, Models, Enhance, Observe, Handoff }

    pub enum ConnectorStatus { Ready, NotInstalled, AuthRequired, Disabled, Error }

    pub enum Streaming { Token, Message, None }

    pub enum PermissionMode { ReadOnly, WorkspaceWrite }

    pub enum AuthKind { CliLogin, ApiKey, None }

    pub enum AuthSource { Env, Boofer, Cli }

    pub enum ModelSource { Api, Alias, Config }
}

models! {
    pub struct ConnectorAuth {
        pub kind: AuthKind,
        pub configured: bool,
        pub source: Option<AuthSource>,
    }

    pub struct ConnectorInfo {
        pub id: ConnectorId,
        pub name: String,
        pub kind: ConnectorKind,
        pub status: ConnectorStatus,
        pub status_detail: Option<String>,
        pub version: Option<String>,
        pub capabilities: Vec<Capability>,
        pub streaming: Streaming,
        pub permission_modes: Vec<PermissionMode>,
        pub auth: ConnectorAuth,
        pub limitations: Vec<String>,
        pub default_model: Option<String>,
        pub enabled: bool,
        pub config: ConnectorConfigView,
    }

    pub struct ConnectorConfig {
        pub enabled: bool,
        pub base_url: Option<String>,
        pub default_model: Option<String>,
        pub api_key: Option<String>,
    }

    pub struct ConnectorConfigView {
        pub base_url: Option<String>,
        pub default_model: Option<String>,
        pub has_stored_key: bool,
    }

    pub struct ModelInfo {
        pub id: String,
        pub label: String,
        pub connector_id: ConnectorId,
        pub source: ModelSource,
        pub is_default: bool,
    }
}

impl ConnectorInfo {
    pub fn has(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }
}

// ---------- 5.2 Enhance ----------

enums! {
    pub enum EnhanceMode { Quick, Smart, Expert }

    pub enum TargetFamily { Claude, Gpt, Gemini, Generic }

    pub enum IssueKind { Ambiguity, MissingInfo, Conflict, Unfeasible, Vague, Risky, TooBroad }

    pub enum Severity { Info, Warning, Blocking }

    pub enum QuestionKind { Choice, Text }

    pub enum Language { Fr, En, Es, De, It, Pt, Other }

    pub enum Register { Formal, Casual, Slang, Telegraphic }

    pub enum TaskKind { Code, Debug, Refactor, Review, Explain, Write, Translate, Research, Data, Design, Plan, Other }

    pub enum Verdict { Ready, Improvable, NeedsAnswers, Challenge }

    pub enum EnhanceStatus { Done, NeedsAnswers, Challenged }

    pub enum PromptFormat { Markdown, Xml, Plain }

    pub enum ProviderCosts { Free, Plan, ApiKey }
}

models! {
    pub struct EnhanceTarget {
        pub family: TargetFamily,
        pub model: Option<String>,
        pub connector_id: Option<ConnectorId>,
    }

    pub struct EnhanceContext {
        pub project: Option<String>,
        pub files: Vec<String>,
    }

    pub struct QuestionAnswer {
        pub question_id: String,
        pub answer: String,
    }

    pub struct EnhanceRequest {
        pub text: String,
        pub mode: EnhanceMode,
        pub target: EnhanceTarget,
        pub answers: Vec<QuestionAnswer>,
        /// "auto", "local" or a connector id.
        pub provider: String,
        pub context: Option<EnhanceContext>,
    }

    pub struct EnhanceIssue {
        pub id: String,
        pub kind: IssueKind,
        pub severity: Severity,
        pub message: String,
        pub excerpt: Option<String>,
    }

    pub struct EnhanceQuestion {
        pub id: String,
        pub text: String,
        pub why: String,
        pub kind: QuestionKind,
        pub options: Vec<String>,
        pub blocking: bool,
        pub default_answer: Option<String>,
    }

    pub struct Scores {
        pub precision: u8,
        pub context: u8,
        pub feasibility: u8,
        pub overall: u8,
    }

    pub struct EnhanceAnalysis {
        pub language: Language,
        pub register: Register,
        pub task: TaskKind,
        pub summary: String,
        pub scores: Scores,
        pub issues: Vec<EnhanceIssue>,
        pub questions: Vec<EnhanceQuestion>,
        pub verdict: Verdict,
        pub challenge: Option<String>,
        pub key_terms: Vec<String>,
    }

    pub struct EnhanceProviderUsed {
        /// "local" or a connector id.
        pub id: String,
        pub model: Option<String>,
        pub degraded: bool,
        pub reason: Option<String>,
    }

    pub struct IntentValidation {
        pub preserved: bool,
        pub intent_score: u8,
        pub missing_terms: Vec<String>,
        pub added_constraints: Vec<String>,
        pub warnings: Vec<String>,
    }

    pub struct EnhanceStats {
        pub tokens_before: u32,
        pub tokens_after: Option<u32>,
        pub duration_ms: u64,
    }

    pub struct EnhanceResult {
        pub status: EnhanceStatus,
        pub analysis: EnhanceAnalysis,
        pub prompt: Option<String>,
        pub format: PromptFormat,
        pub provider: EnhanceProviderUsed,
        pub validation: Option<IntentValidation>,
        pub stats: EnhanceStats,
    }

    pub struct EnhanceProviderInfo {
        pub id: String,
        pub name: String,
        pub available: bool,
        pub detail: Option<String>,
        pub costs: ProviderCosts,
    }
}

// ---------- 5.3 Sessions ----------

enums! {
    pub enum SessionState { Idle, Thinking, Tool, Streaming, Compacting, Attention, Done, Error, Starting, Cancelled, Interrupted }
}

models! {
    pub struct AgentActivity {
        pub conversation_id: Option<String>,
        pub run_id: Option<String>,
        pub mission_id: Option<String>,
        pub participant_id: String,
        pub connector_id: ConnectorId,
        pub state: SessionState,
        pub detail: Option<String>,
        pub tool: Option<String>,
        pub at: i64,
    }
}

// ---------- 5.4 Orchestra ----------

enums! {
    pub enum RunMode { Sequential, Parallel, Debate, Review, Supervisor }

    pub enum RunStatus { Draft, Running, Paused, WaitingApproval, Completed, Failed, Cancelled, Interrupted }

    pub enum MissionStatus { Blocked, Queued, Running, WaitingApproval, WaitingHandoff, Done, Failed, Cancelled, Skipped, Interrupted }

    pub enum ContextShare { Isolated, Summaries, Full }

    pub enum BusKind { Task, Result, Critique, Verdict, Plan, Note, Question, System }

    pub enum LimitName { MaxDurationSec, MaxTokens, MaxIterations, MaxCostUsd }

    pub enum LimitLevel { Warning, Reached }
}

impl RunStatus {
    pub fn is_final(self) -> bool {
        matches!(self, RunStatus::Completed | RunStatus::Failed | RunStatus::Cancelled)
    }
}

impl MissionStatus {
    pub fn is_final(self) -> bool {
        matches!(self, MissionStatus::Done | MissionStatus::Failed | MissionStatus::Cancelled | MissionStatus::Skipped)
    }
}

models! {
    pub struct AgentSpec {
        pub id: Option<String>,
        pub role: String,
        pub connector_id: ConnectorId,
        pub model: Option<String>,
        pub permission: PermissionMode,
        pub instructions: Option<String>,
    }

    pub struct MissionSpec {
        pub key: String,
        pub title: String,
        pub prompt: String,
        pub agent_id: Option<String>,
        pub depends_on: Vec<String>,
        pub files: Vec<String>,
    }

    pub struct RunLimits {
        pub max_duration_sec: Option<u64>,
        pub turn_timeout_sec: u64,
        pub max_tokens: Option<u64>,
        pub max_iterations: u32,
        pub max_cost_usd: Option<f64>,
        pub max_parallel: u32,
    }

    pub struct RunSpec {
        pub title: String,
        pub goal: String,
        pub mode: RunMode,
        pub project_path: String,
        pub agents: Vec<AgentSpec>,
        pub missions: Vec<MissionSpec>,
        pub limits: RunLimits,
        pub context_share: ContextShare,
        pub enhance_prompts: bool,
    }

    pub struct RunUsage {
        pub input_tokens: u64,
        pub output_tokens: u64,
        pub cost_usd: Option<f64>,
        pub iterations: u32,
        pub elapsed_ms: u64,
    }

    pub struct MissionCounts {
        pub total: u32,
        pub done: u32,
        pub running: u32,
        pub failed: u32,
        pub waiting: u32,
    }

    pub struct Agent {
        pub id: String,
        pub role: String,
        pub connector_id: ConnectorId,
        pub model: Option<String>,
        pub permission: PermissionMode,
        pub instructions: Option<String>,
        pub state: SessionState,
        pub external_session_id: Option<String>,
    }

    pub struct Run {
        pub id: String,
        pub title: String,
        pub goal: String,
        pub mode: RunMode,
        pub status: RunStatus,
        pub status_reason: Option<String>,
        pub project_path: String,
        pub agents: Vec<Agent>,
        pub mission_counts: MissionCounts,
        pub limits: RunLimits,
        pub usage: RunUsage,
        pub context_share: ContextShare,
        pub conversation_id: String,
        pub created_at: i64,
        pub started_at: Option<i64>,
        pub ended_at: Option<i64>,
    }

    pub struct Mission {
        pub id: String,
        pub run_id: String,
        pub key: String,
        pub title: String,
        pub prompt: String,
        pub agent_id: Option<String>,
        pub depends_on: Vec<String>,
        pub files: Vec<String>,
        pub status: MissionStatus,
        pub attempt: u32,
        pub result: Option<String>,
        pub changed_files: Vec<String>,
        pub error: Option<BooferError>,
        pub started_at: Option<i64>,
        pub ended_at: Option<i64>,
    }

    pub struct BusMessage {
        pub id: String,
        pub run_id: String,
        pub from: String,
        pub to: String,
        pub kind: BusKind,
        pub text: String,
        pub mission_id: Option<String>,
        pub at: i64,
    }

    pub struct RunDetail {
        pub run: Run,
        pub missions: Vec<Mission>,
        pub bus: Vec<BusMessage>,
        pub approvals: Vec<Approval>,
    }

    pub struct RunFilter {
        pub status: Option<Vec<RunStatus>>,
        pub limit: Option<u32>,
    }

    pub struct LimitWarning {
        pub run_id: String,
        pub limit: LimitName,
        pub level: LimitLevel,
        pub used: f64,
        pub max: f64,
    }
}

// ---------- 5.5 Workspace ----------

enums! {
    pub enum ConversationKind { Native, Imported, External }

    pub enum AuthorKind { User, Agent, System }

    pub enum MessageStatus { Pending, Streaming, Complete, Error, Cancelled }

    pub enum ToolStatus { Running, Ok, Error }
}

models! {
    pub struct Participant {
        pub id: String,
        pub connector_id: ConnectorId,
        pub model: Option<String>,
        pub display_name: String,
        pub permission: PermissionMode,
        pub external_session_id: Option<String>,
    }

    pub struct ConversationSource {
        pub connector_id: ConnectorId,
        pub external_id: String,
        pub path: Option<String>,
        pub url: Option<String>,
    }

    pub struct ConversationCapabilities {
        pub can_send: bool,
        pub can_resume: bool,
        pub can_export: bool,
        pub can_delete: bool,
    }

    pub struct Conversation {
        pub id: String,
        pub kind: ConversationKind,
        pub title: String,
        pub participants: Vec<Participant>,
        pub default_participant_id: Option<String>,
        pub project_path: Option<String>,
        pub archived: bool,
        pub pinned: bool,
        pub source: Option<ConversationSource>,
        pub run_id: Option<String>,
        pub capabilities: ConversationCapabilities,
        pub busy: bool,
        pub message_count: u32,
        pub last_message_preview: Option<String>,
        pub created_at: i64,
        pub updated_at: i64,
    }

    pub struct MessageAuthor {
        pub kind: AuthorKind,
        pub participant_id: Option<String>,
        pub connector_id: Option<ConnectorId>,
        pub model: Option<String>,
    }

    pub struct ToolUse {
        pub name: String,
        pub summary: String,
        pub status: ToolStatus,
    }

    pub struct MessageUsage {
        pub input_tokens: Option<u64>,
        pub output_tokens: Option<u64>,
        pub cost_usd: Option<f64>,
    }

    pub struct Message {
        pub id: String,
        pub conversation_id: String,
        pub seq: u32,
        pub author: MessageAuthor,
        pub text: String,
        pub status: MessageStatus,
        pub mentions: Vec<String>,
        pub reply_to: Option<String>,
        pub tools: Vec<ToolUse>,
        pub usage: Option<MessageUsage>,
        pub error: Option<BooferError>,
        pub created_at: i64,
        pub completed_at: Option<i64>,
    }

    pub struct MessageDelta {
        pub conversation_id: String,
        pub message_id: String,
        pub seq: u32,
        pub text: String,
    }

    pub struct ConversationFilter {
        pub kinds: Option<Vec<ConversationKind>>,
        pub archived: Option<bool>,
        pub connector_id: Option<ConnectorId>,
        pub query: Option<String>,
        pub limit: Option<u32>,
        pub cursor: Option<String>,
    }

    pub struct ConversationPage {
        pub items: Vec<Conversation>,
        pub next_cursor: Option<String>,
    }

    pub struct ConversationDetail {
        pub conversation: Conversation,
        pub messages: Vec<Message>,
        pub has_more: bool,
    }

    pub struct ParticipantSpec {
        pub id: Option<String>,
        pub connector_id: ConnectorId,
        pub model: Option<String>,
        pub permission: Option<PermissionMode>,
    }

    pub struct ConversationCreate {
        pub title: Option<String>,
        pub participants: Vec<ParticipantSpec>,
        pub project_path: Option<String>,
    }

    pub struct SendRequest {
        pub conversation_id: String,
        pub text: String,
        pub enhance: Option<EnhanceMode>,
    }

    pub struct SendAccepted {
        pub user_message: Message,
        pub agent_message_ids: Vec<String>,
    }

    pub struct ConversationPatch {
        pub title: Option<String>,
        pub archived: Option<bool>,
        pub pinned: Option<bool>,
        pub default_participant_id: Option<String>,
        #[serde(default)]
        pub add_participants: Vec<ParticipantSpec>,
        #[serde(default)]
        pub remove_participant_ids: Vec<String>,
    }

    pub struct ExportResult {
        pub file_name: String,
        pub mime: String,
        pub content: String,
        pub saved_path: Option<String>,
    }

    pub struct SearchHit {
        pub conversation_id: String,
        pub message_id: Option<String>,
        pub title: String,
        pub snippet: String,
        pub at: i64,
    }

    pub struct ImportCandidate {
        pub id: String,
        pub connector_id: ConnectorId,
        pub external_id: String,
        pub title: String,
        pub project_path: Option<String>,
        pub message_count: u32,
        pub updated_at: i64,
        pub already_imported: bool,
        pub resumable: bool,
    }

    pub struct LinkCreate {
        pub url: String,
        pub title: Option<String>,
        pub connector_id: Option<ConnectorId>,
    }
}

// ---------- 5.6 Approvals ----------

enums! {
    pub enum ApprovalKind { PermissionEscalation, FileConflict, RunStart, PlanReview }

    pub enum ApprovalStatus { Pending, Allowed, Denied, Expired, Cancelled }

    pub enum Decision { Allow, Deny }
}

models! {
    pub struct Approval {
        pub id: String,
        pub kind: ApprovalKind,
        pub status: ApprovalStatus,
        pub title: String,
        pub detail: String,
        pub run_id: Option<String>,
        pub mission_id: Option<String>,
        pub conversation_id: Option<String>,
        pub connector_id: Option<ConnectorId>,
        pub data: Option<Value>,
        pub created_at: i64,
        pub expires_at: Option<i64>,
        pub decided_at: Option<i64>,
        pub note: Option<String>,
    }
}

// ---------- 5.7 Settings ----------

models! {
    pub struct EnhanceConfig {
        pub default_mode: EnhanceMode,
        pub provider: String,
        pub target_family: TargetFamily,
    }

    pub struct OrchestraConfig {
        pub default_limits: RunLimits,
        pub confirm_writes: bool,
        pub review_plans: bool,
    }

    pub struct WorkspaceConfig {
        pub max_mention_hops: u32,
        pub default_permission: PermissionMode,
    }

    pub struct NextConfig {
        pub enhance: EnhanceConfig,
        pub orchestra: OrchestraConfig,
        pub workspace: WorkspaceConfig,
    }
}

impl Default for RunLimits {
    fn default() -> Self {
        RunLimits {
            max_duration_sec: Some(3600),
            turn_timeout_sec: 900,
            max_tokens: Some(2_000_000),
            max_iterations: 20,
            max_cost_usd: Some(5.0),
            max_parallel: 2,
        }
    }
}

impl Default for NextConfig {
    fn default() -> Self {
        NextConfig {
            enhance: EnhanceConfig { default_mode: EnhanceMode::Smart, provider: "auto".into(), target_family: TargetFamily::Claude },
            orchestra: OrchestraConfig { default_limits: RunLimits::default(), confirm_writes: true, review_plans: false },
            workspace: WorkspaceConfig { max_mention_hops: 3, default_permission: PermissionMode::ReadOnly },
        }
    }
}
