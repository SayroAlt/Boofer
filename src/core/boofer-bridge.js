/**
 * Strict, contract-ready backend bridge for Boofer Next.
 *
 * Collaboration rules enforced here:
 * 1. ONLY verified existing Tauri commands from `src-tauri/src/lib.rs` are invoked.
 * 2. ZERO invented backend commands — capabilities awaiting Claude Code's
 *    `docs/boofer-next-contract.md` explicitly report `available: false` with a
 *    clear reason so every UI button stays honest and never fakes production data.
 * 3. Isolated sandbox fixtures are ONLY active in browser dev preview (`!isTauri`),
 *    never in production Tauri builds.
 */

export const EXISTING_TAURI_COMMANDS = Object.freeze(
  new Set([
    "get_settings",
    "set_settings",
    "claude_hooks_status",
    "install_claude_hooks",
    "get_autostart",
    "set_autostart",
    "model_usage",
    "claude_context",
    "claude_session_stats",
    "claude_disk_usage",
    "claude_storage",
    "open_claude_folder",
    "sync_antigravity",
    "open_settings",
    "set_follow",
    "set_hidden",
    "set_attention",
    "set_tray_status",
    "notify",
    "focus_project",
    "focus_window",
    "get_token_savers",
    "set_compact_window",
    "set_concise",
    "compress_with_claude",
    "write_clipboard",
    "read_clipboard_text",
    "open_url",
    "update_check",
    "build_commit",
    "update_install",
    "system",
    "set_click_region",
    "resolve_permission",
    "resolve_guard",
    "running_apps",
    "quit",
  ]),
);

export const CONTRACT_PATH = "docs/boofer-next-contract.md";

/**
 * Creates the unified bridge consumed by Workspace, Multi-AI Chat, Enhance,
 * and Orchestra views.
 */
export function createBooferBridge({ isTauri, call, emit, listen, sandboxFixtures = null }) {
  const sandbox = !isTauri;
  let haikuAvailable = false;

  const capabilities = {
    desktopHost: Boolean(isTauri),
    sandbox,
    contractLoaded: false,
    // Available today via existing src-tauri/src/lib.rs commands:
    liveSessions: Boolean(isTauri),
    storageHistory: Boolean(isTauri),
    modelUsage: Boolean(isTauri),
    clipboard: true,
    windowFocus: Boolean(isTauri),
    desktopApprovals: Boolean(isTauri),
    get haikuReprompt() {
      return haikuAvailable;
    },
    // Pending Claude Code backend contract (docs/boofer-next-contract.md):
    enhanceBackend: false,
    orchestraRuntime: false,
    multiAiStreaming: false,
  };

  async function invokeVerified(cmd, args) {
    if (!EXISTING_TAURI_COMMANDS.has(cmd)) {
      throw new Error(`Command "${cmd}" is not defined in the current Tauri backend or ${CONTRACT_PATH}.`);
    }
    return call(cmd, args);
  }

  return {
    isTauri: Boolean(isTauri),
    sandbox,
    capabilities,
    contractPath: CONTRACT_PATH,

    async refreshTokenCapabilities() {
      try {
        const savers = await invokeVerified("get_token_savers");
        haikuAvailable = Boolean(savers?.claudeCli);
        return savers;
      } catch {
        haikuAvailable = false;
        return null;
      }
    },

    async getRunningApps() {
      try {
        const apps = await invokeVerified("running_apps");
        return Array.isArray(apps) ? apps : [];
      } catch {
        return [];
      }
    },

    async getClaudeStorage() {
      return invokeVerified("claude_storage");
    },

    async openProjectFolder(path) {
      return invokeVerified("open_claude_folder", { path });
    },

    async focusSession(session) {
      if (!isTauri || !session) return false;
      const hwnd = String(session.key ?? "").match(/^web-[^:]+:w(\d+)$/)?.[1];
      if (hwnd) return invokeVerified("focus_window", { hwnd: Number(hwnd) });
      if (session.project) return invokeVerified("focus_project", { project: session.project });
      return false;
    },

    async writeClipboard(text) {
      if (isTauri) return invokeVerified("write_clipboard", { text });
      if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
        return navigator.clipboard.writeText(text);
      }
      throw new Error("Clipboard API unavailable in this environment.");
    },

    async readClipboard() {
      if (isTauri) return invokeVerified("read_clipboard_text");
      if (typeof navigator !== "undefined" && navigator.clipboard?.readText) {
        return navigator.clipboard.readText();
      }
      return "";
    },

    async rewriteWithHaiku(text) {
      if (!isTauri) {
        return {
          ok: false,
          reason: "Haiku rewrite runs via your local Claude CLI inside the desktop app.",
        };
      }
      if (!haikuAvailable) {
        return {
          ok: false,
          reason: "Claude CLI not detected on this device. Local Boofer Enhance remains available.",
        };
      }
      const result = await invokeVerified("compress_with_claude", { text });
      return { ok: true, text: result };
    },

    async resolveDesktopPermission(id, decision) {
      if (!isTauri) return { ok: true, sandbox: true };
      return invokeVerified("resolve_permission", { id, decision });
    },

    async resolveDesktopGuard(id, allow) {
      if (!isTauri) return { ok: true, sandbox: true };
      return invokeVerified("resolve_guard", { id, allow });
    },

    requestLiveSessions() {
      if (isTauri && emit) return emit("live-request");
      return Promise.resolve();
    },

    onLiveSessions(handler) {
      if (isTauri && listen) return listen("live-sessions", ({ payload }) => handler(Array.isArray(payload) ? payload : []));
      return Promise.resolve(() => {});
    },

    onPermissionRequest(handler) {
      if (isTauri && listen) return listen("permission-request", ({ payload }) => handler(payload));
      return Promise.resolve(() => {});
    },

    onGuardRequest(handler) {
      if (isTauri && listen) return listen("guard-request", ({ payload }) => handler(payload));
      return Promise.resolve(() => {});
    },

    /**
     * Multi-AI chat dispatch boundary.
     * - Production Tauri (before docs/boofer-next-contract.md): honestly reports
     *   unavailable instead of fabricating a fake response.
     * - Browser preview sandbox (!isTauri): streams a clearly marked sandbox preview
     *   so UI streaming, @mentions, actions, and approval cards can be tested.
     */
    dispatchMultiAiPrompt({ conversation, targets, prompt, onChunk, onDone }) {
      if (isTauri && !capabilities.multiAiStreaming) {
        return {
          supported: false,
          reason: `Direct multi-AI streaming requires the backend chat runtime defined in ${CONTRACT_PATH}. You can copy the formatted prompt, optimize it with Enhance, or open a live desktop session.`,
        };
      }
      if (sandbox && sandboxFixtures?.simulateMultiAiStream) {
        return sandboxFixtures.simulateMultiAiStream({ conversation, targets, prompt, onChunk, onDone });
      }
      return {
        supported: false,
        reason: `No streaming provider runtime connected (${CONTRACT_PATH}).`,
      };
    },

    /**
     * Orchestra remote execution boundary.
     */
    orchestraRuntimeInfo() {
      if (isTauri && !capabilities.orchestraRuntime) {
        return {
          connected: false,
          mode: "local-coordination",
          note: `Local mission graph, session linking, and desktop approvals are active. Autonomous cross-agent execution awaits ${CONTRACT_PATH}.`,
        };
      }
      return {
        connected: false,
        mode: "sandbox",
        note: "Browser preview sandbox — interactive simulation enabled (never shown in production).",
      };
    },
  };
}
