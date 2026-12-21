import { diskLabel, duration, formatEta, latency } from "../core/format.js";
import { compact } from "../core/models.js";
import { CONTEXT_PARTS } from "../core/task-cost.js";
import { providerLogo, uiIcon } from "./provider-icons.js";

const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

const STATE_BADGE = {
  thinking: ["Réflexion", "active"],
  tool: ["Exécution", "active"],
  streaming: ["Génération", "streaming"],
  compacting: ["Compaction", "active"],
  attention: ["Action requise", "warn"],
  done: ["Terminé", "done"],
  error: ["Erreur", "error"],
  idle: ["En attente", "neutral"],
};

const CONFIDENCE_META = {
  high: ["Fiable", "good"],
  medium: ["Modéré", "mid"],
  low: ["Fourchette large", "warn"],
  unknown: ["Calibration", "muted"],
};

const COMPLEXITY_LABEL = {
  quick: "Rapide",
  standard: "Standard",
  complex: "Complexe",
};

function renderContextBreakdown(parts, total) {
  if (!parts?.length || !total) return "";
  const sum = parts.reduce((t, p) => t + p.tokens, 0) || 1;
  const bar = parts
    .map((p) => {
      const [name, color] = CONTEXT_PARTS[p.key] ?? [p.key, "#8b5cf6"];
      return `<div style="width:${(p.tokens / sum) * 100}%;background:${color}" title="${esc(name)}: ${compact(p.tokens)}"></div>`;
    })
    .join("");
  const legend = parts
    .map((p) => {
      const [name, color] = CONTEXT_PARTS[p.key] ?? [p.key, "#8b5cf6"];
      const pct = Math.round((p.tokens / sum) * 100);
      return `<li class="bf-ctx-leg-row">
        <span class="bf-ctx-swatch" style="background:${color}"></span>
        <span class="bf-ctx-leg-name">${esc(name)}</span>
        <span class="bf-tabular">${compact(p.tokens)}</span>
        <span class="bf-tabular bf-ctx-leg-pct">${pct < 1 ? "<1" : pct}%</span>
      </li>`;
    })
    .join("");
  return `
    <div class="bf-exec-section">
      <span class="bf-micro-label">Répartition du contexte</span>
      <div class="bf-ctx-stack-bar">${bar}</div>
      <ul class="bf-ctx-leg">${legend}</ul>
    </div>`;
}

/**
 * Renders an intelligent, compact-by-default & expandable Agent Execution Card.
 * Used across both the Live monitor (`live-view.js`) and Workspace Home (`workspace-view.js`).
 */
export function renderExecutionCard(session, { expanded = false, canFocus = false, compactMode = false } = {}) {
  const [stateLabel, stateTone] = STATE_BADGE[session.state] ?? STATE_BADGE.idle;
  const isDone = session.state === "done";
  const isIdle = session.state === "idle";
  const isRunning = !isDone && !isIdle;

  const eta = session.eta ?? null;
  const progressInfo = session.progressInfo ?? {
    value: typeof session.progress === "number" ? session.progress : null,
    kind: typeof session.progress === "number" ? "exact" : "indeterminate",
    label: typeof session.progress === "number" ? `${Math.round(session.progress * 100)}%` : "Indéterminée",
  };
  const exactProgress = progressInfo.kind === "exact" && typeof progressInfo.value === "number";
  const progressPct = exactProgress ? Math.round(progressInfo.value * 100) : null;

  const etaText = isDone
    ? "Terminé"
    : isIdle
      ? "—"
      : eta
        ? formatEta(eta)
        : "En calibration…";
  const [confLabel, confTone] = CONFIDENCE_META[eta?.confidence ?? "unknown"] ?? CONFIDENCE_META.unknown;
  const complexityTier = eta?.complexity?.tier ?? null;

  const ctxFill = session.context?.tokens && session.context?.window
    ? Math.min(100, Math.round((session.context.tokens / session.context.window) * 100))
    : null;

  const modifiedFiles = Array.isArray(session.modifiedFiles) ? session.modifiedFiles : [];
  const tools = Array.isArray(session.tools) ? session.tools : [];
  const stepsList = Array.isArray(session.stepsList) ? session.stepsList : [];
  const remainingSteps = Array.isArray(session.remainingSteps) ? session.remainingSteps : [];
  const actionHistory = Array.isArray(session.actionHistory) ? session.actionHistory : [];
  const activeTool = session.activeTool ?? null;
  const activeToolMs = activeTool?.startedAt ? Math.max(0, Date.now() - activeTool.startedAt) : null;

  const progressBlock = isDone
    ? `<div class="bf-metric-val is-done">100%</div>
       <div class="bf-bar-track"><div class="bf-bar-fill is-done" style="width:100%"></div></div>`
    : exactProgress
      ? `<div class="bf-metric-val">${progressPct}% <span class="bf-metric-sub">${esc(progressInfo.label !== `${progressPct}%` ? progressInfo.label : "")}</span></div>
         <div class="bf-bar-track"><div class="bf-bar-fill" style="width:${progressPct}%;background:${esc(session.color || "#963eff")}"></div></div>`
      : `<div class="bf-metric-val is-indet">Indéterminée</div>
         <div class="bf-bar-track">${isRunning ? `<div class="bf-bar-indeterminate"></div>` : ""}</div>`;

  const contextBlock = ctxFill !== null
    ? `<div class="bf-metric-val ${ctxFill >= 80 ? "is-warn" : ""}">${ctxFill}% <span class="bf-metric-sub">${compact(session.context.tokens)} / ${compact(session.context.window)}</span></div>
       <div class="bf-bar-track"><div class="bf-bar-fill ${ctxFill >= 80 ? "is-warn" : ""}" style="width:${ctxFill}%"></div></div>`
    : `<div class="bf-metric-val is-muted">Non exposé</div>
       <div class="bf-metric-sub-line">Contexte non fourni</div>`;

  const hasDetailData = Boolean(
    session.prompt ||
      session.actionDetail ||
      stepsList.length ||
      modifiedFiles.length ||
      tools.length ||
      actionHistory.length ||
      eta?.basis ||
      session.contextParts?.length ||
      session.disk,
  );

  return `
    <article class="bf-exec-card ${compactMode ? "is-compact" : ""} is-${stateTone}" data-exec-key="${esc(session.key)}" style="--provider-color:${esc(session.color || "#963eff")}">
      <div class="bf-exec-head">
        <div class="bf-exec-id">
          ${providerLogo(session.agent, 22)}
          <div class="bf-exec-titles">
            <div class="bf-exec-title-row">
              <strong>${esc(session.project || session.agent)}</strong>
              <span class="bf-meta-pill">${esc(session.agent)}</span>
              ${session.model ? `<span class="bf-model-pill">${esc(session.model)}</span>` : ""}
              ${complexityTier && isRunning ? `<span class="bf-meta-pill" title="Complexité estimée de la tâche">${esc(COMPLEXITY_LABEL[complexityTier] || complexityTier)}</span>` : ""}
            </div>
          </div>
        </div>
        <div class="bf-exec-head-right">
          <span class="bf-status-pill is-${stateTone}">
            ${isRunning ? `<span class="bf-pulse-dot"></span>` : ""}
            ${esc(stateLabel)}
          </span>
          ${
            canFocus
              ? `<button type="button" class="bf-icon-btn" data-exec-focus="${esc(session.key)}" title="Afficher la fenêtre de l'agent">${uiIcon("external", 13)}</button>`
              : ""
          }
        </div>
      </div>

      <div class="bf-exec-action-box">
        <div class="bf-exec-action-main">
          ${activeTool ? `<span class="bf-tool-badge">${esc(activeTool.tool)}</span>` : ""}
          <p class="bf-exec-action-text">${esc(session.label || "En attente d'une demande")}</p>
        </div>
        ${activeToolMs !== null && isRunning ? `<span class="bf-tool-timer bf-tabular" title="Durée de l'action outil en cours">${esc(latency(activeToolMs))}</span>` : ""}
      </div>

      ${!isIdle ? `
      <div class="bf-exec-metrics">
        <div class="bf-metric-tile">
          <span class="bf-metric-label">Écoulé</span>
          <div class="bf-metric-val bf-tabular">${session.elapsedMs ? esc(duration(session.elapsedMs)) : "0 s"}</div>
          <div class="bf-metric-sub-line">${session.steps ? `${session.steps} action${session.steps > 1 ? "s" : ""}` : "Démarrage"}</div>
        </div>

        <div class="bf-metric-tile" title="${esc(eta?.basis || "")}">
          <div class="bf-metric-label-row">
            <span class="bf-metric-label">Temps restant</span>
            ${isRunning ? `<span class="bf-conf-dot is-${confTone}" title="Confiance ETA : ${esc(confLabel)}">${esc(confLabel)}</span>` : ""}
          </div>
          <div class="bf-metric-val bf-tabular">${esc(etaText)}</div>
          <div class="bf-metric-sub-line">${esc(eta?.basis ? eta.basis : isDone ? "Terminé" : "Calcul dynamique")}</div>
        </div>

        <div class="bf-metric-tile">
          <span class="bf-metric-label">Progression réelle</span>
          ${progressBlock}
        </div>

        <div class="bf-metric-tile">
          <span class="bf-metric-label">Contexte</span>
          ${contextBlock}
        </div>
      </div>` : ""}

      <div class="bf-exec-summary-row">
        <div class="bf-exec-pills">
          ${modifiedFiles.length || session.files ? `<span class="bf-exec-pill">${uiIcon("file", 12)} ${modifiedFiles.length || session.files} fichier${(modifiedFiles.length || session.files) > 1 ? "s" : ""}</span>` : ""}
          ${tools.length ? `<span class="bf-exec-pill">${tools.length} outil${tools.length > 1 ? "s" : ""}${session.avgToolMs ? ` · moy. ${esc(latency(session.avgToolMs))}` : ""}</span>` : ""}
          ${remainingSteps.length && isRunning ? `<span class="bf-exec-pill">${remainingSteps.length} étape${remainingSteps.length > 1 ? "s" : ""} restante${remainingSteps.length > 1 ? "s" : ""}</span>` : ""}
          ${session.tokensPerSec ? `<span class="bf-exec-pill">${esc(session.tokensPerSec)} tok/s</span>` : ""}
          ${session.errors ? `<span class="bf-exec-pill is-error">${uiIcon("alert", 12)} ${session.errors} erreur${session.errors > 1 ? "s" : ""}</span>` : ""}
          ${session.cost ? `<span class="bf-exec-pill">${esc(session.cost.label.replace(/^💰\s*/, ""))}</span>` : ""}
        </div>

        ${hasDetailData ? `
        <details class="bf-exec-details" data-exec-details="${esc(session.key)}" ${expanded ? "open" : ""}>
          <summary class="bf-exec-details-toggle">
            <span>Détails d'exécution</span>
            ${uiIcon("chevron", 13, "bf-exec-chev")}
          </summary>
          <div class="bf-exec-drawer">
            ${session.prompt ? `
              <div class="bf-exec-section">
                <span class="bf-micro-label">Demande complète</span>
                <p class="bf-exec-fulltext">${esc(session.prompt)}</p>
              </div>` : ""}

            ${session.actionDetail ? `
              <div class="bf-exec-section">
                <span class="bf-micro-label">Cible / commande actuelle</span>
                <code class="bf-exec-code">${esc(session.actionDetail)}</code>
              </div>` : ""}

            <div class="bf-exec-drawer-grid">
              <div class="bf-exec-section">
                <span class="bf-micro-label">Étapes du plan ${stepsList.length ? `(${stepsList.filter((s) => s.status === "done").length}/${stepsList.length})` : ""}</span>
                ${
                  stepsList.length
                    ? `<ul class="bf-step-list">
                        ${stepsList
                          .map(
                            (st) => `
                          <li class="bf-step-item is-${esc(st.status)}">
                            <span class="bf-step-mark">${st.status === "done" ? uiIcon("check", 11) : st.status === "in_progress" ? `<i class="bf-pulse-dot"></i>` : `<i class="bf-step-ring"></i>`}</span>
                            <span>${esc(st.title)}</span>
                          </li>`,
                          )
                          .join("")}
                      </ul>`
                    : `<p class="bf-empty-inline">Cet agent n'expose pas de liste d'étapes — progression marquée comme indéterminée.</p>`
                }
              </div>

              <div class="bf-exec-section">
                <span class="bf-micro-label">Fichiers modifiés (${modifiedFiles.length})</span>
                ${
                  modifiedFiles.length
                    ? `<ul class="bf-modfile-list">
                        ${modifiedFiles
                          .map(
                            (f) => `
                          <li class="bf-modfile-row" title="${esc(f.path)}">
                            <span class="bf-file-status is-${f.action === "write" ? "A" : "M"}">${f.action === "write" ? "A" : "M"}</span>
                            <code class="bf-modfile-name">${esc(f.name)}</code>
                            <span class="bf-modfile-path">${esc(f.path)}</span>
                            ${f.count > 1 ? `<span class="bf-meta-pill">×${f.count}</span>` : ""}
                          </li>`,
                          )
                          .join("")}
                      </ul>`
                    : `<p class="bf-empty-inline">Aucun fichier modifié sur ce tour.</p>`
                }
              </div>
            </div>

            <div class="bf-exec-drawer-grid">
              <div class="bf-exec-section">
                <span class="bf-micro-label">Outils utilisés &amp; latences (${tools.length})</span>
                ${
                  tools.length
                    ? `<div class="bf-tools-grid">
                        ${tools
                          .map(
                            (t) => `
                          <div class="bf-tool-stat-row">
                            <span class="bf-tool-badge">${esc(t.name)}</span>
                            <span class="bf-tabular">×${t.count}</span>
                            <span class="bf-tabular bf-hint-text">moy. ${esc(latency(t.avgMs))}</span>
                            ${t.errors ? `<span class="bf-status-pill is-error">${t.errors} err</span>` : ""}
                          </div>`,
                          )
                          .join("")}
                      </div>`
                    : `<p class="bf-empty-inline">Aucun appel outil enregistré.</p>`
                }
              </div>

              <div class="bf-exec-section">
                <span class="bf-micro-label">Historique récent (${actionHistory.length})</span>
                ${
                  actionHistory.length
                    ? `<ul class="bf-action-log">
                        ${actionHistory
                          .slice(-6)
                          .reverse()
                          .map(
                            (a) => `
                          <li class="bf-action-log-row is-${esc(a.status)}">
                            <span class="bf-action-log-tool">${esc(a.tool)}</span>
                            <span class="bf-action-log-label">${esc(a.label)}</span>
                            <span class="bf-tabular bf-hint-text">${esc(latency(a.durationMs))}</span>
                          </li>`,
                          )
                          .join("")}
                      </ul>`
                    : `<p class="bf-empty-inline">En attente des premières actions terminées.</p>`
                }
              </div>
            </div>

            ${eta ? `
            <div class="bf-exec-section bf-eta-explain">
              <span class="bf-micro-label">Détail de l'estimation ETA</span>
              <div class="bf-eta-meta-grid">
                <span><strong>Méthode :</strong> ${esc(eta.basis)}</span>
                <span><strong>Confiance :</strong> ${esc(confLabel)}</span>
                <span><strong>Complexité :</strong> ${esc(COMPLEXITY_LABEL[eta.complexity?.tier] || "Standard")} (${eta.complexity?.score ?? "—"})</span>
                ${session.avgToolMs ? `<span><strong>Latence moyenne :</strong> ${esc(latency(session.avgToolMs))}</span>` : ""}
                ${session.tokensPerSec ? `<span><strong>Vitesse :</strong> ${esc(session.tokensPerSec)} tok/s</span>` : ""}
                ${session.disk ? `<span><strong>Disque :</strong> ${esc(diskLabel(session.disk))}</span>` : ""}
              </div>
            </div>` : ""}

            ${renderContextBreakdown(session.contextParts, session.context?.tokens)}
          </div>
        </details>` : ""}
      </div>
    </article>`;
}
