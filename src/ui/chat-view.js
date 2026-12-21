import {
  appendChatMessage,
  createConversation,
  resolveConversationTargets,
  toggleConversationParticipant,
  updateChatMessage,
  updateParticipantModel,
} from "../core/chat-store.js";
import { PROVIDERS, getProvider } from "../core/providers.js";
import { clockTime } from "../core/format.js";
import { providerLogo, uiIcon } from "./provider-icons.js";

const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

function renderFormattedText(text) {
  // Lightweight safe renderer: fenced code blocks, inline code, and @mentions
  const blocks = [];
  const withPlaceholders = String(text ?? "").replace(/```([\w-]*)\n?([\s\S]*?)```/g, (_, lang, code) => {
    const idx = blocks.push(`<pre class="bf-code-block" data-lang="${esc(lang)}"><code>${esc(code.trimEnd())}</code></pre>`) - 1;
    return `\u0002CODE${idx}\u0002`;
  });
  const escaped = esc(withPlaceholders)
    .replace(/`([^`\n]+)`/g, `<code class="bf-inline-code">$1</code>`)
    .replace(/(^|[\s(])(@(?:Claude|Codex|Gemini|ChatGPT|Antigravity|All|Tous))\b/gi, `$1<span class="bf-mention-chip">$2</span>`)
    .replace(/\n/g, "<br>");
  return escaped.replace(/\u0002CODE(\d+)\u0002/g, (_, i) => blocks[Number(i)]);
}

/**
 * Multi-AI Conversation View (`#page-chat`).
 * Supports individual (1-on-1) and multi-agent (group) threads, @mentions
 * autocomplete, streaming replies, agent actions, file attachments,
 * inline approvals, and Boofer Enhance integration.
 */
export function createChatView(
  container,
  {
    bridge,
    getConversations,
    setConversations,
    getActiveId,
    setActiveId,
    onOpenEnhanceModal,
    onEscalateToOrchestra,
    onNewConversation,
  },
) {
  let activeStream = null;
  let mentionState = { open: false, query: "", startIndex: -1, selectedIndex: 0 };
  let participantsMenuOpen = false;
  let bannerNotice = "";

  container.innerHTML = `
    <div class="bf-chat-shell">
      <header class="bf-chat-header" data-chat-header></header>

      <div class="bf-chat-banner hidden" data-chat-banner role="status" aria-live="polite"></div>

      <div class="bf-chat-stream" data-chat-stream aria-live="polite"></div>

      <footer class="bf-chat-composer-wrap">
        <div class="bf-mention-popover hidden" data-mention-popover role="listbox" aria-label="Mention an AI agent"></div>
        <div class="bf-mention-quickbar" data-mention-quickbar></div>
        <div class="bf-composer-box">
          <textarea
            data-chat-input
            class="bf-composer-input"
            rows="2"
            placeholder="Message your agents… type @ to target @Claude, @Codex, @Gemini or @All"
          ></textarea>
          <div class="bf-composer-bar">
            <div class="bf-composer-left">
              <span class="bf-target-indicator" data-target-indicator></span>
            </div>
            <div class="bf-composer-right">
              <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-chat-enhance title="Optimize draft with Boofer Enhance">
                ${uiIcon("enhance", 13)}<span>Enhance</span>
              </button>
              <button type="button" class="bf-btn bf-btn-xs bf-btn-danger hidden" data-chat-stop>
                ${uiIcon("stop", 13)}<span>Stop</span>
              </button>
              <button type="button" class="bf-btn bf-btn-xs bf-btn-primary" data-chat-send>
                ${uiIcon("send", 13)}<span>Send</span>
              </button>
            </div>
          </div>
        </div>
      </footer>
    </div>
  `;

  const q = (sel) => container.querySelector(sel);
  const inputEl = q("[data-chat-input]");
  const streamEl = q("[data-chat-stream]");
  const popoverEl = q("[data-mention-popover]");

  function activeConversation() {
    const list = getConversations();
    const id = getActiveId();
    return list.find((c) => c.id === id) ?? list[0] ?? null;
  }

  function mentionOptions(conv) {
    const participants = (conv?.participants ?? []).map((p) => getProvider(p.providerId));
    const list = [
      ...(participants.length > 1
        ? [{ id: "all", mention: "@All", label: "All participants", hint: participants.map((p) => p.shortName).join(", "), color: "#963EFF" }]
        : []),
      ...participants.map((p) => ({
        id: p.id,
        mention: p.mention,
        label: p.name,
        hint: p.vendor,
        color: p.color,
      })),
    ];
    const query = mentionState.query.toLowerCase();
    return query ? list.filter((item) => item.mention.toLowerCase().includes(query) || item.label.toLowerCase().includes(query)) : list;
  }

  function renderMentionPopover() {
    const conv = activeConversation();
    if (!mentionState.open || !conv) {
      popoverEl.classList.add("hidden");
      return;
    }
    const opts = mentionOptions(conv);
    if (!opts.length) {
      popoverEl.classList.add("hidden");
      return;
    }
    mentionState.selectedIndex = Math.min(mentionState.selectedIndex, opts.length - 1);
    popoverEl.innerHTML = opts
      .map(
        (opt, idx) => `
      <button type="button" role="option" aria-selected="${idx === mentionState.selectedIndex}"
        class="bf-mention-item ${idx === mentionState.selectedIndex ? "selected" : ""}"
        data-pick-mention="${esc(opt.mention)}">
        ${opt.id === "all" ? `<span class="bf-all-badge">${uiIcon("users", 14)}</span>` : providerLogo(opt.id, 18)}
        <span class="bf-mention-name">${esc(opt.mention)}</span>
        <span class="bf-mention-hint">${esc(opt.hint)}</span>
      </button>`,
      )
      .join("");
    popoverEl.classList.remove("hidden");
  }

  function insertMention(mentionText) {
    const val = inputEl.value;
    const caret = inputEl.selectionStart ?? val.length;
    if (mentionState.open && mentionState.startIndex >= 0) {
      const before = val.slice(0, mentionState.startIndex);
      const after = val.slice(caret);
      inputEl.value = `${before}${mentionText} ${after}`;
      const pos = before.length + mentionText.length + 1;
      inputEl.setSelectionRange(pos, pos);
    } else {
      const prefix = val && !val.endsWith(" ") ? " " : "";
      inputEl.value = `${val}${prefix}${mentionText} `;
    }
    mentionState.open = false;
    renderMentionPopover();
    updateTargetIndicator();
    inputEl.focus();
  }

  function updateTargetIndicator() {
    const conv = activeConversation();
    if (!conv) {
      q("[data-target-indicator]").textContent = "";
      return;
    }
    const resolved = resolveConversationTargets(conv, inputEl.value);
    const names = resolved.targets.map((id) => getProvider(id).shortName);
    q("[data-target-indicator]").innerHTML = resolved.isBroadcast
      ? `<span class="bf-target-dot"></span> Broadcasting to <strong>all (${names.join(", ")})</strong>`
      : `<span class="bf-target-dot"></span> Routing to <strong>${esc(names.join(", "))}</strong>`;
  }

  function renderHeader(conv) {
    const header = q("[data-chat-header]");
    if (!conv) {
      header.innerHTML = `
        <div class="bf-chat-head-left">
          <h2>Multi-AI Conversations</h2>
          <span class="bf-meta-pill">No thread selected</span>
        </div>
        <div class="bf-chat-head-right">
          <button type="button" class="bf-btn bf-btn-primary bf-btn-xs" data-chat-new>
            ${uiIcon("plus", 14)}<span>New conversation</span>
          </button>
        </div>`;
      return;
    }

    const participantsHtml = conv.participants
      .map((p) => {
        const meta = getProvider(p.providerId);
        const models = meta.models.length ? meta.models : [p.model || "Default"];
        return `
        <div class="bf-participant-chip" style="--provider-color:${meta.color}">
          ${providerLogo(meta.id, 16)}
          <span class="bf-participant-name">${esc(meta.shortName)}</span>
          <select class="bf-model-mini" data-model-for="${esc(meta.id)}" aria-label="Model for ${esc(meta.name)}">
            ${models.map((m) => `<option value="${esc(m)}" ${m === p.model ? "selected" : ""}>${esc(m)}</option>`).join("")}
          </select>
        </div>`;
      })
      .join("");

    const pickerHtml = participantsMenuOpen
      ? `<div class="bf-participants-popover" data-participants-popover>
          <p class="bf-micro-label">Toggle participating AIs</p>
          ${PROVIDERS.map((p) => {
            const active = conv.participants.some((cp) => cp.providerId === p.id);
            return `
            <button type="button" class="bf-pop-row ${active ? "active" : ""}" data-toggle-agent="${p.id}">
              ${providerLogo(p.id, 16)}
              <span>${esc(p.name)}</span>
              <span class="bf-pop-check">${active ? uiIcon("check", 13) : ""}</span>
            </button>`;
          }).join("")}
        </div>`
      : "";

    header.innerHTML = `
      <div class="bf-chat-head-left">
        <div class="bf-chat-title-row">
          <h2>${esc(conv.title)}</h2>
          <span class="bf-badge ${conv.type === "group" ? "bf-badge-violet" : "bf-badge-neutral"}">
            ${conv.type === "group" ? "Multi-AI Group" : "1-on-1"}
          </span>
          ${conv.project ? `<span class="bf-meta-pill">${uiIcon("folder", 12)} ${esc(conv.project)}</span>` : ""}
        </div>
        <div class="bf-participants-row">
          ${participantsHtml}
          <div class="bf-pop-anchor">
            <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-toggle-participants title="Add or remove AI participants">
              ${uiIcon("plus", 13)}<span>Agents</span>
            </button>
            ${pickerHtml}
          </div>
        </div>
      </div>
      <div class="bf-chat-head-right">
        <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-chat-escalate title="Turn this conversation into a collaborative Orchestra mission">
          ${uiIcon("orchestra", 14)}<span>Open in Orchestra</span>
        </button>
        <button type="button" class="bf-btn bf-btn-xs bf-btn-primary" data-chat-new>
          ${uiIcon("plus", 14)}<span>New</span>
        </button>
      </div>`;
  }

  function renderBanner() {
    const el = q("[data-chat-banner]");
    if (bannerNotice) {
      el.innerHTML = `${uiIcon("alert", 14)}<span>${esc(bannerNotice)}</span><button type="button" class="bf-link-btn" data-dismiss-banner>Dismiss</button>`;
      el.classList.remove("hidden");
      return;
    }
    if (bridge.sandbox) {
      el.innerHTML = `${uiIcon("live", 14)}<span><strong>Browser Preview Sandbox</strong> — Interactive Multi-AI streaming simulation. Real desktop builds connect exclusively to Claude's backend contract.</span>`;
      el.classList.remove("hidden");
      return;
    }
    if (!bridge.capabilities.multiAiStreaming) {
      el.innerHTML = `${uiIcon("shield", 14)}<span>Backend chat streaming awaits <code>${esc(bridge.contractPath)}</code>. You can organize threads, mention agents, enhance prompts, and copy handoffs without fake responses.</span>`;
      el.classList.remove("hidden");
      return;
    }
    el.classList.add("hidden");
  }

  function renderMessage(msg) {
    if (msg.role === "user") {
      return `
        <article class="bf-msg bf-msg-user" data-msg-id="${esc(msg.id)}">
          <div class="bf-msg-meta">
            <span class="bf-msg-author">You</span>
            <span class="bf-msg-time">${clockTime(msg.timestamp)}</span>
          </div>
          <div class="bf-msg-body">${renderFormattedText(msg.content)}</div>
        </article>`;
    }

    const provider = getProvider(msg.providerId);
    const replyTarget = msg.replyToAgentId ? getProvider(msg.replyToAgentId) : null;
    const statusMap = {
      streaming: `<span class="bf-status-pill is-streaming"><span class="bf-pulse-dot"></span>Streaming</span>`,
      waiting_approval: `<span class="bf-status-pill is-warn">${uiIcon("shield", 11)} Approval required</span>`,
      error: `<span class="bf-status-pill is-error">${uiIcon("alert", 11)} Error</span>`,
      unavailable: `<span class="bf-status-pill is-muted">Backend pending</span>`,
      done: "",
    };

    const actionsHtml = msg.actions?.length
      ? `<div class="bf-msg-actions-list">
          ${msg.actions
            .map(
              (a) => `
            <span class="bf-action-chip is-${esc(a.state || "done")}">
              ${a.state === "done" ? uiIcon("check", 11) : uiIcon("live", 11)}
              <span>${esc(a.label)}</span>
            </span>`,
            )
            .join("")}
        </div>`
      : "";

    const attachmentsHtml = msg.attachments?.length
      ? `<div class="bf-msg-attachments">
          ${msg.attachments
            .map(
              (f) => `
            <div class="bf-attach-card">
              ${uiIcon("file", 14)}
              <div class="bf-attach-info">
                <strong>${esc(f.name)}</strong>
                ${f.summary ? `<span>${esc(f.summary)}</span>` : ""}
              </div>
            </div>`,
            )
            .join("")}
        </div>`
      : "";

    const approvalHtml = msg.approval
      ? `<div class="bf-approval-card is-${esc(msg.approval.status)}">
          <div class="bf-approval-head">
            ${uiIcon("shield", 15)}
            <div>
              <strong>Authorization required · ${esc(msg.approval.action)}</strong>
              ${msg.approval.command ? `<code class="bf-approval-cmd">${esc(msg.approval.command)}</code>` : ""}
            </div>
            <span class="bf-risk-tag is-${esc(msg.approval.risk || "medium")}">${esc(msg.approval.risk || "medium")} risk</span>
          </div>
          ${
            msg.approval.status === "pending"
              ? `<div class="bf-approval-btns">
                  <button type="button" class="bf-btn bf-btn-xs bf-btn-primary" data-chat-approve="${esc(msg.id)}">
                    ${uiIcon("check", 13)}<span>Approve</span>
                  </button>
                  <button type="button" class="bf-btn bf-btn-xs bf-btn-danger" data-chat-deny="${esc(msg.id)}">
                    ${uiIcon("x", 13)}<span>Deny</span>
                  </button>
                </div>`
              : `<p class="bf-approval-resolved">Decision recorded: <strong>${esc(msg.approval.status)}</strong></p>`
          }
        </div>`
      : "";

    return `
      <article class="bf-msg bf-msg-agent is-${esc(msg.status)}" data-msg-id="${esc(msg.id)}" style="--provider-color:${provider.color}">
        <div class="bf-msg-head">
          <div class="bf-msg-identity">
            ${providerLogo(provider.id, 22)}
            <span class="bf-msg-author">${esc(provider.name)}</span>
            ${msg.model ? `<span class="bf-model-pill">${esc(msg.model)}</span>` : ""}
            ${replyTarget ? `<span class="bf-reply-pill">→ ${esc(replyTarget.shortName)}</span>` : ""}
          </div>
          <div class="bf-msg-right">
            ${statusMap[msg.status] || ""}
            <span class="bf-msg-time">${clockTime(msg.timestamp)}</span>
            <button type="button" class="bf-icon-btn" data-copy-msg="${esc(msg.id)}" title="Copy message">
              ${uiIcon("copy", 13)}
            </button>
          </div>
        </div>
        ${actionsHtml}
        <div class="bf-msg-body">
          ${renderFormattedText(msg.content)}
          ${msg.status === "streaming" ? `<span class="bf-stream-cursor" aria-hidden="true"></span>` : ""}
        </div>
        ${attachmentsHtml}
        ${approvalHtml}
      </article>`;
  }

  function renderStream(conv) {
    if (!conv) {
      streamEl.innerHTML = `
        <div class="bf-empty-state">
          <div class="bf-empty-icon">${uiIcon("chat", 28)}</div>
          <h3>Start an individual or multi-AI conversation</h3>
          <p>Bring Claude Code, Codex, ChatGPT, Gemini, and Antigravity into one clean thread with @mentions.</p>
          <div class="bf-empty-actions">
            <button type="button" class="bf-btn bf-btn-primary" data-chat-new>
              ${uiIcon("plus", 14)}<span>New conversation</span>
            </button>
          </div>
        </div>`;
      return;
    }

    if (!conv.messages.length) {
      const mentions = conv.participants.map((p) => getProvider(p.providerId).mention).join(" ");
      streamEl.innerHTML = `
        <div class="bf-empty-state">
          <div class="bf-empty-logos">
            ${conv.participants.map((p) => providerLogo(p.providerId, 28)).join("")}
          </div>
          <h3>${esc(conv.title)}</h3>
          <p>
            ${
              conv.type === "group"
                ? `Multi-AI room ready. Address individual agents with <code>${esc(mentions)}</code> or broadcast with <code>@All</code>.`
                : `Direct thread with ${esc(getProvider(conv.participants[0]?.providerId).name)}. Use Enhance before sending for crisp specs.`
            }
          </p>
          <div class="bf-starter-grid">
            <button type="button" class="bf-starter-chip" data-starter="Review our current architecture and flag top 3 risks.">Architecture risk review</button>
            <button type="button" class="bf-starter-chip" data-starter="${esc(conv.type === "group" ? "@All compare implementation approaches and agree on one minimal plan." : "Propose a step-by-step plan before editing any files.")}">
              ${conv.type === "group" ? "Multi-AI consensus plan" : "Plan before coding"}
            </button>
          </div>
        </div>`;
      return;
    }

    streamEl.innerHTML = conv.messages.map(renderMessage).join("");
    streamEl.scrollTop = streamEl.scrollHeight;
  }

  function renderQuickbar(conv) {
    const bar = q("[data-mention-quickbar]");
    if (!conv) {
      bar.innerHTML = "";
      return;
    }
    const items = [
      ...(conv.participants.length > 1 ? [{ mention: "@All", id: "all", label: "@All" }] : []),
      ...conv.participants.map((p) => {
        const meta = getProvider(p.providerId);
        return { mention: meta.mention, id: meta.id, label: meta.mention };
      }),
    ];
    bar.innerHTML = items
      .map(
        (item) => `
      <button type="button" class="bf-quick-mention" data-quick-mention="${esc(item.mention)}">
        ${item.id === "all" ? uiIcon("users", 12) : providerLogo(item.id, 14)}
        <span>${esc(item.label)}</span>
      </button>`,
      )
      .join("");
  }

  function render() {
    const conv = activeConversation();
    renderHeader(conv);
    renderBanner();
    renderStream(conv);
    renderQuickbar(conv);
    updateTargetIndicator();
    q("[data-chat-stop]").classList.toggle("hidden", !activeStream);
    q("[data-chat-send]").disabled = !conv || Boolean(activeStream);
    inputEl.disabled = !conv;
  }

  function sendPrompt() {
    const conv = activeConversation();
    const text = inputEl.value.trim();
    if (!conv || !text || activeStream) return;

    const routing = resolveConversationTargets(conv, text);
    let next = appendChatMessage(getConversations(), conv.id, {
      role: "user",
      content: text,
      mentions: routing.targets,
      status: "done",
    });
    setConversations(next);
    inputEl.value = "";
    mentionState.open = false;
    renderMentionPopover();

    const msgIdByAgent = new Map();
    const dispatch = bridge.dispatchMultiAiPrompt({
      conversation: conv,
      targets: routing.targets,
      prompt: text,
      onChunk(providerId, delta, meta = {}) {
        let messageId = msgIdByAgent.get(providerId);
        const participant = conv.participants.find((p) => p.providerId === providerId);
        if (!messageId) {
          messageId = `msg-${Date.now()}-${providerId}`;
          msgIdByAgent.set(providerId, messageId);
          setConversations(
            appendChatMessage(getConversations(), conv.id, {
              id: messageId,
              role: "assistant",
              providerId,
              model: participant?.model || getProvider(providerId).defaultModel,
              replyToAgentId: meta.replyToAgentId || null,
              content: delta,
              status: "streaming",
              actions: [{ label: "Generating response…", state: "working" }],
            }),
          );
        } else {
          setConversations(
            updateChatMessage(getConversations(), conv.id, messageId, (m) => ({
              content: m.content + delta,
            })),
          );
        }
        render();
      },
      onDone(providerId, meta = {}) {
        const messageId = msgIdByAgent.get(providerId);
        if (messageId) {
          setConversations(
            updateChatMessage(getConversations(), conv.id, messageId, {
              status: "done",
              actions: meta.actions || [{ label: "Completed", state: "done" }],
            }),
          );
        }
        const stillStreaming = activeConversation()?.messages.some((m) => m.status === "streaming");
        if (!stillStreaming) activeStream = null;
        render();
      },
    });

    if (!dispatch.supported) {
      // Honest production behavior before Claude's backend chat contract is wired:
      // NEVER fake an AI response. Record an explicit backend-unavailable system notice.
      const primary = routing.targets[0] || conv.participants[0]?.providerId || "claude-code";
      setConversations(
        appendChatMessage(getConversations(), conv.id, {
          role: "assistant",
          providerId: primary,
          model: conv.participants.find((p) => p.providerId === primary)?.model || "",
          content: dispatch.reason,
          status: "unavailable",
          actions: [{ label: `Awaiting ${bridge.contractPath}`, state: "waiting" }],
        }),
      );
      render();
      return;
    }

    activeStream = dispatch;
    render();
  }

  // Composer keyboard handling + @mention trigger
  inputEl.addEventListener("input", () => {
    const caret = inputEl.selectionStart ?? inputEl.value.length;
    const before = inputEl.value.slice(0, caret);
    const match = before.match(/(?:^|\s)@([A-Za-zÀ-ÿ0-9_-]*)$/);
    if (match) {
      mentionState.open = true;
      mentionState.query = match[1];
      mentionState.startIndex = caret - match[1].length - 1;
      mentionState.selectedIndex = 0;
    } else {
      mentionState.open = false;
    }
    renderMentionPopover();
    updateTargetIndicator();
  });

  inputEl.addEventListener("keydown", (event) => {
    if (mentionState.open) {
      const opts = mentionOptions(activeConversation());
      if (event.key === "ArrowDown") {
        event.preventDefault();
        mentionState.selectedIndex = (mentionState.selectedIndex + 1) % Math.max(1, opts.length);
        renderMentionPopover();
        return;
      }
      if (event.key === "ArrowUp") {
        event.preventDefault();
        mentionState.selectedIndex = (mentionState.selectedIndex - 1 + Math.max(1, opts.length)) % Math.max(1, opts.length);
        renderMentionPopover();
        return;
      }
      if ((event.key === "Enter" || event.key === "Tab") && opts[mentionState.selectedIndex]) {
        event.preventDefault();
        insertMention(opts[mentionState.selectedIndex].mention);
        return;
      }
      if (event.key === "Escape") {
        mentionState.open = false;
        renderMentionPopover();
        return;
      }
    }

    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      sendPrompt();
    }
  });

  // Delegated click / change handlers
  container.addEventListener("click", async (event) => {
    const pickMention = event.target.closest("[data-pick-mention]");
    if (pickMention) {
      insertMention(pickMention.dataset.pickMention);
      return;
    }

    const quickMention = event.target.closest("[data-quick-mention]");
    if (quickMention) {
      insertMention(quickMention.dataset.quickMention);
      return;
    }

    const starter = event.target.closest("[data-starter]");
    if (starter) {
      inputEl.value = starter.dataset.starter;
      updateTargetIndicator();
      inputEl.focus();
      return;
    }

    if (event.target.closest("[data-chat-send]")) {
      sendPrompt();
      return;
    }

    if (event.target.closest("[data-chat-stop]")) {
      activeStream?.cancel?.();
      activeStream = null;
      const conv = activeConversation();
      if (conv) {
        const updated = getConversations().map((c) =>
          c.id !== conv.id
            ? c
            : {
                ...c,
                messages: c.messages.map((m) => (m.status === "streaming" ? { ...m, status: "done", actions: [{ label: "Stopped by user", state: "done" }] } : m)),
              },
        );
        setConversations(updated);
      }
      render();
      return;
    }

    if (event.target.closest("[data-chat-enhance]")) {
      const conv = activeConversation();
      const target = conv?.participants[0]?.providerId || "claude-code";
      onOpenEnhanceModal?.({
        prompt: inputEl.value,
        targetAgent: target,
        onAccept({ text }) {
          inputEl.value = text;
          updateTargetIndicator();
          inputEl.focus();
        },
      });
      return;
    }

    if (event.target.closest("[data-chat-new]")) {
      onNewConversation?.();
      return;
    }

    if (event.target.closest("[data-toggle-participants]")) {
      participantsMenuOpen = !participantsMenuOpen;
      renderHeader(activeConversation());
      return;
    }

    const toggleAgent = event.target.closest("[data-toggle-agent]");
    if (toggleAgent) {
      const conv = activeConversation();
      if (!conv) return;
      setConversations(toggleConversationParticipant(getConversations(), conv.id, toggleAgent.dataset.toggleAgent));
      render();
      return;
    }

    if (event.target.closest("[data-chat-escalate]")) {
      const conv = activeConversation();
      if (conv && onEscalateToOrchestra) onEscalateToOrchestra(conv);
      return;
    }

    const copyMsg = event.target.closest("[data-copy-msg]");
    if (copyMsg) {
      const conv = activeConversation();
      const msg = conv?.messages.find((m) => m.id === copyMsg.dataset.copyMsg);
      if (msg) {
        await bridge.writeClipboard(msg.content).catch(() => {});
        bannerNotice = "Message copied to clipboard.";
        renderBanner();
        setTimeout(() => {
          bannerNotice = "";
          renderBanner();
        }, 2200);
      }
      return;
    }

    const approveBtn = event.target.closest("[data-chat-approve]");
    if (approveBtn) {
      const conv = activeConversation();
      if (!conv) return;
      const id = approveBtn.dataset.chatApprove;
      setConversations(
        updateChatMessage(getConversations(), conv.id, id, (m) => ({
          status: "done",
          actions: [{ label: "Approved by user", state: "done" }],
          approval: m.approval ? { ...m.approval, status: "approved" } : null,
        })),
      );
      render();
      return;
    }

    const denyBtn = event.target.closest("[data-chat-deny]");
    if (denyBtn) {
      const conv = activeConversation();
      if (!conv) return;
      const id = denyBtn.dataset.chatDeny;
      setConversations(
        updateChatMessage(getConversations(), conv.id, id, (m) => ({
          status: "done",
          actions: [{ label: "Denied by user", state: "error" }],
          approval: m.approval ? { ...m.approval, status: "denied" } : null,
        })),
      );
      render();
      return;
    }

    if (event.target.closest("[data-dismiss-banner]")) {
      bannerNotice = "";
      renderBanner();
    }
  });

  container.addEventListener("change", (event) => {
    const modelSel = event.target.closest("[data-model-for]");
    if (!modelSel) return;
    const conv = activeConversation();
    if (!conv) return;
    setConversations(updateParticipantModel(getConversations(), conv.id, modelSel.dataset.modelFor, modelSel.value));
    render();
  });

  render();

  return {
    render,
    setDraft(text) {
      inputEl.value = String(text ?? "");
      updateTargetIndicator();
      inputEl.focus();
    },
    ensureConversation(opts) {
      const conv = createConversation(opts);
      setConversations([conv, ...getConversations()]);
      setActiveId(conv.id);
      render();
      return conv;
    },
  };
}
