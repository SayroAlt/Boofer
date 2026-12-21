import {
  CHAT_STORE_KEY,
  createConversation,
  readConversations,
  searchWorkspaceIndex,
  writeConversations,
} from "../core/chat-store.js";
import {
  ORCHESTRA_KEY,
  readOrchestraMissions,
  writeOrchestraMissions,
} from "../core/orchestra-model.js";
import { PROVIDERS, getProvider, normalizeProviderId } from "../core/providers.js";
import { ACTIVE_STATES } from "../core/states.js";
import { createBooferBridge } from "../core/boofer-bridge.js";
import {
  createSandboxConversations,
  createSandboxMissions,
  createSandboxSessions,
  simulateMultiAiStream,
} from "../core/sandbox-fixtures.js";
import { createWorkspaceView } from "./workspace-view.js";
import { createChatView } from "./chat-view.js";
import { createEnhanceView } from "./enhance-view.js";
import { createOrchestraView } from "./orchestra-view.js";
import { providerLogo, uiIcon } from "./provider-icons.js";

const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

/**
 * Coordinates the unified Boofer Desktop Workspace:
 * - Sidebar (projects, providers, conversations, global search, quick nav)
 * - Global Search modal (Ctrl+K)
 * - New Conversation modal (1-on-1 or Multi-AI Group)
 * - Enhance modal (inline prompt upgrade from Chat / Orchestra / Reprompt)
 * - Workspace Home, Multi-AI Chat, Enhance, and Orchestra views
 */
export function createWorkspaceShell({ isTauri, call, emit, listen, navigate, getSettings }) {
  const bridge = createBooferBridge({
    isTauri,
    call,
    emit,
    listen,
    sandboxFixtures: isTauri ? null : { simulateMultiAiStream },
  });

  // State — production loads ONLY real persisted data (never sandbox fixtures!)
  let sessions = isTauri ? [] : createSandboxSessions();
  let runningApps = [];
  let storageProjects = [];
  let desktopApprovals = [];
  let received = false;
  let lastSeen = 0;

  let conversations = [];
  try {
    conversations = readConversations(localStorage);
  } catch {
    conversations = [];
  }
  if (!isTauri && conversations.length === 0) {
    conversations = createSandboxConversations();
  }
  let activeChatId = conversations[0]?.id ?? null;

  let missions = [];
  try {
    missions = readOrchestraMissions(localStorage);
  } catch {
    missions = [];
  }
  if (!isTauri && missions.length === 0) {
    missions = createSandboxMissions();
  }

  function persistConversations(next) {
    conversations = next;
    try {
      writeConversations(localStorage, next);
    } catch {
      // ignore quota errors
    }
    renderSidebarDynamic();
    workspaceView.render(viewContext());
  }

  function persistMissions(next) {
    missions = next;
    try {
      writeOrchestraMissions(localStorage, next);
    } catch {
      // ignore quota errors
    }
    renderSidebarDynamic();
    workspaceView.render(viewContext());
  }

  function viewContext() {
    const s = getSettings?.() ?? {};
    return {
      received,
      lastSeen,
      skin: s.skin || "classique",
      accessory: s.accessory || "aucun",
    };
  }

  // ---------- Modals (Global Search, New Conversation, Quick Enhance) ----------
  const modalsRoot = document.getElementById("bf-modals");
  modalsRoot.innerHTML = `
    <dialog id="bf-search-modal" class="bf-modal">
      <div class="bf-modal-card bf-search-card">
        <div class="bf-search-bar">
          ${uiIcon("search", 16)}
          <input id="bf-search-input" type="search" class="bf-search-input" placeholder="Search conversations, projects, missions, sessions, or jump to a view…" autocomplete="off" />
          <kbd class="bf-kbd">Esc</kbd>
        </div>
        <div id="bf-search-results" class="bf-search-results"></div>
      </div>
    </dialog>

    <dialog id="bf-newchat-modal" class="bf-modal">
      <form method="dialog" id="bf-newchat-form" class="bf-modal-card bf-newchat-card">
        <div class="bf-modal-head">
          <h3>New conversation</h3>
          <button type="button" class="bf-icon-btn" data-close-modal="bf-newchat-modal" aria-label="Close">${uiIcon("x", 16)}</button>
        </div>
        <div class="bf-segmented bf-full-seg" id="bf-newchat-mode">
          <button type="button" class="bf-seg-btn active" data-nc-mode="direct">Individual (1-on-1)</button>
          <button type="button" class="bf-seg-btn" data-nc-mode="group">${uiIcon("users", 13)} Multi-AI Group</button>
        </div>
        <div class="bf-form-row-2">
          <label class="bf-field">
            <span>Title (optional)</span>
            <input id="bf-nc-title" class="bf-input" maxlength="100" placeholder="Auto-named from first message" />
          </label>
          <label class="bf-field">
            <span>Project (optional)</span>
            <input id="bf-nc-project" class="bf-input" maxlength="100" placeholder="Boofer" />
          </label>
        </div>
        <div class="bf-field">
          <span id="bf-nc-agents-label">Choose an AI agent &amp; model</span>
          <div id="bf-nc-agents" class="bf-roster-picker"></div>
        </div>
        <div class="bf-form-actions">
          <button type="button" class="bf-btn bf-btn-ghost" data-close-modal="bf-newchat-modal">Cancel</button>
          <button type="submit" class="bf-btn bf-btn-primary">${uiIcon("chat", 14)}<span>Start conversation</span></button>
        </div>
      </form>
    </dialog>

    <dialog id="bf-enhance-modal" class="bf-modal bf-modal-wide">
      <div class="bf-modal-card bf-enhance-modal-card">
        <div class="bf-modal-head">
          <span>Quick Prompt Enhancement</span>
          <button type="button" class="bf-icon-btn" data-close-modal="bf-enhance-modal" aria-label="Close">${uiIcon("x", 16)}</button>
        </div>
        <div id="bf-enhance-modal-body"></div>
      </div>
    </dialog>
  `;

  const searchDialog = document.getElementById("bf-search-modal");
  const searchInput = document.getElementById("bf-search-input");
  const searchResults = document.getElementById("bf-search-results");
  const newChatDialog = document.getElementById("bf-newchat-modal");
  const enhanceDialog = document.getElementById("bf-enhance-modal");

  let enhanceModalAccept = null;
  const enhanceModalView = createEnhanceView(document.getElementById("bf-enhance-modal-body"), {
    bridge,
    compact: true,
    onAccept(payload) {
      enhanceDialog.close();
      enhanceModalAccept?.(payload);
    },
  });

  function openEnhanceModal({ prompt = "", targetAgent = "claude-code", mode = "smart", onAccept } = {}) {
    enhanceModalAccept = onAccept || null;
    enhanceModalView.setPrompt(prompt, { targetAgent, mode });
    if (!enhanceDialog.open) enhanceDialog.showModal();
  }

  // New conversation modal state
  let ncMode = "direct";
  let ncSelected = [{ providerId: "claude-code", model: getProvider("claude-code").defaultModel }];

  function renderNewChatAgents() {
    document.querySelectorAll("[data-nc-mode]").forEach((b) => b.classList.toggle("active", b.dataset.ncMode === ncMode));
    document.getElementById("bf-nc-agents-label").textContent =
      ncMode === "group" ? "Select 2 or more AIs to collaborate in one thread" : "Choose an AI agent & model";

    document.getElementById("bf-nc-agents").innerHTML = PROVIDERS.map((p) => {
      const picked = ncSelected.find((x) => x.providerId === p.id);
      return `
        <div class="bf-roster-row ${picked ? "selected" : ""}">
          <button type="button" class="bf-roster-toggle" data-nc-pick="${p.id}">
            <span class="bf-checkbox ${picked ? "checked" : ""}">${picked ? uiIcon("check", 11) : ""}</span>
            ${providerLogo(p.id, 18)}
            <span>${esc(p.name)}</span>
          </button>
          ${
            picked
              ? `<select class="bf-select-sm" data-nc-model="${p.id}">
                  ${p.models.map((m) => `<option value="${esc(m)}" ${m === picked.model ? "selected" : ""}>${esc(m)}</option>`).join("")}
                </select>`
              : `<span class="bf-hint-text">${esc(p.vendor)}</span>`
          }
        </div>`;
    }).join("");
  }

  function openNewChatModal({ mode = "direct", preselect = null } = {}) {
    ncMode = mode;
    if (preselect) {
      const pr = getProvider(preselect);
      ncSelected = [{ providerId: pr.id, model: pr.defaultModel }];
    } else if (mode === "group") {
      ncSelected = [
        { providerId: "claude-code", model: getProvider("claude-code").defaultModel },
        { providerId: "codex", model: getProvider("codex").defaultModel },
        { providerId: "gemini", model: getProvider("gemini").defaultModel },
      ];
    } else {
      ncSelected = [{ providerId: "claude-code", model: getProvider("claude-code").defaultModel }];
    }
    document.getElementById("bf-nc-title").value = "";
    document.getElementById("bf-nc-project").value = "";
    renderNewChatAgents();
    if (!newChatDialog.open) newChatDialog.showModal();
  }

  // Global search rendering
  function renderSearchResults() {
    const q = searchInput.value.trim();
    const quickPages = [
      { id: "overview", label: "Workspace Home", icon: "workspace" },
      { id: "chat", label: "Multi-AI Conversations", icon: "chat" },
      { id: "enhance", label: "Boofer Enhance", icon: "enhance" },
      { id: "orchestrator", label: "Boofer Orchestra", icon: "orchestra" },
      { id: "live", label: "Live Agents", icon: "live" },
      { id: "models", label: "Models & Budgets", icon: "models" },
      { id: "tokens", label: "Tokens & Reprompt", icon: "tokens" },
      { id: "storage", label: "Local Storage", icon: "storage" },
    ].filter((p) => !q || p.label.toLowerCase().includes(q.toLowerCase()));

    if (!q) {
      searchResults.innerHTML = `
        <div class="bf-search-group">
          <p class="bf-micro-label">Quick jump</p>
          ${quickPages
            .map(
              (p) => `
            <button type="button" class="bf-search-item" data-search-go="${p.id}">
              ${uiIcon(p.icon, 15)}<span>${esc(p.label)}</span>
            </button>`,
            )
            .join("")}
        </div>`;
      return;
    }

    const hits = searchWorkspaceIndex({
      query: q,
      conversations,
      storageProjects,
      missions,
      sessions,
    });

    const blocks = [];
    if (hits.conversations.length) {
      blocks.push(`
        <div class="bf-search-group">
          <p class="bf-micro-label">Conversations</p>
          ${hits.conversations
            .slice(0, 5)
            .map(
              (c) => `
            <button type="button" class="bf-search-item" data-search-chat="${esc(c.id)}">
              ${providerLogo(c.participants[0]?.providerId, 16)}
              <span>${esc(c.title)}</span>
              <span class="bf-meta-pill">${c.type === "group" ? "Group" : "1-on-1"}</span>
            </button>`,
            )
            .join("")}
        </div>`);
    }
    if (hits.missions.length) {
      blocks.push(`
        <div class="bf-search-group">
          <p class="bf-micro-label">Orchestra missions</p>
          ${hits.missions
            .slice(0, 5)
            .map(
              (m) => `
            <button type="button" class="bf-search-item" data-search-go="orchestrator">
              ${uiIcon("orchestra", 15)}
              <span>${esc(m.title)}</span>
              <span class="bf-meta-pill">${esc(m.status)}</span>
            </button>`,
            )
            .join("")}
        </div>`);
    }
    if (hits.projects.length) {
      blocks.push(`
        <div class="bf-search-group">
          <p class="bf-micro-label">Projects</p>
          ${hits.projects
            .slice(0, 5)
            .map(
              (p) => `
            <button type="button" class="bf-search-item" data-search-go="storage">
              ${uiIcon("folder", 15)}
              <span>${esc(p.name)}</span>
              <span class="bf-meta-pill">${p.chatCount} chats</span>
            </button>`,
            )
            .join("")}
        </div>`);
    }
    if (quickPages.length) {
      blocks.push(`
        <div class="bf-search-group">
          <p class="bf-micro-label">Views</p>
          ${quickPages
            .map(
              (p) => `
            <button type="button" class="bf-search-item" data-search-go="${p.id}">
              ${uiIcon(p.icon, 15)}<span>${esc(p.label)}</span>
            </button>`,
            )
            .join("")}
        </div>`);
    }

    searchResults.innerHTML = blocks.length ? blocks.join("") : `<p class="bf-empty-inline" style="padding:18px">No results for "${esc(q)}".</p>`;
  }

  function openSearch() {
    searchInput.value = "";
    renderSearchResults();
    if (!searchDialog.open) searchDialog.showModal();
    searchInput.focus();
  }

  // ---------- Mount 4 Product Views ----------
  const workspaceView = createWorkspaceView(document.getElementById("page-overview"), {
    bridge,
    getSessions: () => sessions,
    getRunningApps: () => runningApps,
    getConversations: () => conversations,
    getMissions: () => missions,
    getStorageProjects: () => storageProjects,
    getDesktopApprovals: () => desktopApprovals,
    onNavigate: navigate,
    onNewChat: () => openNewChatModal({ mode: "direct" }),
    onOpenChat(id) {
      activeChatId = id;
      chatView.render();
      navigate("chat");
    },
    onStartProviderChat(providerId) {
      openNewChatModal({ mode: "direct", preselect: providerId });
    },
  });

  const chatView = createChatView(document.getElementById("page-chat"), {
    bridge,
    getConversations: () => conversations,
    setConversations: persistConversations,
    getActiveId: () => activeChatId,
    setActiveId(id) {
      activeChatId = id;
      renderSidebarDynamic();
    },
    onOpenEnhanceModal: openEnhanceModal,
    onNewConversation: () => openNewChatModal({ mode: "group" }),
    onEscalateToOrchestra(conv) {
      orchestraView.openCreateWith({
        title: conv.title,
        project: conv.project,
        objective: conv.messages
          .filter((m) => m.role === "user")
          .slice(-2)
          .map((m) => m.content)
          .join("\n"),
        participants: conv.participants,
      });
      navigate("orchestrator");
    },
  });

  const enhanceView = createEnhanceView(document.getElementById("page-enhance"), {
    bridge,
    onUseInChat({ text, targetAgent }) {
      const existing = conversations.find((c) => c.participants.some((p) => p.providerId === targetAgent));
      if (existing) {
        activeChatId = existing.id;
      } else {
        const created = createConversation({ participants: [{ providerId: targetAgent }] });
        persistConversations([created, ...conversations]);
        activeChatId = created.id;
      }
      chatView.render();
      chatView.setDraft(text);
      navigate("chat");
    },
    onCreateMission({ objective, targetAgent }) {
      orchestraView.openCreateWith({
        objective,
        participants: [{ providerId: targetAgent, role: "Lead Architect" }],
      });
      navigate("orchestrator");
    },
  });

  const orchestraView = createOrchestraView(document.getElementById("page-orchestrator"), {
    bridge,
    getMissions: () => missions,
    setMissions: persistMissions,
    getSessions: () => sessions,
    getDesktopApprovals: () => desktopApprovals,
    async onResolveDesktopApproval(id, kind, allow) {
      if (kind === "guard") {
        await bridge.resolveDesktopGuard(Number(id), allow).catch(() => {});
      } else {
        await bridge.resolveDesktopPermission(Number(id), allow ? { behavior: "allow" } : { behavior: "deny" }).catch(() => {});
      }
      desktopApprovals = desktopApprovals.filter((a) => String(a.id) !== String(id));
      workspaceView.render(viewContext());
      orchestraView.render();
    },
    onOpenEnhanceModal: openEnhanceModal,
  });

  // ---------- Dynamic Sidebar Sections ----------
  function renderSidebarDynamic() {
    const provHost = document.getElementById("sb-providers");
    if (provHost) {
      provHost.innerHTML = PROVIDERS.map((p) => {
        const matching = sessions.filter((s) => normalizeProviderId(s.agent) === p.id);
        const isWorking = matching.some((s) => ACTIVE_STATES.has(s.state));
        const isAttn = matching.some((s) => ["attention", "error"].includes(s.state));
        const isOpen = runningApps.some((a) => normalizeProviderId(a.name) === p.id);
        const dotState = isAttn ? "attention" : isWorking ? "active" : matching.length || isOpen ? "online" : "offline";
        return `
          <button type="button" class="bf-sb-row" data-sb-provider="${p.id}" title="${esc(p.name)} · Click to start chat">
            ${providerLogo(p.id, 17)}
            <span class="bf-sb-label">${esc(p.shortName)}</span>
            <span class="bf-status-dot is-${dotState}"></span>
          </button>`;
      }).join("");
    }

    const convHost = document.getElementById("sb-conversations");
    if (convHost) {
      convHost.innerHTML = conversations.length
        ? conversations
            .slice(0, 7)
            .map(
              (c) => `
            <button type="button" class="bf-sb-row ${c.id === activeChatId ? "is-current" : ""}" data-sb-chat="${esc(c.id)}" title="${esc(c.title)}">
              ${c.type === "group" ? `<span class="bf-sb-group-ico">${uiIcon("users", 13)}</span>` : providerLogo(c.participants[0]?.providerId, 15)}
              <span class="bf-sb-label">${esc(c.title)}</span>
              ${c.type === "group" ? `<span class="bf-sb-count">${c.participants.length}</span>` : ""}
            </button>`,
            )
            .join("")
        : `<p class="bf-sb-empty">No chats yet</p>`;
    }

    const projHost = document.getElementById("sb-projects");
    if (projHost) {
      const active = storageProjects.filter((p) => p.chatCount > 0).slice(0, 5);
      projHost.innerHTML = active.length
        ? active
            .map(
              (p) => `
            <button type="button" class="bf-sb-row" data-sb-project="${esc(p.name)}" title="${esc(p.path)}">
              ${uiIcon("folder", 14)}
              <span class="bf-sb-label">${esc(p.name)}</span>
              <span class="bf-sb-count">${p.chatCount}</span>
            </button>`,
            )
            .join("")
        : `<p class="bf-sb-empty">No local projects</p>`;
    }

    const sandboxBadge = document.getElementById("sb-sandbox-pill");
    if (sandboxBadge) sandboxBadge.classList.toggle("hidden", !bridge.sandbox);
  }

  // ---------- Modal & Sidebar Event Delegation ----------
  document.getElementById("sb-search-btn")?.addEventListener("click", openSearch);
  document.getElementById("sb-new-chat")?.addEventListener("click", () => openNewChatModal({ mode: "direct" }));
  document.getElementById("sb-new-group")?.addEventListener("click", () => openNewChatModal({ mode: "group" }));
  document.getElementById("bf-mobile-search")?.addEventListener("click", openSearch);
  document.getElementById("bf-mobile-newchat")?.addEventListener("click", () => openNewChatModal({ mode: "direct" }));

  // Mobile/compact sidebar drawer toggle
  const sidebar = document.getElementById("rail");
  const backdrop = document.getElementById("bf-drawer-backdrop");
  function setDrawer(open) {
    sidebar?.classList.toggle("is-open", open);
    backdrop?.classList.toggle("hidden", !open);
  }
  document.getElementById("bf-mobile-menu")?.addEventListener("click", () => setDrawer(!sidebar?.classList.contains("is-open")));
  backdrop?.addEventListener("click", () => setDrawer(false));

  sidebar?.addEventListener("click", (event) => {
    const prov = event.target.closest("[data-sb-provider]");
    if (prov) {
      setDrawer(false);
      openNewChatModal({ mode: "direct", preselect: prov.dataset.sbProvider });
      return;
    }
    const chat = event.target.closest("[data-sb-chat]");
    if (chat) {
      setDrawer(false);
      activeChatId = chat.dataset.sbChat;
      chatView.render();
      renderSidebarDynamic();
      navigate("chat");
      return;
    }
    if (event.target.closest("[data-sb-project]")) {
      setDrawer(false);
      navigate("storage");
      return;
    }
    if (event.target.closest("[data-page]")) {
      setDrawer(false);
    }
  });

  modalsRoot.addEventListener("click", (event) => {
    const close = event.target.closest("[data-close-modal]");
    if (close) {
      document.getElementById(close.dataset.closeModal)?.close();
      return;
    }

    const modeBtn = event.target.closest("[data-nc-mode]");
    if (modeBtn) {
      ncMode = modeBtn.dataset.ncMode;
      if (ncMode === "direct" && ncSelected.length > 1) ncSelected = [ncSelected[0]];
      if (ncMode === "group" && ncSelected.length < 2) {
        const second = PROVIDERS.find((p) => p.id !== ncSelected[0]?.providerId) ?? PROVIDERS[1];
        ncSelected = [...ncSelected, { providerId: second.id, model: second.defaultModel }];
      }
      renderNewChatAgents();
      return;
    }

    const pick = event.target.closest("[data-nc-pick]");
    if (pick) {
      const id = pick.dataset.ncPick;
      const meta = getProvider(id);
      if (ncMode === "direct") {
        ncSelected = [{ providerId: id, model: meta.defaultModel }];
      } else {
        const exists = ncSelected.some((x) => x.providerId === id);
        if (exists && ncSelected.length > 1) {
          ncSelected = ncSelected.filter((x) => x.providerId !== id);
        } else if (!exists) {
          ncSelected = [...ncSelected, { providerId: id, model: meta.defaultModel }];
        }
      }
      renderNewChatAgents();
      return;
    }

    const go = event.target.closest("[data-search-go]");
    if (go) {
      searchDialog.close();
      navigate(go.dataset.searchGo);
      return;
    }

    const goChat = event.target.closest("[data-search-chat]");
    if (goChat) {
      searchDialog.close();
      activeChatId = goChat.dataset.searchChat;
      chatView.render();
      renderSidebarDynamic();
      navigate("chat");
    }
  });

  modalsRoot.addEventListener("change", (event) => {
    const modelSel = event.target.closest("[data-nc-model]");
    if (modelSel) {
      ncSelected = ncSelected.map((x) => (x.providerId === modelSel.dataset.ncModel ? { ...x, model: modelSel.value } : x));
    }
  });

  document.getElementById("bf-newchat-form").addEventListener("submit", (event) => {
    event.preventDefault();
    const conv = createConversation({
      title: document.getElementById("bf-nc-title").value,
      project: document.getElementById("bf-nc-project").value,
      type: ncMode,
      participants: ncSelected,
    });
    persistConversations([conv, ...conversations]);
    activeChatId = conv.id;
    newChatDialog.close();
    chatView.render();
    navigate("chat");
  });

  searchInput.addEventListener("input", renderSearchResults);

  // Global keyboard shortcut: Ctrl+K for Global Search
  window.addEventListener("keydown", (event) => {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
      event.preventDefault();
      if (searchDialog.open) searchDialog.close();
      else openSearch();
    }
  });

  // Cross-tab storage sync
  window.addEventListener("storage", (event) => {
    if (event.key === CHAT_STORE_KEY) {
      try {
        conversations = readConversations(localStorage);
        chatView.render();
        renderSidebarDynamic();
      } catch {
        // ignore
      }
    }
    if (event.key === ORCHESTRA_KEY) {
      try {
        missions = readOrchestraMissions(localStorage);
        orchestraView.render();
        workspaceView.render(viewContext());
      } catch {
        // ignore
      }
    }
  });

  // ---------- Live Tauri Telemetry Wiring (Verified Commands Only) ----------
  let pollTimer = null;
  bridge.onLiveSessions((list) => {
    sessions = list;
    received = true;
    lastSeen = Date.now();
    renderSidebarDynamic();
    workspaceView.render(viewContext());
    orchestraView.render();
  });

  bridge.onPermissionRequest((payload) => {
    desktopApprovals = [
      ...desktopApprovals.filter((a) => String(a.id) !== String(payload.id)),
      {
        id: payload.id,
        kind: "permission",
        title: `${payload.payload?.tool_name || "Tool"} permission`,
        command: payload.payload?.tool_input?.command || payload.payload?.tool_input?.file_path || "",
        risk: "medium",
      },
    ];
    workspaceView.render(viewContext());
    orchestraView.render();
  });

  bridge.onGuardRequest((payload) => {
    desktopApprovals = [
      ...desktopApprovals.filter((a) => String(a.id) !== String(payload.id)),
      {
        id: payload.id,
        kind: "guard",
        title: `Guard stop: ${payload.danger || "dangerous command"}`,
        command: payload.payload?.tool_input?.command || "",
        risk: "high",
      },
    ];
    workspaceView.render(viewContext());
    orchestraView.render();
  });

  async function refreshDesktopData() {
    bridge.requestLiveSessions().catch(() => {});
    runningApps = await bridge.getRunningApps();
    renderSidebarDynamic();
    workspaceView.render(viewContext());
  }

  bridge.refreshTokenCapabilities().then(() => {
    enhanceView.refresh();
  });
  bridge.getClaudeStorage().then((projects) => {
    if (Array.isArray(projects)) {
      storageProjects = projects;
      renderSidebarDynamic();
      workspaceView.render(viewContext());
    }
  }).catch(() => {});

  refreshDesktopData();
  pollTimer = setInterval(refreshDesktopData, 3000);
  renderSidebarDynamic();
  workspaceView.render(viewContext());

  return {
    bridge,
    openEnhanceModal,
    openNewChatModal,
    openSearch,
    onPageChange(page) {
      if (page === "overview") workspaceView.render(viewContext());
      if (page === "chat") chatView.render();
      if (page === "enhance") enhanceView.refresh();
      if (page === "orchestrator") orchestraView.render();
    },
    openEnhanceWith(text) {
      enhanceView.setPrompt(text);
      navigate("enhance");
    },
    destroy() {
      clearInterval(pollTimer);
    },
  };
}
