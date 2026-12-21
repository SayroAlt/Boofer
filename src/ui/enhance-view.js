import { ENHANCE_MODES, analyzePrompt, buildEnhancedPrompt, computePromptDiff } from "../core/enhance.js";
import { PROVIDERS, getProvider } from "../core/providers.js";
import { providerLogo, uiIcon } from "./provider-icons.js";

const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

/**
 * Boofer Enhance UI component.
 * Can be mounted into `#page-enhance` (full view) OR inside a modal drawer
 * launched from Multi-AI Chat / Reprompt.
 */
export function createEnhanceView(container, { bridge, onUseInChat, onCreateMission, onAccept, compact = false } = {}) {
  let state = {
    original: "",
    mode: "smart",
    targetAgent: "claude-code",
    answers: {},
    customEdited: null, // null = auto-synced to generated output
    previewTab: "optimized", // "optimized" | "diff"
    forceShowQuestions: false,
    haikuBusy: false,
    statusMessage: "",
    statusTone: "muted", // "muted" | "ok" | "error"
  };

  container.innerHTML = `
    <div class="bf-enhance ${compact ? "bf-enhance-compact" : ""}">
      <div class="bf-view-header">
        <div class="bf-view-title">
          <span class="bf-title-icon">${uiIcon("enhance", 18)}</span>
          <div>
            <h2>Boofer Enhance</h2>
            <p class="bf-subtitle">Diagnose ambiguity, clarify fast, and craft high-precision prompts for any agent.</p>
          </div>
        </div>
        <div class="bf-header-actions">
          <button type="button" class="bf-btn bf-btn-ghost" data-enhance-paste title="Load prompt from clipboard">
            ${uiIcon("copy", 14)}<span>Paste clipboard</span>
          </button>
          <button type="button" class="bf-btn bf-btn-ghost" data-enhance-clear title="Clear editor">
            ${uiIcon("x", 14)}<span>Clear</span>
          </button>
        </div>
      </div>

      <div class="bf-enhance-toolbar">
        <div class="bf-control-group">
          <span class="bf-micro-label">Mode</span>
          <div class="bf-segmented" role="tablist" aria-label="Enhance mode" data-enhance-modes></div>
        </div>
        <div class="bf-control-group">
          <span class="bf-micro-label">Target agent</span>
          <div class="bf-agent-pills" role="radiogroup" aria-label="Target agent" data-enhance-agents></div>
        </div>
      </div>

      <div class="bf-enhance-grid">
        <div class="bf-enhance-col">
          <section class="bf-card">
            <div class="bf-card-head">
              <h3>Original prompt</h3>
              <span class="bf-meta-pill" data-enhance-input-meta>0 tokens</span>
            </div>
            <textarea
              data-enhance-input
              class="bf-textarea bf-enhance-editor"
              rows="6"
              placeholder="Write or paste your request… e.g. Fix the flicker on the sidebar and keep dark mode responsive"
            ></textarea>
            <div class="bf-card-foot">
              <span class="bf-hint-text" data-enhance-agent-hint></span>
              <span class="bf-status-inline" data-enhance-status role="status" aria-live="polite"></span>
            </div>
          </section>

          <section class="bf-card" data-enhance-diagnostic>
            <div class="bf-card-head">
              <h3>Quality diagnostic</h3>
              <span class="bf-score-badge" data-enhance-score>—</span>
            </div>
            <div data-enhance-diagnostic-body></div>
          </section>

          <section class="bf-card" data-enhance-questions-card>
            <div class="bf-card-head">
              <h3>Clarifications</h3>
              <span class="bf-meta-pill" data-enhance-q-count>0</span>
            </div>
            <div data-enhance-questions-body></div>
          </section>
        </div>

        <div class="bf-enhance-col">
          <section class="bf-card bf-enhance-preview-card">
            <div class="bf-card-head">
              <div class="bf-tab-strip" role="tablist">
                <button type="button" class="bf-tab-btn active" data-preview-tab="optimized">Optimized prompt</button>
                <button type="button" class="bf-tab-btn" data-preview-tab="diff">${uiIcon("diff", 13)} Compare changes</button>
              </div>
              <span class="bf-meta-pill" data-enhance-output-meta>—</span>
            </div>

            <div data-preview-optimized>
              <textarea
                data-enhance-output
                class="bf-textarea bf-mono-editor"
                rows="12"
                placeholder="Your optimized prompt will appear here automatically as you type…"
              ></textarea>
              <div class="bf-preview-subbar">
                <span class="bf-hint-text" data-enhance-edit-state>Auto-generated · editable inline</span>
                <div class="bf-inline-actions">
                  <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost hidden" data-enhance-reset>Reset to generated</button>
                  <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-enhance-haiku>
                    ${uiIcon("enhance", 13)}<span>Rewrite with Haiku</span>
                  </button>
                </div>
              </div>
            </div>

            <div data-preview-diff class="hidden">
              <div class="bf-diff-summary" data-enhance-diff-summary></div>
              <div class="bf-diff-view" data-enhance-diff-lines></div>
            </div>

            <div class="bf-enhance-actions">
              <button type="button" class="bf-btn bf-btn-primary" data-enhance-copy disabled>
                ${uiIcon("copy", 14)}<span>Copy prompt</span>
              </button>
              ${onAccept ? `<button type="button" class="bf-btn bf-btn-accent" data-enhance-accept disabled>${uiIcon("check", 14)}<span>Accept &amp; insert</span></button>` : ""}
              ${onUseInChat ? `<button type="button" class="bf-btn bf-btn-secondary" data-enhance-chat disabled>${uiIcon("chat", 14)}<span>Send to Chat</span></button>` : ""}
              ${onCreateMission ? `<button type="button" class="bf-btn bf-btn-secondary" data-enhance-mission disabled>${uiIcon("orchestra", 14)}<span>Use in Orchestra</span></button>` : ""}
            </div>
          </section>
        </div>
      </div>
    </div>
  `;

  const q = (sel) => container.querySelector(sel);
  const inputEl = q("[data-enhance-input]");
  const outputEl = q("[data-enhance-output]");

  function setStatus(text, tone = "muted") {
    state.statusMessage = text;
    state.statusTone = tone;
    const el = q("[data-enhance-status]");
    el.textContent = text;
    el.dataset.tone = tone;
  }

  function currentOutput(generated) {
    return state.customEdited !== null ? state.customEdited : generated.text;
  }

  function renderControls() {
    q("[data-enhance-modes]").innerHTML = ENHANCE_MODES.map(
      (m) => `
        <button type="button" role="tab" aria-selected="${state.mode === m.id}" data-mode="${m.id}"
          class="bf-seg-btn ${state.mode === m.id ? "active" : ""}" title="${esc(m.tagline)}">
          ${esc(m.label)}
        </button>`,
    ).join("");

    q("[data-enhance-agents]").innerHTML = PROVIDERS.map(
      (p) => `
        <button type="button" role="radio" aria-checked="${state.targetAgent === p.id}" data-agent="${p.id}"
          class="bf-agent-pill ${state.targetAgent === p.id ? "active" : ""}" style="--provider-color:${p.color}">
          ${providerLogo(p.id, 16)}
          <span>${esc(p.shortName)}</span>
        </button>`,
    ).join("");

    const target = getProvider(state.targetAgent);
    q("[data-enhance-agent-hint]").textContent = target.conventionHint || "";
  }

  function renderDiagnosticAndPreview() {
    const analysis = analyzePrompt(state.original, { targetAgent: state.targetAgent, mode: state.mode });
    const generated = buildEnhancedPrompt(state.original, {
      mode: state.mode,
      targetAgent: state.targetAgent,
      answers: state.answers,
    });
    const finalPrompt = currentOutput(generated);

    q("[data-enhance-input-meta]").textContent = `${analysis.tokens} token${analysis.tokens === 1 ? "" : "s"}`;

    const scoreBadge = q("[data-enhance-score]");
    if (analysis.empty) {
      scoreBadge.textContent = "—";
      scoreBadge.dataset.grade = "empty";
      q("[data-enhance-diagnostic-body]").innerHTML = `
        <div class="bf-empty-inline">
          <p>Paste or type a prompt above to inspect clarity, scope, constraints, and ambiguities.</p>
        </div>`;
    } else {
      scoreBadge.textContent = `${analysis.score}/100`;
      scoreBadge.dataset.grade = analysis.grade;
      const dims = [
        ["Clarity", analysis.dimensions.clarity],
        ["Context", analysis.dimensions.context],
        ["Constraints", analysis.dimensions.constraints],
        ["Verification", analysis.dimensions.output],
      ];
      q("[data-enhance-diagnostic-body]").innerHTML = `
        <p class="bf-diag-summary">${esc(analysis.summary)}</p>
        <div class="bf-dim-grid">
          ${dims
            .map(
              ([label, val]) => `
            <div class="bf-dim-item">
              <div class="bf-dim-row"><span>${label}</span><span class="bf-tabular">${val}%</span></div>
              <div class="bf-bar-track"><div class="bf-bar-fill ${val >= 80 ? "is-good" : val >= 55 ? "is-mid" : "is-low"}" style="width:${val}%"></div></div>
            </div>`,
            )
            .join("")}
        </div>
        ${
          analysis.ambiguities.length
            ? `<ul class="bf-ambiguity-list">
                ${analysis.ambiguities
                  .map(
                    (a) => `
                  <li class="bf-ambiguity-item" data-severity="${a.severity}">
                    <span class="bf-sev-dot"></span>
                    <div>
                      <strong>${esc(a.category)} · ${esc(a.title)}</strong>
                      <p>${esc(a.detail)}</p>
                    </div>
                  </li>`,
                  )
                  .join("")}
              </ul>`
            : `<div class="bf-ready-banner">
                ${uiIcon("check", 14)}
                <span>No blocking ambiguities detected — ready to run directly.</span>
              </div>`
        }`;
    }

    // Clarifications panel — lightweight fast-path when prompt is already clear!
    const qBody = q("[data-enhance-questions-body]");
    const qCount = q("[data-enhance-q-count]");
    if (analysis.empty) {
      qCount.textContent = "0";
      qBody.innerHTML = `<p class="bf-empty-inline">Clarifying questions appear only when key details are missing.</p>`;
    } else if (analysis.isAlreadyClear && !state.forceShowQuestions) {
      qCount.textContent = "Optional";
      qBody.innerHTML = `
        <div class="bf-fastpath-row">
          <div>
            <strong>Fast-path active</strong>
            <p>Your request is already specific. Skip straight to copying or sending.</p>
          </div>
          <button type="button" class="bf-btn bf-btn-xs bf-btn-ghost" data-force-refine>Refine anyway</button>
        </div>`;
    } else {
      const questions = analysis.questions.length
        ? analysis.questions
        : [
            {
              id: "constraints",
              prompt: "Any extra constraints or non-goals?",
              quickAnswers: ["Minimal diff only", "No new dependencies", "Add unit tests"],
              placeholder: "Optional extra constraint…",
            },
          ];
      const answeredCount = questions.filter((item) => Boolean(state.answers[item.id]?.trim())).length;
      qCount.textContent = `${answeredCount}/${questions.length} answered`;
      qBody.innerHTML = `<div class="bf-q-stack">
        ${questions
          .map((item) => {
            const current = state.answers[item.id] ?? "";
            return `
            <div class="bf-q-item" data-qid="${esc(item.id)}">
              <div class="bf-q-head">
                <p class="bf-q-prompt">${esc(item.prompt)}</p>
                ${current ? `<button type="button" class="bf-link-btn" data-q-clear="${esc(item.id)}">Clear</button>` : ""}
              </div>
              <div class="bf-q-chips">
                ${item.quickAnswers
                  .map(
                    (ans) => `
                  <button type="button" class="bf-chip-btn ${current === ans ? "active" : ""}"
                    data-q-pick="${esc(item.id)}" data-q-val="${esc(ans)}">
                    ${esc(ans)}
                  </button>`,
                  )
                  .join("")}
              </div>
              <input type="text" class="bf-input bf-input-sm" data-q-custom="${esc(item.id)}"
                value="${esc(current)}" placeholder="${esc(item.placeholder || "Custom answer…")}" />
            </div>`;
          })
          .join("")}
      </div>`;
    }

    // Preview & Diff
    if (document.activeElement !== outputEl) {
      outputEl.value = finalPrompt;
    }
    const deltaLabel = !finalPrompt
      ? "—"
      : generated.savedPct > 0
        ? `${generated.beforeTokens} → ${generated.afterTokens} tokens (−${generated.savedPct}%)`
        : `${generated.beforeTokens} → ${generated.afterTokens} tokens (+${Math.abs(generated.savedPct)}%)`;
    q("[data-enhance-output-meta]").textContent = deltaLabel;
    q("[data-enhance-edit-state]").textContent = state.customEdited !== null
      ? "Edited manually · your tweaks are preserved"
      : `Auto-generated (${state.mode} · ${getProvider(state.targetAgent).shortName}) · editable inline`;
    q("[data-enhance-reset]").classList.toggle("hidden", state.customEdited === null);

    // Haiku button honesty
    const haikuBtn = q("[data-enhance-haiku]");
    const haikuReady = Boolean(bridge?.capabilities?.haikuReprompt);
    haikuBtn.disabled = state.haikuBusy || !state.original.trim();
    haikuBtn.title = haikuReady
      ? "Use local Claude CLI (Haiku) for semantic compression"
      : "Requires local Claude CLI in the Boofer desktop app (local Enhance works offline)";

    // Action buttons
    const hasPrompt = Boolean(finalPrompt.trim());
    q("[data-enhance-copy]").disabled = !hasPrompt;
    const acceptBtn = q("[data-enhance-accept]");
    if (acceptBtn) acceptBtn.disabled = !hasPrompt;
    const chatBtn = q("[data-enhance-chat]");
    if (chatBtn) chatBtn.disabled = !hasPrompt;
    const missionBtn = q("[data-enhance-mission]");
    if (missionBtn) missionBtn.disabled = !hasPrompt;

    // Diff tab
    const diff = computePromptDiff(state.original, finalPrompt);
    q("[data-enhance-diff-summary]").innerHTML = finalPrompt
      ? `<span class="bf-diff-stat is-add">+${diff.addedLines} added</span>
         <span class="bf-diff-stat is-del">−${diff.removedLines} removed</span>
         <span class="bf-diff-stat">${diff.unchangedLines} unchanged</span>`
      : `<span class="bf-hint-text">Enter a prompt to compare original vs optimized lines.</span>`;

    q("[data-enhance-diff-lines]").innerHTML = finalPrompt
      ? diff.lines
          .map(
            (line) => `
          <div class="bf-diff-line is-${line.type}">
            <span class="bf-diff-sign">${line.type === "added" ? "+" : line.type === "removed" ? "−" : " "}</span>
            <code>${esc(line.text)}</code>
          </div>`,
          )
          .join("")
      : "";

    q("[data-preview-optimized]").classList.toggle("hidden", state.previewTab !== "optimized");
    q("[data-preview-diff]").classList.toggle("hidden", state.previewTab !== "diff");
    container.querySelectorAll("[data-preview-tab]").forEach((btn) => {
      btn.classList.toggle("active", btn.dataset.previewTab === state.previewTab);
    });
  }

  function renderAll() {
    renderControls();
    renderDiagnosticAndPreview();
  }

  // Event bindings
  inputEl.addEventListener("input", () => {
    state.original = inputEl.value;
    state.customEdited = null;
    setStatus("");
    renderDiagnosticAndPreview();
  });

  outputEl.addEventListener("input", () => {
    state.customEdited = outputEl.value;
    q("[data-enhance-reset]").classList.remove("hidden");
    q("[data-enhance-edit-state]").textContent = "Edited manually · your tweaks are preserved";
    const hasPrompt = Boolean(outputEl.value.trim());
    q("[data-enhance-copy]").disabled = !hasPrompt;
    const acceptBtn = q("[data-enhance-accept]");
    if (acceptBtn) acceptBtn.disabled = !hasPrompt;
    const chatBtn = q("[data-enhance-chat]");
    if (chatBtn) chatBtn.disabled = !hasPrompt;
    const missionBtn = q("[data-enhance-mission]");
    if (missionBtn) missionBtn.disabled = !hasPrompt;
  });

  container.addEventListener("click", async (event) => {
    const modeBtn = event.target.closest("[data-mode]");
    if (modeBtn) {
      state.mode = modeBtn.dataset.mode;
      state.customEdited = null;
      renderAll();
      return;
    }

    const agentBtn = event.target.closest("[data-agent]");
    if (agentBtn) {
      state.targetAgent = agentBtn.dataset.agent;
      state.customEdited = null;
      renderAll();
      return;
    }

    const tabBtn = event.target.closest("[data-preview-tab]");
    if (tabBtn) {
      state.previewTab = tabBtn.dataset.previewTab;
      renderDiagnosticAndPreview();
      return;
    }

    const pickBtn = event.target.closest("[data-q-pick]");
    if (pickBtn) {
      const qid = pickBtn.dataset.qPick;
      const val = pickBtn.dataset.qVal;
      state.answers[qid] = state.answers[qid] === val ? "" : val;
      state.customEdited = null;
      renderDiagnosticAndPreview();
      return;
    }

    const clearQ = event.target.closest("[data-q-clear]");
    if (clearQ) {
      delete state.answers[clearQ.dataset.qClear];
      state.customEdited = null;
      renderDiagnosticAndPreview();
      return;
    }

    if (event.target.closest("[data-force-refine]")) {
      state.forceShowQuestions = true;
      renderDiagnosticAndPreview();
      return;
    }

    if (event.target.closest("[data-enhance-reset]")) {
      state.customEdited = null;
      renderDiagnosticAndPreview();
      return;
    }

    if (event.target.closest("[data-enhance-clear]")) {
      state.original = "";
      state.answers = {};
      state.customEdited = null;
      state.forceShowQuestions = false;
      inputEl.value = "";
      setStatus("");
      renderDiagnosticAndPreview();
      inputEl.focus();
      return;
    }

    if (event.target.closest("[data-enhance-paste]")) {
      try {
        const text = await bridge.readClipboard();
        if (!text?.trim()) {
          setStatus("Clipboard is empty.", "muted");
        } else {
          state.original = text;
          state.customEdited = null;
          inputEl.value = text;
          setStatus("Loaded prompt from clipboard.", "ok");
          renderDiagnosticAndPreview();
        }
      } catch (err) {
        setStatus(`Could not read clipboard: ${err.message || err}`, "error");
      }
      return;
    }

    if (event.target.closest("[data-enhance-haiku]")) {
      if (!state.original.trim()) return;
      state.haikuBusy = true;
      setStatus("Rewriting with Claude Haiku…", "muted");
      renderDiagnosticAndPreview();
      try {
        const res = await bridge.rewriteWithHaiku(state.original);
        if (res.ok && res.text) {
          state.customEdited = res.text;
          setStatus("Rewritten with Claude Haiku.", "ok");
        } else {
          setStatus(res.reason || "Haiku rewrite unavailable.", "error");
        }
      } catch (err) {
        setStatus(`Haiku error: ${err.message || err}`, "error");
      } finally {
        state.haikuBusy = false;
        renderDiagnosticAndPreview();
      }
      return;
    }

    if (event.target.closest("[data-enhance-copy]")) {
      const text = outputEl.value.trim();
      if (!text) return;
      try {
        await bridge.writeClipboard(text);
        setStatus("Optimized prompt copied to clipboard.", "ok");
      } catch (err) {
        setStatus(`Copy failed: ${err.message || err}`, "error");
      }
      return;
    }

    if (event.target.closest("[data-enhance-accept]")) {
      const text = outputEl.value.trim();
      if (text && onAccept) onAccept({ text, targetAgent: state.targetAgent, mode: state.mode });
      return;
    }

    if (event.target.closest("[data-enhance-chat]")) {
      const text = outputEl.value.trim();
      if (text && onUseInChat) onUseInChat({ text, targetAgent: state.targetAgent });
      return;
    }

    if (event.target.closest("[data-enhance-mission]")) {
      const text = outputEl.value.trim();
      if (text && onCreateMission) onCreateMission({ objective: text, targetAgent: state.targetAgent });
    }
  });

  container.addEventListener("input", (event) => {
    const customInput = event.target.closest("[data-q-custom]");
    if (!customInput) return;
    state.answers[customInput.dataset.qCustom] = customInput.value;
    state.customEdited = null;
    // Update output without losing focus on the custom answer input
    const generated = buildEnhancedPrompt(state.original, {
      mode: state.mode,
      targetAgent: state.targetAgent,
      answers: state.answers,
    });
    outputEl.value = generated.text;
    q("[data-enhance-output-meta]").textContent = generated.text
      ? `${generated.beforeTokens} → ${generated.afterTokens} tokens`
      : "—";
    q("[data-enhance-copy]").disabled = !generated.text.trim();
    const acceptBtn = q("[data-enhance-accept]");
    if (acceptBtn) acceptBtn.disabled = !generated.text.trim();
    const chatBtn = q("[data-enhance-chat]");
    if (chatBtn) chatBtn.disabled = !generated.text.trim();
    const missionBtn = q("[data-enhance-mission]");
    if (missionBtn) missionBtn.disabled = !generated.text.trim();
  });

  renderAll();

  return {
    setPrompt(text, { targetAgent, mode } = {}) {
      state.original = String(text ?? "");
      if (targetAgent) state.targetAgent = targetAgent;
      if (mode) state.mode = mode;
      state.answers = {};
      state.customEdited = null;
      state.forceShowQuestions = false;
      inputEl.value = state.original;
      setStatus("");
      renderAll();
    },
    refresh() {
      renderAll();
    },
    getValue() {
      return outputEl.value;
    },
  };
}
