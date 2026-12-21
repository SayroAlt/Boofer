/** 45 s · 2 min 05 · 1 h 04 */
export function duration(ms) {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min ${String(s % 60).padStart(2, "0")}`;
  const h = Math.floor(m / 60);
  return `${h} h ${String(m % 60).padStart(2, "0")}`;
}

/** Compact duration for ETA bounds: "15 s", "1 min 20", "3 min". */
export function compactDuration(ms) {
  const s = Math.max(1, Math.round(ms / 1000));
  if (s < 10) return `${s} s`;
  if (s < 60) return `${Math.round(s / 5) * 5} s`;
  const totalMin = Math.floor(s / 60);
  const remSec = Math.round((s % 60) / 10) * 10;
  if (remSec === 60) return `${totalMin + 1} min`;
  if (totalMin >= 5 || remSec === 0) return `${totalMin} min`;
  return `${totalMin} min ${String(remSec).padStart(2, "0")}`;
}

/** Tool latency: "240 ms", "1.8 s", "14 s". */
export function latency(ms) {
  if (ms === null || ms === undefined) return "—";
  if (ms < 1000) return `${Math.max(1, Math.round(ms))} ms`;
  if (ms < 10_000) return `${(ms / 1000).toFixed(1)} s`;
  return `${Math.round(ms / 1000)} s`;
}

/** 850 KB · 36 MB · 5.2 GB, counted like Windows Explorer (1 MB = 1024 KB). */
export function fileSize(bytes) {
  if (bytes < 1024 ** 2) return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  if (bytes < 1024 ** 3) return `${Math.round(bytes / 1024 ** 2)} MB`;
  return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
}

/** What a chat and its project weigh: "this chat 129 MB · project 762 MB (3 chats)". */
export function diskLabel({ chatBytes, projectBytes, chats }) {
  return `this chat ${fileSize(chatBytes)} · project ${fileSize(projectBytes)} (${chats} chat${chats === 1 ? "" : "s"})`;
}

/** Version strings: is `a` newer than `b`? ("0.2.0" vs "0.1.0") */
export function isNewer(a, b) {
  const pa = a.split(".").map(Number);
  const pb = b.split(".").map(Number);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    if ((pa[i] || 0) !== (pb[i] || 0)) return (pa[i] || 0) > (pb[i] || 0);
  }
  return false;
}

/** A time later today or tomorrow: "15:30", "tomorrow 08:00". */
export function clockTime(ms, now = Date.now()) {
  const d = new Date(ms);
  const hhmm = d.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  return d.toDateString() === new Date(now).toDateString() ? hhmm : `tomorrow ${hhmm}`;
}

/** Rough remaining time (backward-compatible helper): "≈ 40 s", "≈ 3 min". */
export function approx(ms) {
  const s = Math.max(5, Math.round(ms / 1000));
  if (s < 60) return `≈ ${Math.round(s / 5) * 5} s`;
  return `≈ ${compactDuration(ms)}`;
}

/**
 * Formats a structured ETA estimate (`EtaEstimator.estimate(session)`).
 * Displays a clear range when uncertainty is material, or a crisp point value
 * when confidence is high.
 */
export function formatEta(estimate) {
  if (!estimate || estimate.pointMs === null) {
    return estimate?.confidence === "unknown" ? "En calibration…" : "Non estimable";
  }
  if (estimate.pointMs < 5000 && estimate.confidence === "high") {
    return "Bientôt terminé";
  }
  if (estimate.showRange && estimate.minMs !== null && estimate.maxMs !== null) {
    const low = compactDuration(estimate.minMs);
    const high = compactDuration(estimate.maxMs);
    if (low !== high) return `${low} – ${high}`;
  }
  return `≈ ${compactDuration(estimate.pointMs)}`;
}
