import {
  ROLES,
  STRATEGIES,
  appendOrchestraMessage,
  buildMissionHandoffBrief,
  computeMissionLayers,
  createCollaborativeMission,
  deleteOrchestraMission,
  getBlockers,
  resolveApprovalItem,
  transitionOrchestraMission,
} from "../core/orchestra-model.js";
import { PROVIDERS, getProvider } from "../core/providers.js";
import { clockTime } from "../core/format.js";
import { providerLogo, uiIcon } from "./provider-icons.js";

const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

const STATUS_META = {
  queued: { label: "Queued", tone: "neutral" },
  running: { label: "Running", tone: "active" },
  paused: { label: "Paused", tone: "muted" },
  waiting_approval: { label: "Waiting approval", tone: "warn" },
  completed: { label: "Completed", tone: "done" },
  stopped: { label: "Stopped", tone: "muted" },
  error: { label: "Error", tone: "error" },
};

const AGENT_STATUS_LABEL = {
  idle: "Idle",
  working: "Working",
  communicating: "Communicating",
  waiting: "Waiting",
  paused: "Paused",
  done: "Done",
  stopped: "Stopped",
  error: "Error",
};

/**
 * Boofer Orchestra — Collaborative Multi-Agent Control Center (`#page-orchestrator`).
 */
export function createOrchestraView(
  container,
  {
    bridge,
    getMissions,
    setMissions,
    getSessions,
    getDesktopApprovals,
    onResolveDesktopApproval,
    onOpenEnhanceModal,
  },
) {
  let viewMode = "graph"; // "graph" | "board"
  let selectedId = null;
  let inspectorTab = "agents"; // "agents" | "discussion" | "approvals" | "files"
  let composeOpen = false;
  let notice = "";
  let noticeTone = "muted";
  let draftParticipants = [
    { providerId: "claude-code", role: "Lead Architect", model: getProvider("claude-code").defaultModel },
    { providerId: "codex", role: "QA & Verification", model: getProvider("codex").defaultModel },
  ];
  let draftObjective = "";

  container.innerHTML = `
    <div class="bf-orchestra">
      <div class="bf-view-header">
        <div class="bf-view-title">
          <span class="bf-title-icon">${uiIcon("orchestra", 18)}</span>
          <div>
            <h2>Boofer Orchestra</h2>
            <p class="bf-subtitle">Supervise collaborative multi-agent missions, dependencies, inter-agent threads, and approvals.</p>
          </div>
        </div>
        <div class="bf-header-actions">
          <div class="bf-segmented" role="tablist" aria-label="Orchestra layout">
            <button type="button" class="bf-seg-btn active" data-orch-view="graph">Collaboration Graph</button>
            <button type="button" class="bf-seg-btn" data-orch-view="board">Mission Board</button>
          </div>
          <button type="button" class="bf-btn bf-btn-primary" data-orch-new>
            ${uiIcon("plus", 14)}<span>New mission</span>
          </button>
        </div>
      </div>

      <div class="bf-runtime-bar" data-orch-runtime></div>
      <div class="bf-orch-notice hidden" data-orch-notice role="status" aria-live="polite"></div>

      <div class="bf-orch-stats" data-orch-stats></div>

      <section class="bf-card bf-orch-composer hidden" data-orch-composer></section>

      <section class="bf-card bf-orch-canvas" data-orch-canvas></section>

      <section class="bf-card bf-orch-inspector" data-orch-inspector></section>
    </div>
  `;

  const q = (sel) => container.querySelector(sel);

  function showNotice(text, tone = "muted") {
    notice = text;
    noticeTone = tone;
    const el = q("[data-orch-notice]");
    el.textContent = text;
    el.dataset.tone = tone;
    el.classList.toggle("hidden", !text);
  }

  function selectedMission(missions) {
    if (!missions.length) return null;
    return missions.find((m) => m.id === selectedId) ?? missions.find((m) => m.status === "running") ?? missions[0];
  }

  function renderRuntime() {
    const info = bridge.orchestraRuntimeInfo();
    const desktopPending = (getDesktopApprovals?.() ?? []).length;
    q("[data-orch-runtime]").innerHTML = `
      <span class="bf-runtime-pill is-${info.connected ? "live" : info.mode === "sandbox" ? "sandbox" : "local"}">
        <span class="bf-pulse-dot"></span>
        ${info.connected ? "Contract engine connected" : info.mode === "sandbox" ? "Browser Preview Sandbox" : "Local Coordination + Live Desktop Sessions"}
      </span>
      <span class="bf-runtime-note">${esc(info.note)}</span>
      ${desktopPending ? `<span class="bf-badge bf-badge-warn">${desktopPending} live approval${desktopPending > 1 ? "s" : ""} pending</span>` : ""}`;
  }

  function renderStats(missions) {
    const running = missions.filter((m) => m.status === "running").length;
    const waiting = missions.filter((m) => m.status === "waiting_approval" || (m.approvals ?? []).some((a) => a.status === "pending")).length;
    const blocked = missions.filter((m) => m.status === "queued" && getBlockers(m, missions).length > 0).length;
    const completed = missions.filter((m) => m.status === "completed").length;

    q("[data-orch-stats]").innerHTML = [
      ["Active missions", running, "active"],
      ["Waiting approval", waiting, waiting ? "warn" : "neutral"],
      ["Blocked by deps", blocked, "neutral"],
      ["Completed", completed, "done"],
    ]
      .map(
        ([label, value, tone]) => `
      <div class="bf-kpi-card is-${tone}">
        <span class="bf-kpi-val">${value}</span>
        <span class="bf-kpi-label">${label}</span>
      </div>`,
      )
      .join("");
  }

  function renderComposer(missions) {
    const box = q("[data-orch-composer]");
    box.classList.toggle("hidden", !composeOpen);
    if (!composeOpen) return;

    box.innerHTML = `
      <div class="bf-card-head">
        <h3>Create collaborative mission</h3>
        <button type="button" class="bf-icon-btn" data-orch-close-compose aria-label="Close composer">${uiIcon("x", 15)}</button>
      </div>
      <form class="bf-orch-form" data-orch-form>
        <div class="bf-form-row-2">
          <label class="bf-field">
            <span>Mission title</span>
            <input name="title" class="bf-input" required maxlength="160" placeholder="e.g. Build multi-AI streaming pipeline" />
          </label>
          <label class="bf-field">
            <span>Project</span>
            <input name="project" class="bf-input" maxlength="140" placeholder="Boofer" />
          </label>
        </div>

        <label class="bf-field">
          <div class="bf-field-head">
            <span>Objective &amp; deliverables</span>
            <button type="button" class="bf-link-btn" data-orch-enhance-draft>${uiIcon("enhance", 12)} Optimize with Enhance</button>
          </div>
          <textarea name="objective" class="bf-textarea" rows="3" required maxlength="12000"
            placeholder="Describe the goal, constraints, files in scope, and verification criteria.">${esc(draftObjective)}</textarea>
        </label>

        <div class="bf-field">
          <span>Orchestration strategy</span>
          <div class="bf-strategy-grid">
            ${STRATEGIES.map(
              (s, idx) => `
              <label class="bf-strategy-card">
                <input type="radio" name="strategy" value="${s.id}" ${idx === 0 ? "checked" : ""} />
                <div>
                  <strong>${esc(s.name)}</strong>
                  <p>${esc(s.description)}</p>
                </div>
              </label>`,
            ).join("")}
          </div>
        </div>

        <div class="bf-field">
          <span>Participating agents &amp; roles</span>
          <div class="bf-roster-picker">
            ${PROVIDERS.map((p) => {
              const picked = draftParticipants.find((dp) => dp.providerId === p.id);
              return `
              <div class="bf-roster-row ${picked ? "selected" : ""}">
                <button type="button" class="bf-roster-toggle" data-draft-toggle="${p.id}">
                  <span class="bf-checkbox ${picked ? "checked" : ""}">${picked ? uiIcon("check", 11) : ""}</span>
                  ${providerLogo(p.id, 18)}
                  <span>${esc(p.name)}</span>
                </button>
                ${
                  picked
                    ? `<select class="bf-select-sm" data-draft-role="${p.id}" aria-label="Role for ${esc(p.name)}">
                        ${ROLES.map((r) => `<option value="${esc(r)}" ${r === picked.role ? "selected" : ""}>${esc(r)}</option>`).join("")}
                      </select>
                      <select class="bf-select-sm" data-draft-model="${p.id}" aria-label="Model for ${esc(p.name)}">
                        ${p.models.map((m) => `<option value="${esc(m)}" ${m === picked.model ? "selected" : ""}>${esc(m)}</option>`).join("")}
                      </select>`
                    : `<span class="bf-hint-text">Click to include</span>`
                }
              </div>`;
            }).join("")}
          </div>
        </div>

        ${
          missions.length
            ? `<div class="bf-field">
                <span>Dependencies (must complete before this mission starts)</span>
                <div class="bf-dep-chips">
                  ${missions
                    .map(
                      (m) => `
                    <label class="bf-dep-check">
                      <input type="checkbox" name="dependsOn" value="${esc(m.id)}" />
                      <span>${esc(m.title)}</span>
                    </label>`,
                    )
                    .join("")}
                </div>
              </div>`
            : ""
        }

        <div class="bf-form-actions">
          <button type="button" class="bf-btn bf-btn-ghost" data-orch-close-compose>Cancel</button>
          <button type="submit" class="bf-btn bf-btn-primary">${uiIcon("plus", 14)}<span>Create mission</span></button>
        </div>
      </form>`;
  }

  function renderCanvas(missions, active) {
    const canvas = q("[data-orch-canvas]");
    container.querySelectorAll("[data-orch-view]").forEach((b) => b.classList.toggle("active", b.dataset.orchView === viewMode));

    if (!missions.length) {
      canvas.innerHTML = `
        <div class="bf-empty-state">
          <div class="bf-empty-icon">${uiIcon("orchestra", 28)}</div>
          <h3>No collaborative missions yet</h3>
          <p>Create your first multi-agent mission to map dependencies, assign roles across Claude Code, Codex, Gemini, ChatGPT, and Antigravity, and track live progress.</p>
          <button type="button" class="bf-btn bf-btn-primary" data-orch-new>${uiIcon("plus", 14)}<span>Create mission</span></button>
        </div>`;
      return;
    }

    if (viewMode === "board") {
      const lanes = [
        ["Queued & Blocked", (m) => m.status === "queued"],
        ["Active & Waiting", (m) => ["running", "paused", "waiting_approval"].includes(m.status)],
        ["Completed & Stopped", (m) => ["completed", "stopped", "error"].includes(m.status)],
      ];
      canvas.innerHTML = `
        <div class="bf-orch-board">
          ${lanes
            .map(([title, pred]) => {
              const list = missions.filter(pred);
              return `
              <div class="bf-orch-lane">
                <div class="bf-lane-head"><h4>${title}</h4><span>${list.length}</span></div>
                ${
                  list.length
                    ? list.map((m) => renderMissionNode(m, missions, active?.id === m.id)).join("")
                    : `<p class="bf-empty-inline">No missions in this stage.</p>`
                }
              </div>`;
            })
            .join("")}
        </div>`;
      return;
    }

    // Visual Collaboration Graph: layered DAG columns + dependency badges
    const layers = computeMissionLayers(missions);
    canvas.innerHTML = `
      <div class="bf-card-head">
        <div>
          <h3>Visual collaboration topology</h3>
          <p class="bf-hint-text">Select a mission node to inspect live agent progress, inter-agent discussion, files, and approvals.</p>
        </div>
        <div class="bf-legend-row">
          <span class="bf-legend-item"><i class="bf-dot is-active"></i>Working</span>
          <span class="bf-legend-item"><i class="bf-dot is-comm"></i>Communicating</span>
          <span class="bf-legend-item"><i class="bf-dot is-warn"></i>Needs approval</span>
          <span class="bf-legend-item"><i class="bf-dot is-done"></i>Done</span>
        </div>
      </div>
      <div class="bf-dag-wrap" data-dag-wrap>
        <svg class="bf-dag-svg" data-dag-svg aria-hidden="true"></svg>
        <div class="bf-dag-columns">
          ${layers
            .map(
              (col, idx) => `
            <div class="bf-dag-col">
              <div class="bf-dag-col-label">Stage ${idx + 1}</div>
              ${col.map((m) => renderMissionNode(m, missions, active?.id === m.id)).join("")}
            </div>`,
            )
            .join("")}
        </div>
      </div>`;

    requestAnimationFrame(() => drawDagEdges(missions));
  }

  function renderMissionNode(m, missions, isSelected) {
    const meta = STATUS_META[m.status] ?? STATUS_META.queued;
    const blockers = getBlockers(m, missions);
    const pendingApprovals = (m.approvals ?? []).filter((a) => a.status === "pending").length;
    const avgProgress = m.participants?.length
      ? Math.round(m.participants.reduce((s, p) => s + (p.progress || 0), 0) / m.participants.length)
      : 0;
    const strat = STRATEGIES.find((s) => s.id === m.strategy)?.name ?? m.strategy;

    return `
      <article class="bf-mission-node ${isSelected ? "selected" : ""} is-${meta.tone}" data-select-mission="${esc(m.id)}">
        <div class="bf-node-top">
          <span class="bf-node-project">${esc(m.project || "Workspace")} · ${esc(strat)}</span>
          <span class="bf-status-pill is-${meta.tone}">${esc(meta.label)}</span>
        </div>
        <h4 class="bf-node-title">${esc(m.title)}</h4>
        <div class="bf-node-agents">
          ${(m.participants ?? [])
            .map((p) => {
              const pr = getProvider(p.providerId);
              return `
              <span class="bf-node-agent is-${esc(p.status)}" title="${esc(`${pr.name} (${p.role}) — ${p.currentStep || p.status}`)}">
                ${providerLogo(pr.id, 16)}
                <span class="bf-node-agent-name">${esc(pr.shortName)}</span>
                <span class="bf-agent-dot is-${esc(p.status)}"></span>
              </span>`;
            })
            .join("")}
        </div>
        <div class="bf-node-progress">
          <div class="bf-bar-track"><div class="bf-bar-fill is-${meta.tone}" style="width:${m.status === "completed" ? 100 : avgProgress}%"></div></div>
          <span class="bf-tabular">${m.status === "completed" ? 100 : avgProgress}%</span>
        </div>
        ${blockers.length ? `<p class="bf-node-blocker">${uiIcon("link", 11)} Waiting for: ${esc(blockers.map((b) => b.title).join(", "))}</p>` : ""}
        ${pendingApprovals ? `<p class="bf-node-approval">${uiIcon("shield", 11)} ${pendingApprovals} authorization request${pendingApprovals > 1 ? "s" : ""}</p>` : ""}
      </article>`;
  }

  function drawDagEdges(missions) {
    const wrap = q("[data-dag-wrap]");
    const svg = q("[data-dag-svg]");
    if (!wrap || !svg) return;
    const wrapRect = wrap.getBoundingClientRect();
    svg.setAttribute("width", String(wrap.scrollWidth));
    svg.setAttribute("height", String(wrap.scrollHeight));
    const paths = [];

    for (const m of missions) {
      if (!m.dependsOn?.length) continue;
      const toEl = wrap.querySelector(`[data-select-mission="${CSS.escape(m.id)}"]`);
      if (!toEl) continue;
      const toRect = toEl.getBoundingClientRect();
      const x2 = toRect.left - wrapRect.left + wrap.scrollLeft;
      const y2 = toRect.top - wrapRect.top + wrap.scrollTop + toRect.height / 2;

      for (const depId of m.dependsOn) {
        const fromEl = wrap.querySelector(`[data-select-mission="${CSS.escape(depId)}"]`);
        if (!fromEl) continue;
        const fromRect = fromEl.getBoundingClientRect();
        const x1 = fromRect.right - wrapRect.left + wrap.scrollLeft;
        const y1 = fromRect.top - wrapRect.top + wrap.scrollTop + fromRect.height / 2;
        const cx = (x1 + x2) / 2;
        const depMission = missions.find((x) => x.id === depId);
        const cls =
          m.status === "running"
            ? "bf-edge is-active"
            : depMission?.status === "completed"
              ? "bf-edge is-done"
              : "bf-edge";
        paths.push(`<path class="${cls}" d="M ${x1} ${y1} C ${cx} ${y1}, ${cx} ${y2}, ${x2} ${y2}" />`);
      }
    }
    svg.innerHTML = paths.join("");
  }

  function renderInspector(mission, missions) {
    const el = q("[data-orch-inspector]");
    if (!mission) {
      el.classList.add("hidden");
      return;
    }
    el.classList.remove("hidden");

    const meta = STATUS_META[mission.status] ?? STATUS_META.queued;
    const blockers = getBlockers(mission, missions);
    const sessions = getSessions?.() ?? [];
    const pendingMissionApprovals = (mission.approvals ?? []).filter((a) => a.status === "pending");
    const desktopApprovals = getDesktopApprovals?.() ?? [];
    const totalPendingApprovals = pendingMissionApprovals.length + desktopApprovals.length;
    const hasDependents = missions.some((other) => (other.dependsOn ?? []).includes(mission.id));

    let tabBody = "";

    if (inspectorTab === "agents") {
      tabBody = `
        <div class="bf-orch-objective">
          <span class="bf-micro-label">Objective</span>
          <p>${esc(mission.objective)}</p>
        </div>
        <div class="bf-agent-cards">
          ${(mission.participants ?? [])
            .map((p) => {
              const pr = getProvider(p.providerId);
              const linked = sessions.find((s) => s.key === p.linkedSessionKey);
              return `
              <div class="bf-orch-agent-card" style="--provider-color:${pr.color}">
                <div class="bf-orch-agent-head">
                  ${providerLogo(pr.id, 22)}
                  <div class="bf-orch-agent-id">
                    <strong>${esc(pr.name)}</strong>
                    <span>${esc(p.role)}${p.model ? ` · ${esc(p.model)}` : ""}</span>
                  </div>
                  <span class="bf-status-pill is-${esc(p.status)}">${esc(AGENT_STATUS_LABEL[p.status] || p.status)}</span>
                </div>
                <p class="bf-orch-step">${esc(linked?.label || p.currentStep || "Standing by")}</p>
                <div class="bf-node-progress">
                  <div class="bf-bar-track"><div class="bf-bar-fill" style="width:${linked?.progress != null ? Math.round(linked.progress * 100) : p.progress || 0}%;background:${pr.color}"></div></div>
                  <span class="bf-tabular">${linked?.progress != null ? Math.round(linked.progress * 100) : p.progress || 0}%</span>
                </div>
                <div class="bf-orch-link-row">
                  <select class="bf-select-sm" data-link-session="${esc(p.providerId)}" aria-label="Link live desktop session for ${esc(pr.name)}">
                    <option value="">No linked desktop session</option>
                    ${sessions
                      .map((s) => `<option value="${esc(s.key)}" ${s.key === p.linkedSessionKey ? "selected" : ""}>${esc(`${s.project || s.agent} · ${s.agent}`)}</option>`)
                      .join("")}
                  </select>
                  ${
                    linked && bridge.capabilities.windowFocus
                      ? `<button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-focus-session="${esc(linked.key)}">${uiIcon("external", 12)} Focus</button>`
                      : ""
                  }
                </div>
              </div>`;
            })
            .join("")}
        </div>`;
    } else if (inspectorTab === "discussion") {
      const msgs = mission.messages ?? [];
      tabBody = `
        <div class="bf-orch-feed">
          ${
            msgs.length
              ? msgs
                  .map((msg) => {
                    const isUser = msg.from === "user";
                    const fromMeta = isUser ? null : getProvider(msg.from);
                    const toMeta = msg.to && msg.to !== "all" ? getProvider(msg.to) : null;
                    return `
                    <div class="bf-orch-msg ${isUser ? "is-user" : ""}">
                      <div class="bf-orch-msg-head">
                        ${isUser ? `<span class="bf-user-dot">You</span>` : `${providerLogo(fromMeta.id, 18)}<strong>${esc(fromMeta.name)}</strong>`}
                        <span class="bf-reply-pill">→ ${toMeta ? esc(toMeta.shortName) : "All"}</span>
                        <span class="bf-badge bf-badge-neutral">${esc(msg.kind)}</span>
                        <span class="bf-msg-time">${clockTime(msg.timestamp)}</span>
                      </div>
                      <p>${esc(msg.text)}</p>
                    </div>`;
                  })
                  .join("")
              : `<p class="bf-empty-inline">No agent exchanges yet. Intervene below to direct the participating agents.</p>`
          }
        </div>
        <form class="bf-orch-intervene" data-orch-intervene>
          <select name="to" class="bf-select-sm" aria-label="Target agent">
            <option value="all">@All participants</option>
            ${(mission.participants ?? []).map((p) => `<option value="${esc(p.providerId)}">${esc(getProvider(p.providerId).mention)}</option>`).join("")}
          </select>
          <input name="text" class="bf-input" placeholder="Intervene in the discussion… e.g. Prioritize responsive layout before polish" required />
          <button type="submit" class="bf-btn bf-btn-primary bf-btn-xs">${uiIcon("send", 13)}<span>Send</span></button>
        </form>`;
    } else if (inspectorTab === "approvals") {
      const list = mission.approvals ?? [];
      tabBody = `
        <div class="bf-approvals-stack">
          ${
            desktopApprovals.length
              ? `<div class="bf-subblock">
                  <span class="bf-micro-label">Live Desktop Approvals (Claude Code)</span>
                  ${desktopApprovals
                    .map(
                      (a) => `
                    <div class="bf-approval-card is-pending">
                      <div class="bf-approval-head">
                        ${uiIcon("shield", 15)}
                        <div>
                          <strong>${esc(a.title)}</strong>
                          ${a.command ? `<code class="bf-approval-cmd">${esc(a.command)}</code>` : ""}
                        </div>
                        <span class="bf-risk-tag is-${esc(a.risk || "high")}">${esc(a.kind)}</span>
                      </div>
                      <div class="bf-approval-btns">
                        <button type="button" class="bf-btn bf-btn-xs bf-btn-primary" data-desktop-approve="${esc(a.id)}" data-desktop-kind="${esc(a.kind)}">${uiIcon("check", 13)} Approve</button>
                        <button type="button" class="bf-btn bf-btn-xs bf-btn-danger" data-desktop-deny="${esc(a.id)}" data-desktop-kind="${esc(a.kind)}">${uiIcon("x", 13)} Deny</button>
                      </div>
                    </div>`,
                    )
                    .join("")}
                </div>`
              : ""
          }
          ${
            list.length
              ? list
                  .map((a) => {
                    const pr = getProvider(a.agentId);
                    return `
                    <div class="bf-approval-card is-${esc(a.status)}">
                      <div class="bf-approval-head">
                        ${providerLogo(pr.id, 18)}
                        <div>
                          <strong>${esc(pr.name)} · ${esc(a.action)}</strong>
                          ${a.command ? `<code class="bf-approval-cmd">${esc(a.command)}</code>` : ""}
                        </div>
                        <span class="bf-risk-tag is-${esc(a.risk || "medium")}">${esc(a.risk || "medium")}</span>
                      </div>
                      ${
                        a.status === "pending"
                          ? `<div class="bf-approval-btns">
                              <button type="button" class="bf-btn bf-btn-xs bf-btn-primary" data-orch-approve="${esc(a.id)}">${uiIcon("check", 13)} Approve</button>
                              <button type="button" class="bf-btn bf-btn-xs bf-btn-danger" data-orch-deny="${esc(a.id)}">${uiIcon("x", 13)} Deny</button>
                            </div>`
                          : `<p class="bf-approval-resolved">Status: <strong>${esc(a.status)}</strong></p>`
                      }
                    </div>`;
                  })
                  .join("")
              : !desktopApprovals.length
                ? `<p class="bf-empty-inline">No pending or historical authorizations for this mission.</p>`
                : ""
          }
        </div>`;
    } else {
      const files = mission.filesModified ?? [];
      tabBody = `
        <div class="bf-files-results">
          ${mission.error ? `<div class="bf-error-box">${uiIcon("alert", 15)}<div><strong>Mission error</strong><p>${esc(mission.error)}</p></div></div>` : ""}
          ${mission.result ? `<div class="bf-result-box">${uiIcon("check", 15)}<div><strong>Outcome summary</strong><p>${esc(mission.result)}</p></div></div>` : ""}
          <span class="bf-micro-label">Modified files (${files.length})</span>
          ${
            files.length
              ? `<ul class="bf-file-list">
                  ${files
                    .map((f) => {
                      const pr = getProvider(f.agentId);
                      return `
                      <li class="bf-file-row">
                        <span class="bf-file-status is-${esc(f.status || "M")}">${esc(f.status || "M")}</span>
                        <code class="bf-file-path">${esc(f.path)}</code>
                        <span class="bf-file-summary">${esc(f.summary || "")}</span>
                        <span class="bf-file-agent" title="${esc(pr.name)}">${providerLogo(pr.id, 15)}</span>
                      </li>`;
                    })
                    .join("")}
                </ul>`
              : `<p class="bf-empty-inline">No modified files reported yet for this mission.</p>`
          }
        </div>`;
    }

    el.innerHTML = `
      <div class="bf-inspector-head">
        <div>
          <div class="bf-chat-title-row">
            <h3>${esc(mission.title)}</h3>
            <span class="bf-status-pill is-${meta.tone}">${esc(meta.label)}</span>
          </div>
          <p class="bf-hint-text">
            ${esc(mission.project || "Workspace")} · ${esc(STRATEGIES.find((s) => s.id === mission.strategy)?.name ?? mission.strategy)}
            ${blockers.length ? ` · Blocked by ${esc(blockers.map((b) => b.title).join(", "))}` : ""}
          </p>
        </div>
        <div class="bf-inspector-controls">
          ${["queued", "stopped", "error"].includes(mission.status) ? `<button type="button" class="bf-btn bf-btn-xs bf-btn-primary" data-orch-action="start" ${blockers.length ? `disabled title="Complete prerequisite first"` : ""}>${uiIcon("play", 12)} Start</button>` : ""}
          ${["running", "waiting_approval"].includes(mission.status) ? `<button type="button" class="bf-btn bf-btn-xs bf-btn-secondary" data-orch-action="pause">${uiIcon("pause", 12)} Pause</button>` : ""}
          ${mission.status === "paused" ? `<button type="button" class="bf-btn bf-btn-xs bf-btn-primary" data-orch-action="resume">${uiIcon("play", 12)} Resume</button>` : ""}
          ${["running", "paused", "waiting_approval"].includes(mission.status) ? `<button type="button" class="bf-btn bf-btn-xs bf-btn-danger" data-orch-action="stop">${uiIcon("stop", 12)} Stop</button>` : ""}
          ${["running", "paused"].includes(mission.status) ? `<button type="button" class="bf-btn bf-btn-xs bf-btn-accent" data-orch-action="complete">${uiIcon("check", 12)} Mark done</button>` : ""}
          ${["completed", "stopped", "error"].includes(mission.status) ? `<button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-orch-action="requeue">Requeue</button>` : ""}
          <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-orch-copy-brief>${uiIcon("copy", 12)} Copy brief</button>
          <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-orch-delete ${hasDependents ? `disabled title="Other missions depend on this one"` : ""}>${uiIcon("trash", 12)}</button>
        </div>
      </div>

      <div class="bf-tab-strip bf-inspector-tabs" role="tablist">
        <button type="button" class="bf-tab-btn ${inspectorTab === "agents" ? "active" : ""}" data-orch-tab="agents">Agents &amp; Progress (${mission.participants?.length ?? 0})</button>
        <button type="button" class="bf-tab-btn ${inspectorTab === "discussion" ? "active" : ""}" data-orch-tab="discussion">Agent Discussion (${mission.messages?.length ?? 0})</button>
        <button type="button" class="bf-tab-btn ${inspectorTab === "approvals" ? "active" : ""}" data-orch-tab="approvals">Approvals ${totalPendingApprovals ? `<span class="bf-count-badge is-warn">${totalPendingApprovals}</span>` : ""}</button>
        <button type="button" class="bf-tab-btn ${inspectorTab === "files" ? "active" : ""}" data-orch-tab="files">Files &amp; Results (${mission.filesModified?.length ?? 0})</button>
      </div>

      <div class="bf-inspector-body">${tabBody}</div>`;
  }

  function render() {
    const missions = getMissions();
    const active = selectedMission(missions);
    if (active) selectedId = active.id;
    renderRuntime();
    renderStats(missions);
    renderComposer(missions);
    renderCanvas(missions, active);
    renderInspector(active, missions);
  }

  // Event listeners
  container.addEventListener("click", async (event) => {
    const viewBtn = event.target.closest("[data-orch-view]");
    if (viewBtn) {
      viewMode = viewBtn.dataset.orchView;
      render();
      return;
    }

    if (event.target.closest("[data-orch-new]")) {
      composeOpen = true;
      render();
      return;
    }

    if (event.target.closest("[data-orch-close-compose]")) {
      composeOpen = false;
      render();
      return;
    }

    const draftToggle = event.target.closest("[data-draft-toggle]");
    if (draftToggle) {
      const id = draftToggle.dataset.draftToggle;
      const exists = draftParticipants.some((p) => p.providerId === id);
      if (exists) {
        if (draftParticipants.length > 1) {
          draftParticipants = draftParticipants.filter((p) => p.providerId !== id);
        }
      } else {
        const meta = getProvider(id);
        draftParticipants = [...draftParticipants, { providerId: id, role: ROLES[draftParticipants.length % ROLES.length], model: meta.defaultModel }];
      }
      renderComposer(getMissions());
      return;
    }

    if (event.target.closest("[data-orch-enhance-draft]")) {
      const ta = container.querySelector('[data-orch-form] textarea[name="objective"]');
      onOpenEnhanceModal?.({
        prompt: ta?.value || draftObjective,
        targetAgent: draftParticipants[0]?.providerId || "claude-code",
        onAccept({ text }) {
          draftObjective = text;
          if (ta) ta.value = text;
        },
      });
      return;
    }

    const selectNode = event.target.closest("[data-select-mission]");
    if (selectNode) {
      selectedId = selectNode.dataset.selectMission;
      render();
      return;
    }

    const tabBtn = event.target.closest("[data-orch-tab]");
    if (tabBtn) {
      inspectorTab = tabBtn.dataset.orchTab;
      render();
      return;
    }

    const actionBtn = event.target.closest("[data-orch-action]");
    if (actionBtn) {
      const missions = getMissions();
      const active = selectedMission(missions);
      if (!active) return;
      try {
        const next = transitionOrchestraMission(missions, active.id, actionBtn.dataset.orchAction);
        setMissions(next);
        showNotice(`Mission "${active.title}" updated (${actionBtn.dataset.orchAction}).`, "ok");
        render();
      } catch (err) {
        showNotice(err.message || String(err), "error");
      }
      return;
    }

    if (event.target.closest("[data-orch-copy-brief]")) {
      const missions = getMissions();
      const active = selectedMission(missions);
      if (!active) return;
      try {
        await bridge.writeClipboard(buildMissionHandoffBrief(active, missions));
        showNotice("Mission handoff brief copied to clipboard.", "ok");
      } catch (err) {
        showNotice(`Could not copy brief: ${err.message}`, "error");
      }
      return;
    }

    if (event.target.closest("[data-orch-delete]")) {
      const missions = getMissions();
      const active = selectedMission(missions);
      if (!active) return;
      if (!window.confirm(`Delete mission "${active.title}"?`)) return;
      try {
        setMissions(deleteOrchestraMission(missions, active.id));
        selectedId = null;
        showNotice("Mission deleted.", "ok");
        render();
      } catch (err) {
        showNotice(err.message || String(err), "error");
      }
      return;
    }

    const focusBtn = event.target.closest("[data-focus-session]");
    if (focusBtn) {
      const session = (getSessions?.() ?? []).find((s) => s.key === focusBtn.dataset.focusSession);
      if (session) bridge.focusSession(session);
      return;
    }

    const approveBtn = event.target.closest("[data-orch-approve]");
    if (approveBtn) {
      const missions = getMissions();
      const active = selectedMission(missions);
      if (!active) return;
      setMissions(resolveApprovalItem(missions, active.id, approveBtn.dataset.orchApprove, "approved"));
      showNotice("Action approved.", "ok");
      render();
      return;
    }

    const denyBtn = event.target.closest("[data-orch-deny]");
    if (denyBtn) {
      const missions = getMissions();
      const active = selectedMission(missions);
      if (!active) return;
      setMissions(resolveApprovalItem(missions, active.id, denyBtn.dataset.orchDeny, "denied"));
      showNotice("Action denied — mission paused for safety.", "muted");
      render();
      return;
    }

    const deskApprove = event.target.closest("[data-desktop-approve]");
    if (deskApprove) {
      onResolveDesktopApproval?.(deskApprove.dataset.desktopApprove, deskApprove.dataset.desktopKind, true);
      showNotice("Live desktop approval granted.", "ok");
      render();
      return;
    }

    const deskDeny = event.target.closest("[data-desktop-deny]");
    if (deskDeny) {
      onResolveDesktopApproval?.(deskDeny.dataset.desktopDeny, deskDeny.dataset.desktopKind, false);
      showNotice("Live desktop action denied.", "muted");
      render();
    }
  });

  container.addEventListener("change", (event) => {
    const roleSel = event.target.closest("[data-draft-role]");
    if (roleSel) {
      draftParticipants = draftParticipants.map((p) => (p.providerId === roleSel.dataset.draftRole ? { ...p, role: roleSel.value } : p));
      return;
    }
    const modelSel = event.target.closest("[data-draft-model]");
    if (modelSel) {
      draftParticipants = draftParticipants.map((p) => (p.providerId === modelSel.dataset.draftModel ? { ...p, model: modelSel.value } : p));
      return;
    }
    const linkSel = event.target.closest("[data-link-session]");
    if (linkSel) {
      const missions = getMissions();
      const active = selectedMission(missions);
      if (!active) return;
      const providerId = linkSel.dataset.linkSession;
      setMissions(
        missions.map((m) =>
          m.id !== active.id
            ? m
            : {
                ...m,
                participants: m.participants.map((p) =>
                  p.providerId !== providerId ? p : { ...p, linkedSessionKey: linkSel.value },
                ),
              },
        ),
      );
      showNotice(linkSel.value ? "Linked live desktop session." : "Unlinked desktop session.", "ok");
      render();
    }
  });

  container.addEventListener("submit", (event) => {
    const form = event.target.closest("[data-orch-form]");
    if (form) {
      event.preventDefault();
      const fd = new FormData(form);
      const dependsOn = fd.getAll("dependsOn").map(String);
      try {
        const missions = getMissions();
        const created = createCollaborativeMission(
          {
            title: fd.get("title"),
            project: fd.get("project"),
            objective: fd.get("objective"),
            strategy: fd.get("strategy"),
            participants: draftParticipants,
            dependsOn,
          },
          missions,
        );
        setMissions([...missions, created]);
        selectedId = created.id;
        draftObjective = "";
        composeOpen = false;
        showNotice(`Mission "${created.title}" created.`, "ok");
        render();
      } catch (err) {
        showNotice(err.message || String(err), "error");
      }
      return;
    }

    const intervene = event.target.closest("[data-orch-intervene]");
    if (intervene) {
      event.preventDefault();
      const missions = getMissions();
      const active = selectedMission(missions);
      if (!active) return;
      const fd = new FormData(intervene);
      const text = String(fd.get("text") ?? "").trim();
      if (!text) return;
      setMissions(
        appendOrchestraMessage(missions, active.id, {
          from: "user",
          to: String(fd.get("to") || "all"),
          kind: "intervention",
          text,
        }),
      );
      intervene.reset();
      showNotice("Intervention added to mission thread.", "ok");
      render();
    }
  });

  window.addEventListener("resize", () => {
    if (viewMode === "graph" && !container.classList.contains("hidden")) {
      drawDagEdges(getMissions());
    }
  });

  render();

  return {
    render,
    openCreateWith({ title = "", project = "", objective = "", participants = null } = {}) {
      composeOpen = true;
      draftObjective = objective;
      if (Array.isArray(participants) && participants.length) {
        draftParticipants = participants.map((p, idx) => ({
          providerId: p.providerId ?? p,
          role: p.role || ROLES[idx % ROLES.length],
          model: p.model || getProvider(p.providerId ?? p).defaultModel,
        }));
      }
      render();
      const titleInput = container.querySelector('[data-orch-form] input[name="title"]');
      const projectInput = container.querySelector('[data-orch-form] input[name="project"]');
      if (titleInput && title) titleInput.value = title;
      if (projectInput && project) projectInput.value = project;
      titleInput?.focus();
    },
  };
}
