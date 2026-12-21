import { PROVIDERS, getProvider, normalizeProviderId } from "../core/providers.js";
import { loadHistory, todayStats } from "../core/history.js";
import { ACTIVE_STATES } from "../core/states.js";
import { duration, fileSize } from "../core/format.js";
import { compact } from "../core/models.js";
import { createMascot } from "./mascot.js";
import { renderExecutionCard } from "./execution-card.js";
import { providerLogo, uiIcon } from "./provider-icons.js";

const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

const SESSION_STATE_LABEL = {
  thinking: ["Thinking", "active"],
  tool: ["Working", "active"],
  streaming: ["Streaming", "active"],
  compacting: ["Compacting", "active"],
  attention: ["Needs attention", "warn"],
  error: ["Error", "error"],
  done: ["Done", "done"],
  idle: ["Idle", "neutral"],
};

/**
 * Boofer Workspace Dashboard (`#page-overview`).
 * Centralizes active providers, live sessions, accessible conversations,
 * pending approvals, and quick launches to Chat, Enhance, and Orchestra.
 */
export function createWorkspaceView(
  container,
  {
    bridge,
    getSessions,
    getRunningApps,
    getConversations,
    getMissions,
    getStorageProjects,
    getDesktopApprovals,
    onNavigate,
    onNewChat,
    onOpenChat,
    onStartProviderChat,
  },
) {
  container.innerHTML = `
    <div class="bf-workspace-home">
      <section class="bf-hero-banner">
        <div class="bf-hero-left">
          <div class="bf-hero-ghost mascot" data-state="idle" data-ws-mascot></div>
          <div>
            <div class="bf-hero-kicker">
              <span class="bf-live-badge" data-ws-connection>Connecting…</span>
            </div>
            <h1>Boofer Workspace</h1>
            <p class="bf-subtitle">Your unified command desk for Claude Code, Codex, ChatGPT, Gemini, and Antigravity.</p>
          </div>
        </div>
        <div class="bf-hero-actions">
          <button type="button" class="bf-btn bf-btn-primary" data-ws-new-chat>
            ${uiIcon("plus", 14)}<span>New conversation</span>
          </button>
          <button type="button" class="bf-btn bf-btn-secondary" data-ws-go="enhance">
            ${uiIcon("enhance", 14)}<span>Enhance prompt</span>
          </button>
          <button type="button" class="bf-btn bf-btn-secondary" data-ws-go="orchestrator">
            ${uiIcon("orchestra", 14)}<span>Orchestra</span>
          </button>
        </div>
      </section>

      <div class="bf-alert-strip hidden" data-ws-alerts></div>

      <section class="bf-provider-strip" data-ws-providers aria-label="AI Providers"></section>

      <div class="bf-orch-stats" data-ws-kpis></div>

      <div class="bf-ws-grid">
        <section class="bf-card">
          <div class="bf-card-head">
            <h3>Active sessions</h3>
            <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-ws-go="live">Live monitor ${uiIcon("chevron", 12)}</button>
          </div>
          <div data-ws-sessions></div>
        </section>

        <section class="bf-card">
          <div class="bf-card-head">
            <h3>Recent conversations</h3>
            <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-ws-go="chat">Open chat ${uiIcon("chevron", 12)}</button>
          </div>
          <div data-ws-conversations></div>
        </section>
      </div>

      <div class="bf-ws-grid">
        <section class="bf-card">
          <div class="bf-card-head">
            <h3>Orchestra missions</h3>
            <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-ws-go="orchestrator">Control center ${uiIcon("chevron", 12)}</button>
          </div>
          <div data-ws-missions></div>
        </section>

        <section class="bf-card">
          <div class="bf-card-head">
            <h3>Accessible projects &amp; history</h3>
            <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-ws-go="storage">Storage ${uiIcon("chevron", 12)}</button>
          </div>
          <div data-ws-projects></div>
        </section>
      </div>
    </div>
  `;

  const q = (sel) => container.querySelector(sel);
  const mascotEl = q("[data-ws-mascot]");
  const mascot = createMascot(mascotEl);
  const expandedSessions = new Set();

  container.addEventListener(
    "toggle",
    (event) => {
      const key = event.target?.dataset?.execDetails;
      if (!key) return;
      if (event.target.open) expandedSessions.add(key);
      else expandedSessions.delete(key);
    },
    true,
  );

  function providerStatus(providerId, sessions, apps) {
    const matchingSessions = sessions.filter((s) => normalizeProviderId(s.agent) === providerId);
    if (matchingSessions.some((s) => ["attention", "error"].includes(s.state))) return { state: "attention", label: "Needs you" };
    if (matchingSessions.some((s) => ACTIVE_STATES.has(s.state))) return { state: "active", label: "Working" };
    if (matchingSessions.length) return { state: "online", label: "Idle" };
    const appMatch = apps.some((a) => normalizeProviderId(a.name) === providerId);
    if (appMatch) return { state: "online", label: "App open" };
    return { state: "offline", label: "Standby" };
  }

  function render({ received = false, lastSeen = 0, skin = "classique", accessory = "aucun" } = {}) {
    const sessions = getSessions?.() ?? [];
    const apps = getRunningApps?.() ?? [];
    const conversations = getConversations?.() ?? [];
    const missions = getMissions?.() ?? [];
    const storageProjects = getStorageProjects?.() ?? [];
    const desktopApprovals = getDesktopApprovals?.() ?? [];
    const today = todayStats(loadHistory());

    mascotEl.dataset.skin = skin;
    mascotEl.dataset.accessory = accessory;
    const hasAttention = sessions.some((s) => s.state === "attention") || desktopApprovals.length > 0;
    const hasActive = sessions.some((s) => ACTIVE_STATES.has(s.state));
    mascot.setState(hasAttention ? "attention" : hasActive ? "tool" : "idle");

    // Connection badge
    const conn = q("[data-ws-connection]");
    if (bridge.sandbox) {
      conn.textContent = "Preview Sandbox · Isolated test data";
      conn.dataset.tone = "sandbox";
    } else if (!received) {
      conn.textContent = "Connecting to Boofer desktop…";
      conn.dataset.tone = "muted";
    } else if (Date.now() - lastSeen > 12_000) {
      conn.textContent = "Desktop link interrupted · showing last snapshot";
      conn.dataset.tone = "warn";
    } else {
      conn.textContent = "Desktop live · synced every 2 s";
      conn.dataset.tone = "live";
    }

    // Pending approval alert strip
    const pendingOrchApprovals = missions.reduce((sum, m) => sum + (m.approvals ?? []).filter((a) => a.status === "pending").length, 0);
    const totalApprovals = desktopApprovals.length + pendingOrchApprovals;
    const alertEl = q("[data-ws-alerts]");
    if (totalApprovals > 0) {
      alertEl.innerHTML = `
        ${uiIcon("shield", 16)}
        <span><strong>${totalApprovals} action${totalApprovals > 1 ? "s" : ""} waiting for authorization.</strong> Review and approve or deny in Orchestra.</span>
        <button type="button" class="bf-btn bf-btn-xs bf-btn-primary" data-ws-go="orchestrator">Review now</button>`;
      alertEl.classList.remove("hidden");
    } else {
      alertEl.classList.add("hidden");
    }

    // Provider presence cards
    q("[data-ws-providers]").innerHTML = PROVIDERS.map((p) => {
      const st = providerStatus(p.id, sessions, apps);
      return `
        <button type="button" class="bf-provider-card is-${st.state}" data-ws-provider="${p.id}" style="--provider-color:${p.color}"
          title="Start a conversation with ${esc(p.name)}">
          <div class="bf-provider-card-top">
            ${providerLogo(p.id, 22)}
            <span class="bf-status-dot is-${st.state}"></span>
          </div>
          <strong>${esc(p.name)}</strong>
          <span>${esc(st.label)}</span>
        </button>`;
    }).join("");

    // KPIs
    const workingCount = sessions.filter((s) => ACTIVE_STATES.has(s.state)).length;
    const activeMissions = missions.filter((m) => ["running", "waiting_approval"].includes(m.status)).length;
    q("[data-ws-kpis]").innerHTML = [
      ["Working agents", workingCount, workingCount ? "active" : "neutral"],
      ["Pending approvals", totalApprovals, totalApprovals ? "warn" : "neutral"],
      ["Active missions", activeMissions, activeMissions ? "active" : "neutral"],
      ["Completed today", today.tasks, "done", today.ms ? duration(today.ms) : "0 s"],
    ]
      .map(
        ([label, val, tone, sub]) => `
      <div class="bf-kpi-card is-${tone}">
        <span class="bf-kpi-val">${val}</span>
        <span class="bf-kpi-label">${label}${sub ? ` · ${sub}` : ""}</span>
      </div>`,
      )
      .join("");

    // Active sessions list — uses the intelligent expandable Execution Card
    const ranked = [...sessions].sort(
      (a, b) => Number(["attention", "error"].includes(b.state)) - Number(["attention", "error"].includes(a.state)),
    );
    q("[data-ws-sessions]").innerHTML = ranked.length
      ? `<div class="bf-exec-stack">
          ${ranked
            .slice(0, 4)
            .map((s) =>
              renderExecutionCard(s, {
                expanded: expandedSessions.has(s.key),
                canFocus: Boolean(bridge.capabilities.windowFocus && (s.project || String(s.key ?? "").startsWith("web-"))),
                compactMode: true,
              }),
            )
            .join("")}
        </div>`
      : `<p class="bf-empty-inline">All quiet. Launch a task in Claude Code, Codex, Antigravity, or a browser AI to monitor it live here.</p>`;

    // Conversations list
    q("[data-ws-conversations]").innerHTML = conversations.length
      ? `<div class="bf-list">
          ${conversations
            .slice(0, 5)
            .map(
              (c) => `
            <button type="button" class="bf-list-row bf-list-btn" data-ws-chat="${esc(c.id)}">
              <div class="bf-avatar-stack">
                ${c.participants.slice(0, 3).map((p) => providerLogo(p.providerId, 18)).join("")}
              </div>
              <div class="bf-list-main">
                <div class="bf-list-title">
                  <strong>${esc(c.title)}</strong>
                  <span class="bf-badge ${c.type === "group" ? "bf-badge-violet" : "bf-badge-neutral"}">${c.type === "group" ? "Group" : "1-on-1"}</span>
                </div>
                <p class="bf-list-sub">${c.messages.length ? esc(c.messages[c.messages.length - 1].content.slice(0, 72)) : "No messages yet"}</p>
              </div>
              <span class="bf-list-end">${uiIcon("chevron", 14)}</span>
            </button>`,
            )
            .join("")}
        </div>`
      : `<div class="bf-empty-inline">
          <p>No workspace conversations yet. Start a 1-on-1 or Multi-AI group discussion.</p>
          <button type="button" class="bf-btn bf-btn-xs bf-btn-primary" data-ws-new-chat style="margin-top:8px">${uiIcon("plus", 12)} Start conversation</button>
        </div>`;

    // Orchestra summary
    q("[data-ws-missions]").innerHTML = missions.length
      ? `<div class="bf-list">
          ${missions
            .slice(0, 4)
            .map(
              (m) => `
            <button type="button" class="bf-list-row bf-list-btn" data-ws-go="orchestrator">
              <div class="bf-avatar-stack">
                ${(m.participants ?? []).slice(0, 3).map((p) => providerLogo(p.providerId, 18)).join("")}
              </div>
              <div class="bf-list-main">
                <div class="bf-list-title"><strong>${esc(m.title)}</strong></div>
                <p class="bf-list-sub">${esc(m.project || "Workspace")} · ${(m.participants ?? []).length} agent${(m.participants ?? []).length === 1 ? "" : "s"}</p>
              </div>
              <span class="bf-status-pill is-${m.status === "running" ? "active" : m.status === "completed" ? "done" : m.status === "waiting_approval" ? "warn" : "neutral"}">${esc(m.status.replace("_", " "))}</span>
            </button>`,
            )
            .join("")}
        </div>`
      : `<p class="bf-empty-inline">No missions queued. Use Orchestra to coordinate multiple AIs on a shared objective.</p>`;

    // Accessible local projects (from real claude_storage)
    const activeProjects = storageProjects.filter((p) => p.chatCount > 0).slice(0, 5);
    q("[data-ws-projects]").innerHTML = activeProjects.length
      ? `<div class="bf-list">
          ${activeProjects
            .map(
              (p) => `
            <div class="bf-list-row">
              <span class="bf-folder-badge">${uiIcon("folder", 15)}</span>
              <div class="bf-list-main">
                <div class="bf-list-title"><strong>${esc(p.name)}</strong></div>
                <p class="bf-list-sub">${p.chatCount} local chat${p.chatCount === 1 ? "" : "s"} · ${esc(fileSize(p.bytes))}</p>
              </div>
              <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-ws-open-folder="${esc(p.path)}" title="Open Claude Code project folder">
                ${uiIcon("external", 12)}<span>Open</span>
              </button>
            </div>`,
            )
            .join("")}
        </div>`
      : `<p class="bf-empty-inline">No local Claude Code project history detected yet in <code>~/.claude/projects</code>.</p>`;
  }

  container.addEventListener("click", (event) => {
    const go = event.target.closest("[data-ws-go]");
    if (go) {
      onNavigate?.(go.dataset.wsGo);
      return;
    }

    if (event.target.closest("[data-ws-new-chat]")) {
      onNewChat?.();
      return;
    }

    const chatBtn = event.target.closest("[data-ws-chat]");
    if (chatBtn) {
      onOpenChat?.(chatBtn.dataset.wsChat);
      return;
    }

    const providerBtn = event.target.closest("[data-ws-provider]");
    if (providerBtn) {
      onStartProviderChat?.(providerBtn.dataset.wsProvider);
      return;
    }

    const focusBtn = event.target.closest("[data-ws-focus], [data-exec-focus]");
    if (focusBtn) {
      const key = focusBtn.dataset.wsFocus || focusBtn.dataset.execFocus;
      const s = (getSessions?.() ?? []).find((x) => x.key === key);
      if (s) bridge.focusSession(s);
      return;
    }

    const folderBtn = event.target.closest("[data-ws-open-folder]");
    if (folderBtn) {
      bridge.openProjectFolder(folderBtn.dataset.wsOpenFolder).catch(() => {});
    }
  });

  return { render };
}
