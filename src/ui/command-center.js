import logo from "../../assets/icon.png";
import { AGENTS, MISSION_KEY, REVIEW_PREFIX, ACTIVE, readMissions, blockedBy, transition, removeMission, missionPrompt, summarize, needsReview } from "../core/orchestrator.js";
import { loadHistory, todayStats } from "../core/history.js";
import { duration } from "../core/format.js";

const esc = (value) => String(value ?? "").replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const empty = (text) => `<p class="cc-empty">${text}</p>`;
const STATES = { thinking: "Thinking", tool: "Working", streaming: "Writing", compacting: "Compacting", attention: "Needs you", error: "Error", done: "Done", idle: "Idle" };

export function createCommandCenter({ isTauri, emit, listen, navigate }) {
  const overview = document.getElementById("page-overview");
  const orchestrator = document.getElementById("page-orchestrator");
  let missions = [], sessions = [], received = false, timer, page, readable = true;
  let lastSeen = 0;
  try { missions = readMissions(localStorage); } catch { readable = false; }
  const hero = (title, action, target) => `<section class="cc-workspace-head"><img src="${logo}" alt="" width="44" height="44"><h2>${title}</h2><button class="cc-button" data-go="${target}">${action} ↗</button></section>`;
  overview.innerHTML = `${hero("Overview", "Missions", "orchestrator")}
    <p class="cc-connection"></p><div id="cc-metrics" class="cc-metrics"></div>
    <section class="cc-panel"><div class="cc-heading"><h3>Agent activity</h3><button data-go="live" class="cc-button">Details ↗</button></div><div id="cc-sessions"></div></section>
    <div class="cc-columns"><section class="cc-panel"><div class="cc-heading"><h3>Up next</h3><button data-go="orchestrator" class="cc-button">Plan work ↗</button></div><div id="cc-next"></div></section>
    <section class="cc-panel"><h3>Today’s activity</h3><div id="cc-today"></div><button data-go="today" class="cc-button">See history ↗</button></section></div>`;
  orchestrator.innerHTML = `${hero("Mission board", "Overview", "overview")}
    <p id="cc-message" role="status" aria-live="polite"></p>
    <details class="cc-panel cc-compose"><summary><strong>＋ New mission</strong><span id="cc-progress"></span></summary><form id="cc-form" class="cc-form">
      <label class="cc-wide">Mission title<input name="title" required maxlength="160" placeholder="Build the settings page"></label>
      <label>Project<input name="project" maxlength="240" placeholder="Boofer"></label>
      <label>Assign to<select name="agent">${AGENTS.map((a) => `<option>${a}</option>`).join("")}</select></label>
      <label class="cc-wide">Brief<textarea name="prompt" required maxlength="12000" rows="3" placeholder="Describe the outcome, constraints and how to verify the result."></textarea></label>
      <label class="cc-wide">Starts after<select name="dependsOn" id="cc-dependency"><option value="">No dependency — ready to start</option></select></label>
      <button class="cc-button cc-primary" type="submit">+ Add mission</button>
    </form></details>
    <div id="cc-board" class="cc-board"></div>
    <dialog id="cc-link" class="cc-panel m-auto"><form method="dialog" class="grid gap-3">
      <label>Live session<select id="cc-session-choice" class="block w-full"></select></label>
      <p class="cc-note">When this session finishes a turn, review the result here.</p>
      <div><button value="cancel" class="cc-button">Cancel</button> <button value="save" class="cc-button cc-primary">Save link</button></div>
    </form></dialog>`;
  const message = (text) => { document.getElementById("cc-message").textContent = text; };
  if (!readable) message("Saved missions could not be read. They have been kept; changes are disabled to protect them.");

  function save(next) {
    if (!readable) throw new Error("Saved missions are unreadable. Changes are disabled.");
    localStorage.setItem(MISSION_KEY, JSON.stringify(next));
    missions = next;
    renderBoard();
    renderOverview();
  }
  const form = document.getElementById("cc-form");
  const dialog = document.getElementById("cc-link");
  const choice = document.getElementById("cc-session-choice");
  let linking = null;
  dialog.addEventListener("close", () => {
    if (dialog.returnValue !== "save") return;
    const mission = missions.find(m => m.id === linking && m.status === "running");
    if (!mission || (mission.sessionKey || "") === choice.value) return;
    try {
      save(missions.map(m => m !== mission ? m : { ...m, sessionKey: choice.value,
        sessionLabel: choice.selectedOptions[0].textContent, linkToken: choice.value ? crypto.randomUUID() : null }));
      message(choice.value ? "Session linked." : "Session unlinked.");
    } catch (error) { message(error.message); }
  });
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const values = Object.fromEntries(new FormData(form));
    if (!values.title.trim() || !values.prompt.trim()) return message("Enter a title and a brief.");
    try {
      save([...missions, { ...values, title: values.title.trim(), prompt: values.prompt.trim(), project: values.project.trim(), id: crypto.randomUUID(), status: "queued" }]);
      form.reset();
      form.closest("details").open = false;
      form.closest("details").querySelector("summary").focus();
      message("Mission saved on this device.");
    } catch (error) { message(`Could not save: ${error.message}`); }
  });
  function renderBoard() {
    const dependency = document.getElementById("cc-dependency");
    const selected = dependency.value;
    dependency.innerHTML = `<option value="">No dependency — ready to start</option>${missions.map((m) => `<option value="${esc(m.id)}">${esc(m.title)}</option>`).join("")}`;
    dependency.value = missions.some((m) => m.id === selected) ? selected : "";
    const stats = summarize(sessions, missions);
    document.getElementById("cc-progress").textContent = `${stats.done} / ${missions.length} completed`;
    document.getElementById("cc-board").innerHTML = [["queued", "Queued"], ["running", "In progress"], ["done", "Completed"]].map(([status, title]) => {
      const list = missions.filter((m) => m.status === status);
      return `<section class="cc-lane"><h4>${title} <span>${list.length}</span></h4>${list.length ? list.map((m) => {
        const blocked = blockedBy(m, missions);
        return `<article class="cc-mission"><span class="cc-eyebrow">${esc(m.agent)}${m.project ? ` · ${esc(m.project)}` : ""}</span><h5>${esc(m.title)}</h5>
          <p class="cc-brief">${esc(m.prompt)}</p>${blocked ? `<p class="cc-blocked">Waiting for: ${esc(blocked)}</p>` : ""}
          <div class="cc-actions"><button class="cc-button" data-action="copy" data-id="${esc(m.id)}">Copy prompt</button>
          ${status === "queued" ? `<button class="cc-button cc-primary" data-action="running" data-id="${esc(m.id)}" ${blocked ? "disabled" : ""}>Start tracking</button>` : ""}
          ${status === "running" ? `<button class="cc-button" data-action="link" data-id="${esc(m.id)}">${m.sessionKey ? esc(m.sessionLabel) : "Link session"}</button>
            <button class="cc-button cc-primary" data-action="done" data-id="${esc(m.id)}">${needsReview(localStorage, m) ? "Session finished · Confirm done" : "Mark done"}</button>` : ""}
          ${status !== "queued" ? `<button class="cc-button" data-action="queued" data-id="${esc(m.id)}">Requeue</button>` : ""}
          <button class="cc-button" data-action="delete" data-id="${esc(m.id)}" ${missions.some((other) => other.dependsOn === m.id) ? 'disabled title="Other missions depend on this one"' : ""}>Delete</button></div></article>`;
      }).join("") : empty("No missions here yet.")}</section>`;
    }).join("");
  }
  document.getElementById("cc-board").addEventListener("click", async (event) => {
    const button = event.target.closest("button[data-action]");
    if (!button) return;
    const { action, id } = button.dataset;
    const mission = missions.find((m) => m.id === id);
    if (!mission) return;
    try {
      if (action === "link") {
        linking = id;
        const options = sessions.map(s => new Option(`${s.project || s.agent} · ${s.agent} · ${s.key}`, s.key));
        if (mission.sessionKey && !options.some(o => o.value === mission.sessionKey)) options.push(new Option(mission.sessionLabel, mission.sessionKey));
        choice.replaceChildren(new Option("No linked session", ""), ...options);
        choice.value = mission.sessionKey || "";
        dialog.returnValue = "";
        dialog.showModal();
      } else if (action === "copy") {
        await navigator.clipboard.writeText(missionPrompt(mission, missions));
        message(`Prompt copied. Paste it into ${mission.agent} to launch the work.`);
      } else if (action === "delete") {
        if (window.confirm(`Delete “${mission.title}”?`)) { save(removeMission(missions, id)); message("Mission deleted."); }
      } else {
        const updated = transition(missions, id, action);
        if (action !== "running") Object.assign(updated.find(m => m.id === id), { sessionKey: "", sessionLabel: "", linkToken: null });
        save(updated);
        const unlocked = action === "done" ? missions.filter(m => m.status === "queued" && m.dependsOn === id) : [];
        message(unlocked.length ? `Ready to start: ${unlocked.map(m => m.title).join(", ")}` : action === "running" ? "Tracking started. Paste the prompt in your agent to run it." : "Mission updated.");
      }
    } catch (error) { message(`Could not complete the action: ${error.message}`); }
  });

  function renderOverview() {
    const stats = summarize(sessions, missions);
    overview.querySelector(".cc-connection").textContent = !isTauri ? "Browser preview · sample sessions" : !received ? "Connecting to Boofer…" : Date.now() - lastSeen > 10_000 ? "Connection interrupted · showing last known sessions" : "Live from your desktop · refreshes every 2 seconds";
    document.getElementById("cc-metrics").innerHTML = [[stats.working, "Working now"], [stats.attention, "Need attention"], [stats.ready, "Missions ready"], [stats.done, "Missions done"]].map(([value, label]) => `<div class="cc-stat"><strong>${value}</strong><span>${label}</span></div>`).join("");
    const ranked = [...sessions].sort((a, b) => Number(["attention", "error"].includes(b.state)) - Number(["attention", "error"].includes(a.state)));
    document.getElementById("cc-sessions").innerHTML = ranked.length ? ranked.map((s) => `<article class="cc-session"><div><h4>${esc(s.project || s.agent)}</h4><p>${esc(s.agent)}${s.model ? ` · ${esc(s.model)}` : ""}</p><p>${esc(s.label || "Waiting for your request")}</p></div><span class="cc-state ${["attention", "error"].includes(s.state) ? "cc-needs" : ACTIVE.has(s.state) ? "cc-active" : ""}">${esc(STATES[s.state] || s.state)}</span></article>`).join("") : empty(received || !isTauri ? "All quiet. Start a task in Claude Code, Codex or Antigravity to see it here." : "Waiting for the ghost’s session snapshot…");
    const ready = missions.filter((m) => m.status === "queued" && !blockedBy(m, missions));
    document.getElementById("cc-next").innerHTML = ready.length ? ready.slice(0, 4).map((m) => `<div class="cc-next-item"><strong>${esc(m.title)}</strong><p>${esc(m.agent)}${m.project ? ` · ${esc(m.project)}` : ""}</p></div>`).join("") : empty("No missions ready. Add a mission or complete its prerequisite.");
    const today = todayStats(loadHistory());
    document.getElementById("cc-today").innerHTML = `<p class="cc-total">${today.tasks} <span>finished tasks</span></p><p class="cc-note">${duration(today.ms)} of agent time · ${today.files} file changes</p>`;
  }
  function onNavigate(event) {
    const button = event.target.closest("[data-go]");
    if (button) navigate(button.dataset.go);
  }
  overview.addEventListener("click", onNavigate);
  orchestrator.addEventListener("click", onNavigate);
  // Register before requesting to avoid dropping the first snapshot.
  const listening = isTauri ? listen("live-sessions", ({ payload }) => {
    sessions = Array.isArray(payload) ? payload : [];
    received = true;
    lastSeen = Date.now();
    if (page === "overview") renderOverview();
  }) : Promise.resolve();
  listening.catch(() => { overview.querySelector(".cc-connection").textContent = "Could not connect to live sessions. Reopen Boofer to retry."; });
  window.addEventListener("storage", (event) => {
    if (event.key?.startsWith(REVIEW_PREFIX)) { renderBoard(); return; }
    if (event.key !== MISSION_KEY && event.key !== null) return;
    try { missions = readMissions(localStorage); readable = true; renderBoard(); renderOverview(); }
    catch { readable = false; message("Saved missions could not be read. Changes are disabled."); }
  });
  renderBoard();
  renderOverview();
  return {
    start(next) {
      this.stop(); page = next;
      renderOverview();
      const refresh = async () => {
        if (isTauri) {
          try { await listening; if (page === next) await emit("live-request"); } catch { /* Connection state remains visible. */ }
        } else {
          sessions = [
            { agent: "Claude Code", project: "Boofer", state: "tool", label: "Building the settings page" },
            { agent: "Codex", project: "Boofer", state: "attention", label: "Waiting for your approval" },
            { agent: "Antigravity", project: "Website", state: "idle", label: "Ready for the next task" },
          ].map(s => ({ ...s, key: `demo:${s.agent}` }));
        }
        if (page === "overview") renderOverview();
      };
      refresh(); timer = setInterval(refresh, 2000);
    },
    stop() { clearInterval(timer); page = null; },
  };
}
