import { State } from "../core/states.js";
import { EtaEstimator } from "../core/eta.js";
import { diskLabel, duration, formatEta, latency } from "../core/format.js";
import { compact, describeModel } from "../core/models.js";

const DEFAULT_COMPACT_MS = 75_000;
const CONTEXT_WARN = 0.8;

const esc = (v) => String(v ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

const CONF_LABEL = {
  high: "Fiable",
  medium: "Modéré",
  low: "Incertain",
  unknown: "Calibration",
};

/**
 * Compact & expandable execution monitoring card beneath the Boofer ghost.
 *
 * Clearly distinguishes:
 * - Elapsed time (Écoulé)
 * - Dynamic remaining time / uncertainty range (Restant)
 * - Truthful progress (exact % only when backed by real plan/percent, else "Indéterminée")
 * - Context fill (dedicated gauge, never conflated with task progress)
 *
 * Includes a lightweight expandable details drawer showing current target/command,
 * remaining steps, modified files, tools + average latencies, and ETA basis.
 */
export function createBubble(el, { eta = new EtaEstimator(), onFocus, onToggle } = {}) {
  let expanded = false;
  let lastSessionKey = null;

  el.className =
    "bf-bubble pointer-events-auto mt-1 w-[232px] rounded-2xl bg-white/95 dark:bg-[#120d21]/95 px-2.5 py-2 shadow-lg " +
    "ring-1 ring-black/10 dark:ring-violet-400/20 backdrop-blur-md transition duration-300 opacity-0 translate-y-1";

  el.innerHTML = `
    <div data-focus-hit class="bf-bubble-head">
      <div class="flex items-center gap-1.5 text-[11px] leading-tight">
        <span data-dot class="size-2 shrink-0 rounded-full"></span>
        <span data-title class="min-w-0 flex-1 font-semibold text-zinc-900 dark:text-zinc-100 line-clamp-1"></span>
        <span data-prog-badge class="shrink-0 rounded-full px-1.5 py-px text-[9.5px] font-semibold tabular-nums"></span>
      </div>
      <div data-prompt class="mt-0.5 pl-3.5 text-[10px] italic leading-snug text-zinc-500 dark:text-zinc-400 line-clamp-1"></div>
      <div data-action-wrap class="mt-1 flex items-start gap-1 pl-3.5">
        <span data-tool-chip class="hidden shrink-0 rounded bg-violet-500/15 px-1 py-px font-mono text-[9px] font-semibold text-violet-600 dark:text-violet-300"></span>
        <span data-label class="min-w-0 flex-1 text-[10.5px] font-medium leading-snug text-zinc-700 dark:text-zinc-200 line-clamp-2"></span>
      </div>
    </div>

    <div data-step class="mt-1 pl-3.5 hidden">
      <div class="flex items-center justify-between gap-1 text-[9.5px] leading-tight text-zinc-500 dark:text-zinc-300">
        <span data-step-name class="line-clamp-1"></span>
        <span data-step-count class="shrink-0 font-semibold tabular-nums"></span>
      </div>
    </div>

    <div data-metrics class="mt-1.5 grid grid-cols-2 gap-1">
      <div class="bf-bubble-stat">
        <span class="bf-bubble-stat-k">Écoulé</span>
        <span data-elapsed class="bf-bubble-stat-v tabular-nums">—</span>
      </div>
      <div class="bf-bubble-stat" data-eta-tile>
        <span class="bf-bubble-stat-k">Restant</span>
        <span data-eta class="bf-bubble-stat-v tabular-nums">—</span>
      </div>
    </div>

    <div data-progress-wrap class="mt-1.5">
      <div class="mb-0.5 flex items-center justify-between text-[9.5px] text-zinc-500 dark:text-zinc-400">
        <span>Progression</span>
        <span data-progress-text class="font-semibold tabular-nums"></span>
      </div>
      <div class="h-1.5 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
        <div data-bar class="h-full rounded-full transition-[width] duration-500"></div>
      </div>
    </div>

    <div data-context class="mt-1.5 hidden">
      <div class="mb-0.5 flex items-center justify-between text-[9.5px] text-zinc-500 dark:text-zinc-400">
        <span>Contexte</span>
        <span data-context-pct class="tabular-nums font-medium"></span>
      </div>
      <div class="h-1 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
        <div data-context-bar class="h-full rounded-full transition-[width] duration-500"></div>
      </div>
    </div>

    <div class="mt-1.5 flex items-center justify-between gap-1 border-t border-black/5 pt-1 text-[9.5px] text-zinc-500 dark:border-white/10 dark:text-zinc-400">
      <span data-summary class="min-w-0 flex-1 truncate tabular-nums"></span>
      <button type="button" data-toggle-details class="bf-bubble-toggle shrink-0 rounded px-1.5 py-0.5 text-[9.5px] font-semibold text-violet-600 hover:bg-violet-500/10 dark:text-violet-300">
        Détails ▾
      </button>
    </div>

    <div data-details-panel class="bf-bubble-drawer hidden mt-1.5 space-y-1.5 border-t border-black/5 pt-1.5 text-[10px] dark:border-white/10"></div>
  `;

  const $ = (name) => el.querySelector(`[data-${name}]`);
  const ui = {
    dot: $("dot"),
    title: $("title"),
    progBadge: $("prog-badge"),
    prompt: $("prompt"),
    toolChip: $("tool-chip"),
    label: $("label"),
    step: $("step"),
    stepName: $("step-name"),
    stepCount: $("step-count"),
    metrics: $("metrics"),
    elapsed: $("elapsed"),
    etaTile: $("eta-tile"),
    eta: $("eta"),
    progressWrap: $("progress-wrap"),
    progressText: $("progress-text"),
    bar: $("bar"),
    context: $("context"),
    contextBar: $("context-bar"),
    contextPct: $("context-pct"),
    summary: $("summary"),
    toggleBtn: $("toggle-details"),
    drawer: $("details-panel"),
  };

  ui.toggleBtn.addEventListener("click", (event) => {
    event.stopPropagation();
    expanded = !expanded;
    ui.drawer.classList.toggle("hidden", !expanded);
    ui.toggleBtn.textContent = expanded ? "Masquer ▴" : "Détails ▾";
    onToggle?.(expanded);
  });

  $("focus-hit").addEventListener("click", () => onFocus?.());

  function renderDrawer(session, d, etaEst, context, disk) {
    const sections = [];

    if (d.actionDetail) {
      sections.push(`<div>
        <div class="bf-bubble-sec-k">Action / Cible</div>
        <div class="bf-bubble-code">${esc(d.actionDetail)}</div>
      </div>`);
    }

    const stepsList = Array.isArray(d.stepsList) ? d.stepsList : [];
    if (stepsList.length) {
      const rem = stepsList.filter((s) => s.status !== "done");
      sections.push(`<div>
        <div class="bf-bubble-sec-k">Étapes restantes (${rem.length}/${stepsList.length})</div>
        <ul class="space-y-0.5">
          ${rem
            .slice(0, 4)
            .map(
              (s) => `<li class="flex items-start gap-1 leading-snug">
                <span class="mt-0.5 shrink-0">${s.status === "in_progress" ? "●" : "○"}</span>
                <span>${esc(s.title)}</span>
              </li>`,
            )
            .join("")}
          ${rem.length > 4 ? `<li class="text-zinc-400">+${rem.length - 4} autre(s)…</li>` : ""}
        </ul>
      </div>`);
    }

    const modFiles = Array.isArray(d.modifiedFiles) ? d.modifiedFiles : [];
    if (modFiles.length) {
      sections.push(`<div>
        <div class="bf-bubble-sec-k">Fichiers modifiés (${modFiles.length})</div>
        <ul class="space-y-0.5">
          ${modFiles
            .slice(0, 4)
            .map(
              (f) => `<li class="flex items-center justify-between gap-1 font-mono text-[9.5px]" title="${esc(f.path)}">
                <span class="truncate">${f.action === "write" ? "+" : "~"} ${esc(f.name)}</span>
                ${f.count > 1 ? `<span class="text-zinc-400">×${f.count}</span>` : ""}
              </li>`,
            )
            .join("")}
          ${modFiles.length > 4 ? `<li class="text-zinc-400">+${modFiles.length - 4} fichier(s)…</li>` : ""}
        </ul>
      </div>`);
    }

    const tools = Array.isArray(d.tools) ? d.tools : [];
    if (tools.length) {
      sections.push(`<div>
        <div class="bf-bubble-sec-k">Outils &amp; latences</div>
        <div class="flex flex-wrap gap-1">
          ${tools
            .slice(0, 5)
            .map(
              (t) => `<span class="rounded bg-zinc-100 px-1 py-px font-mono text-[9px] dark:bg-white/10">
                ${esc(t.name)} ×${t.count} · ${esc(latency(t.avgMs))}
              </span>`,
            )
            .join("")}
        </div>
      </div>`);
    }

    if (etaEst?.basis) {
      sections.push(`<div>
        <div class="bf-bubble-sec-k">Estimation (${esc(CONF_LABEL[etaEst.confidence] || "Calibration")})</div>
        <p class="leading-snug text-zinc-500 dark:text-zinc-400">${esc(etaEst.basis)}${d.tokensPerSec ? ` · ${d.tokensPerSec} tok/s` : ""}</p>
      </div>`);
    }

    if (disk) {
      sections.push(`<div class="text-[9px] text-zinc-400">${esc(diskLabel(disk))}</div>`);
    }

    ui.drawer.innerHTML = sections.length
      ? sections.join("")
      : `<p class="text-zinc-400">Aucun détail supplémentaire exposé pour le moment.</p>`;
  }

  return {
    el,
    isExpanded: () => expanded,
    /**
     * @param context { tokens, window, model, compactMs } of a Claude Code session, if known
     * @param disk { chatBytes, projectBytes, chats } of that session, if known
     */
    render(session, context = null, disk = null) {
      const visible = Boolean(session && session.state !== State.IDLE);
      el.classList.toggle("hidden", !visible);
      el.classList.toggle("opacity-0", !visible);
      el.classList.toggle("translate-y-1", !visible);
      if (!visible) {
        if (expanded) {
          expanded = false;
          ui.drawer.classList.add("hidden");
          ui.toggleBtn.textContent = "Détails ▾";
        }
        return;
      }

      if (session.key !== lastSessionKey) {
        lastSessionKey = session.key;
      }

      const d = session.details ?? {};
      const done = session.state === State.DONE;
      const compacting = session.state === State.COMPACTING ? d.compact : null;
      const compactMs = context?.compactMs ?? DEFAULT_COMPACT_MS;
      const compactPct = compacting ? Math.min(95, Math.round(((Date.now() - compacting.startedAt) / compactMs) * 100)) : 0;
      const onlyCompacting = Boolean(compacting && d.compactOnly);

      const progInfo = eta.progressInfo(session);
      const exactKnown = onlyCompacting || (progInfo.kind === "exact" && typeof progInfo.value === "number");
      const pctValue = onlyCompacting ? compactPct : exactKnown ? Math.round(progInfo.value * 100) : null;
      const etaEst = done || compacting ? null : eta.estimate(session);

      ui.dot.style.background = session.color;
      ui.bar.style.background = session.color;

      const model = d.model ?? context?.model;
      const agentLabel = model ? `${session.agent} · ${describeModel(model).name}` : session.agent;
      ui.title.textContent = session.headline ?? [session.project, agentLabel].filter(Boolean).join(" · ");
      ui.title.title = ui.title.textContent;

      if (done) {
        ui.progBadge.textContent = "Terminé";
        ui.progBadge.className = "shrink-0 rounded-full bg-emerald-500/15 px-1.5 py-px text-[9.5px] font-semibold text-emerald-600 dark:text-emerald-300";
      } else if (exactKnown) {
        ui.progBadge.textContent = `${pctValue}%`;
        ui.progBadge.className = "shrink-0 rounded-full bg-violet-500/15 px-1.5 py-px text-[9.5px] font-semibold tabular-nums text-violet-600 dark:text-violet-300";
      } else {
        ui.progBadge.textContent = "En cours";
        ui.progBadge.className = "shrink-0 rounded-full bg-zinc-200/80 px-1.5 py-px text-[9.5px] font-semibold text-zinc-600 dark:bg-white/10 dark:text-zinc-300";
      }

      ui.prompt.textContent = d.prompt ? `“${d.prompt}”` : "";
      ui.prompt.classList.toggle("hidden", !d.prompt);

      const activeToolName = !done && !compacting ? d.activeTool?.tool : null;
      ui.toolChip.textContent = activeToolName || "";
      ui.toolChip.classList.toggle("hidden", !activeToolName);
      ui.label.textContent = compacting ? "Compaction du contexte…" : session.label;
      ui.label.title = d.actionDetail || session.label || "";

      // Step row (only when real plan exists or auto-compacting)
      const step = !done && !compacting ? d.step : null;
      ui.step.classList.toggle("hidden", !step && !(compacting && !onlyCompacting));
      if (compacting && !onlyCompacting) {
        ui.stepName.textContent = "Compaction automatique";
        ui.stepCount.textContent = `${compactPct}%`;
      } else if (step) {
        ui.stepName.textContent = step.name || `Étape ${step.index}`;
        ui.stepCount.textContent = `${step.done ?? Math.max(0, step.index - 1)}/${step.count}`;
      }

      // Separate Elapsed vs Remaining ETA (or range)
      const elapsed = d.startedAt ? Date.now() - d.startedAt : 0;
      ui.metrics.classList.toggle("hidden", done);
      if (!done) {
        ui.elapsed.textContent = elapsed ? duration(elapsed) : "0 s";
        if (compacting) {
          const leftCompact = Math.max(0, compacting.startedAt + compactMs - Date.now());
          ui.eta.textContent = leftCompact < 5_000 ? "Bientôt fini" : `≈ ${duration(leftCompact)}`;
          ui.etaTile.title = "Durée habituelle de compaction";
        } else {
          ui.eta.textContent = formatEta(etaEst);
          ui.etaTile.title = etaEst?.basis || "";
        }
      }

      // Truthful progress bar (no artificial %)
      ui.progressWrap.classList.toggle("hidden", done);
      if (!done) {
        ui.progressText.textContent = exactKnown
          ? (onlyCompacting ? `${compactPct}%` : progInfo.label !== `${pctValue}%` ? `${progInfo.label} · ${pctValue}%` : `${pctValue}%`)
          : "Indéterminée";
        ui.bar.classList.toggle("bar-indeterminate", !exactKnown);
        ui.bar.style.width = exactKnown ? `${pctValue}%` : "";
      }

      // Separate Context gauge
      const fill = context?.tokens && !compacting && !done ? Math.min(1, context.tokens / context.window) : null;
      ui.context.classList.toggle("hidden", fill === null);
      if (fill !== null) {
        const warn = fill >= CONTEXT_WARN;
        const pct = Math.round(fill * 100);
        ui.contextBar.style.width = `${pct}%`;
        ui.contextBar.style.background = warn ? "#f59e0b" : "#8b5cf6";
        ui.contextPct.textContent = `${pct}% · ${compact(context.tokens)}/${compact(context.window)}`;
        ui.context.title = `${compact(context.tokens)} / ${compact(context.window)} tokens${disk ? `\n${diskLabel(disk)}` : ""}`;
      }

      // Compact summary footer
      const fileCount = d.modifiedFiles?.length || d.files || 0;
      const summaryParts = [
        d.steps ? `${d.steps} act.` : "",
        fileCount ? `${fileCount} fich.` : "",
        d.avgToolMs ? `moy ${latency(d.avgToolMs)}` : "",
        d.tokensPerSec ? `${d.tokensPerSec} t/s` : "",
        d.errors ? `${d.errors} err` : "",
        done && d.cost ? d.cost.label.replace(/^💰\s*/, "") : "",
      ].filter(Boolean);
      ui.summary.textContent = summaryParts.join(" · ") || (done ? "Tâche terminée" : "Suivi actif");

      if (expanded) {
        renderDrawer(session, d, etaEst, context, disk);
      }
    },
  };
}
