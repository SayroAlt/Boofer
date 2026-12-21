import { estimateTokens, repromptForAI } from "./compress.js";
import { getProvider } from "./providers.js";

/**
 * Boofer Enhance — deterministic prompt quality analyzer, ambiguity detector,
 * interactive clarification builder, mode-aware optimizer, and diff comparator.
 *
 * Works completely offline/locally with zero latency, and cleanly integrates
 * with existing Reprompt (`repromptForAI`) and optional backend AI enhancers
 * once `docs/boofer-next-contract.md` exposes them.
 */

export const ENHANCE_MODES = [
  {
    id: "quick",
    label: "Quick",
    tagline: "Fast token-efficient rewrite (Reprompt AI-code)",
  },
  {
    id: "smart",
    label: "Smart",
    tagline: "Clarifies ambiguities and structures key constraints",
  },
  {
    id: "expert",
    label: "Expert",
    tagline: "Complete specification with scope, guardrails, and verification",
  },
];

const VAGUE_ACTION_RE = /\b(fix|improve|optimize|better|clean\s*up|refactor|update|change|make it|do it|handle|ameliorer|améliorer|corriger|corrige|optimiser|optimise|refaire|changer|change|faire|truc|machin)\b/i;
const SPECIFIC_FILE_RE = /(?:[\w.-]+\/[\w./-]+|[\w-]+\.(?:js|ts|tsx|jsx|rs|py|go|css|html|json|md|sql|yaml|yml|toml)|`[^`]+`)/i;
const CONSTRAINT_RE = /\b(don['’]?t|do not|never|must|avoid|without|keep|preserve|only|within|limit|compatible|ne pas|jamais|sans|garder|conserver|uniquement|contrainte|éviter|ne modifie pas)\b/i;
const OUTPUT_RE = /\b(return|output|format|json|markdown|diff|patch|test|tests|verify|check|summary|list|table|report|explique|retourne|vérifie|tester|rapport|livrable|format)\b/i;
const CONTEXT_RE = /\b(in|on|using|with|stack|react|vite|tauri|rust|node|api|component|module|endpoint|database|dans|avec|pour|projet|composant|page|route|backend|frontend)\b/i;
const POLITE_NOISE_RE = /\b(please|thanks|thank you|hello|hi|hey|s'il te pla[iî]t|stp|svp|bonjour|salut|merci|coucou)\b/i;

function clamp(n, min, max) {
  return Math.max(min, Math.min(max, n));
}

function detectLanguage(text) {
  const fr = (text.match(/\b(le|la|les|des|une|un|dans|pour|avec|sans|pas|je|tu|nous|faire|corrige|ajoute|crée|améliorer|fichier)\b/gi) ?? []).length;
  const en = (text.match(/\b(the|and|for|with|without|not|add|fix|create|build|file|make|should|must|please)\b/gi) ?? []).length;
  return fr > en ? "fr" : "en";
}

/**
 * Diagnoses a prompt and returns quality dimensions, detected ambiguities,
 * and interactive clarification questions (0 questions if already clear).
 */
export function analyzePrompt(rawText, { targetAgent = "claude-code", mode = "smart" } = {}) {
  const text = String(rawText ?? "").trim();
  const tokens = estimateTokens(text);
  const lang = detectLanguage(text);

  if (!text) {
    return {
      empty: true,
      lang,
      tokens: 0,
      score: 0,
      grade: "empty",
      isAlreadyClear: false,
      dimensions: { clarity: 0, context: 0, constraints: 0, output: 0 },
      ambiguities: [],
      questions: [],
      summary: lang === "fr"
        ? "Saisis un prompt pour lancer le diagnostic de qualité."
        : "Enter a prompt to run the quality diagnostic.",
    };
  }

  const words = text.split(/\s+/).filter(Boolean);
  const hasFileOrCode = SPECIFIC_FILE_RE.test(text);
  const hasContext = hasFileOrCode || CONTEXT_RE.test(text) || words.length >= 18;
  const hasConstraints = CONSTRAINT_RE.test(text);
  const hasOutput = OUTPUT_RE.test(text);
  const hasVagueAction = VAGUE_ACTION_RE.test(text) && words.length < 22 && !hasFileOrCode;
  const hasNoise = POLITE_NOISE_RE.test(text);
  const isVeryShort = words.length < 7;
  const multiGoalCount = (text.match(/\b(and also|also|et aussi|en plus|puis)\b/gi) ?? []).length;

  let clarity = 72;
  if (isVeryShort) clarity -= 32;
  else if (words.length >= 14) clarity += 14;
  if (hasVagueAction) clarity -= 24;
  if (hasFileOrCode) clarity += 14;
  if (hasNoise) clarity -= 6;
  if (multiGoalCount >= 2) clarity -= 10;

  let context = 42;
  if (hasFileOrCode) context += 38;
  if (CONTEXT_RE.test(text)) context += 22;
  if (words.length >= 24) context += 12;

  let constraints = hasConstraints ? 88 : (words.length >= 30 ? 64 : 38);
  let output = hasOutput ? 90 : (words.length >= 28 ? 66 : 40);

  clarity = clamp(Math.round(clarity), 10, 100);
  context = clamp(Math.round(context), 10, 100);
  constraints = clamp(Math.round(constraints), 10, 100);
  output = clamp(Math.round(output), 10, 100);

  const score = Math.round(clarity * 0.34 + context * 0.26 + constraints * 0.2 + output * 0.2);

  const ambiguities = [];
  const questions = [];

  const fr = lang === "fr";

  if (!hasFileOrCode && (isVeryShort || hasVagueAction || context < 70)) {
    ambiguities.push({
      id: "scope",
      severity: isVeryShort || hasVagueAction ? "high" : "medium",
      category: fr ? "Périmètre" : "Scope",
      title: fr ? "Cible ou fichiers non précisés" : "Target files or scope unspecified",
      detail: fr
        ? "L'agent devra deviner quels modules, fichiers ou écrans modifier."
        : "The agent has to guess which files, modules, or screens should change.",
    });
    questions.push({
      id: "scope",
      ambiguityId: "scope",
      prompt: fr ? "Quel est le périmètre exact à modifier ?" : "What is the exact scope or target?",
      quickAnswers: fr
        ? ["Frontend uniquement (UI/styles)", "Logique métier & état", "Un fichier précis", "Audit sans modifier le code"]
        : ["Frontend UI only", "Core logic & state", "Specific file(s)", "Read-only audit first"],
      placeholder: fr ? "Ex: src/ui/chat-view.js et src/settings.css" : "e.g. src/ui/chat-view.js and styles",
    });
  }

  if (hasVagueAction || isVeryShort) {
    ambiguities.push({
      id: "goal",
      severity: "high",
      category: fr ? "Objectif" : "Intent",
      title: fr ? "Critère de réussite implicite" : "Success criteria are implicit",
      detail: fr
        ? "Les verbes généraux (« améliorer », « corriger ») laissent plusieurs interprétations possibles."
        : "Broad verbs ('fix', 'improve', 'optimize') can be interpreted in multiple ways.",
    });
    questions.push({
      id: "goal",
      ambiguityId: "goal",
      prompt: fr ? "Quel résultat concret attends-tu ?" : "What concrete outcome defines success?",
      quickAnswers: fr
        ? ["Corriger un bug reproductible", "Ajouter une fonctionnalité complète", "Améliorer perf / lisibilité", "Proposer un plan avant d'agir"]
        : ["Fix a reproducible bug", "Implement a complete feature", "Improve performance / clarity", "Propose a plan first"],
      placeholder: fr ? "Ex: supprimer le flash au chargement et ajouter un test" : "e.g. eliminate flicker on load and add a regression test",
    });
  }

  if (!hasConstraints && mode !== "quick" && score < 84) {
    ambiguities.push({
      id: "constraints",
      severity: "medium",
      category: fr ? "Contraintes" : "Constraints",
      title: fr ? "Aucune contrainte ou garde-fou" : "No guardrails or constraints stated",
      detail: fr
        ? "Sans limites explicites, l'agent peut refactoriser au-delà du besoin ou ajouter des dépendances."
        : "Without explicit boundaries, the agent may refactor unrelated code or add dependencies.",
    });
    questions.push({
      id: "constraints",
      ambiguityId: "constraints",
      prompt: fr ? "Quelles contraintes doivent être respectées ?" : "Which guardrails should the agent respect?",
      quickAnswers: fr
        ? ["Aucune nouvelle dépendance", "Modifications minimales et ciblées", "Conserver la rétrocompatibilité", "Ne pas toucher au backend"]
        : ["No new dependencies", "Minimal targeted diff", "Keep backward compatibility", "Do not touch backend"],
      placeholder: fr ? "Ex: rester compatible Tailwind v4 et Tauri v2" : "e.g. keep existing API signatures intact",
    });
  }

  if (!hasOutput && (mode === "expert" || score < 78)) {
    ambiguities.push({
      id: "output",
      severity: "low",
      category: fr ? "Validation" : "Verification",
      title: fr ? "Format de sortie ou vérification manquant" : "Output format or verification missing",
      detail: fr
        ? "Indiquer comment vérifier le travail (tests, build, résumé concis) améliore nettement la fiabilité."
        : "Specifying verification (tests, build, concise diff summary) significantly increases reliability.",
    });
    questions.push({
      id: "output",
      ambiguityId: "output",
      prompt: fr ? "Comment valider et présenter le résultat ?" : "How should the result be verified and returned?",
      quickAnswers: fr
        ? ["Exécuter les tests + résumé concis", "Patch complet avec explication courte", "Liste d'options comparées", "Uniquement le code prêt à coller"]
        : ["Run tests + concise summary", "Apply changes + short rationale", "Compare options first", "Code only, no filler"],
      placeholder: fr ? "Ex: lancer node --test et lister les fichiers modifiés" : "e.g. run unit tests and list modified files",
    });
  }

  if (hasNoise && score < 90) {
    ambiguities.push({
      id: "tokens",
      severity: "low",
      category: fr ? "Efficacité" : "Token hygiene",
      title: fr ? "Formules superflues détectées" : "Politeness / filler phrases detected",
      detail: fr
        ? "Retirer les formules de politesse réduit les tokens sans perte d'information."
        : "Trimming filler phrases lowers token cost without losing intent.",
    });
  }

  const isAlreadyClear = score >= 82 && ambiguities.filter((a) => a.severity !== "low").length === 0;
  const grade = score >= 82 ? "strong" : score >= 60 ? "fair" : "needs-clarity";
  const provider = getProvider(targetAgent);

  const summary = isAlreadyClear
    ? (fr
      ? `Prompt déjà précis (${score}/100) — prêt pour ${provider.name} sans étape supplémentaire.`
      : `Prompt is already clear (${score}/100) — ready for ${provider.name} without extra friction.`)
    : (fr
      ? `${ambiguities.length} point${ambiguities.length > 1 ? "s" : ""} à clarifier pour optimiser la réponse de ${provider.name}.`
      : `${ambiguities.length} ambiguity item${ambiguities.length > 1 ? "s" : ""} detected for ${provider.name}.`);

  return {
    empty: false,
    lang,
    tokens,
    score,
    grade,
    isAlreadyClear,
    dimensions: { clarity, context, constraints, output },
    ambiguities,
    questions: isAlreadyClear ? [] : questions,
    summary,
  };
}

/**
 * Generates an optimized prompt tailored to the selected mode, target agent,
 * and interactive clarification answers.
 */
export function buildEnhancedPrompt(rawText, { mode = "smart", targetAgent = "claude-code", answers = {} } = {}) {
  const original = String(rawText ?? "").trim();
  const beforeTokens = estimateTokens(original);
  if (!original) {
    return {
      text: "",
      beforeTokens: 0,
      afterTokens: 0,
      tokenDelta: 0,
      savedPct: 0,
      mode,
      targetAgent,
      appliedAnswers: [],
    };
  }

  const lang = detectLanguage(original);
  const fr = lang === "fr";
  const provider = getProvider(targetAgent);
  const answeredEntries = Object.entries(answers)
    .map(([key, value]) => [key, String(value ?? "").trim()])
    .filter(([, value]) => Boolean(value));

  let enhanced = "";

  if (mode === "quick") {
    const core = repromptForAI(original);
    if (!answeredEntries.length) {
      enhanced = core;
    } else {
      const additions = answeredEntries.map(([k, v]) => {
        const tag = { scope: "#ctx", goal: "#do", constraints: "#must", output: "#out" }[k] ?? "#ctx";
        return `${tag} ${v}`;
      });
      enhanced = `${core}\n${additions.join("\n")}`;
    }
  } else if (mode === "smart") {
    const cleanedCore = original.replace(/\s+/g, " ").trim();
    const lines = [];
    lines.push(fr ? `Objectif : ${cleanedCore}` : `Objective: ${cleanedCore}`);

    const map = Object.fromEntries(answeredEntries);
    if (map.scope) lines.push(fr ? `Périmètre : ${map.scope}` : `Scope: ${map.scope}`);
    if (map.goal) lines.push(fr ? `Résultat attendu : ${map.goal}` : `Expected outcome: ${map.goal}`);
    if (map.constraints) lines.push(fr ? `Contraintes : ${map.constraints}` : `Constraints: ${map.constraints}`);
    if (map.output) lines.push(fr ? `Validation & sortie : ${map.output}` : `Verification & output: ${map.output}`);

    if (!map.output) {
      lines.push(fr
        ? "Sortie : reste concis, cite les fichiers modifiés et indique toute limite rencontrée."
        : "Output: stay concise, list touched files, and note any blockers.");
    }

    enhanced = lines.join("\n");
  } else {
    // Expert mode: comprehensive, target-agent aware engineering specification.
    const map = Object.fromEntries(answeredEntries);
    const sections = [];
    sections.push(fr
      ? `[Agent cible : ${provider.name}${provider.defaultModel ? ` · ${provider.defaultModel}` : ""}]`
      : `[Target agent: ${provider.name}${provider.defaultModel ? ` · ${provider.defaultModel}` : ""}]`);
    sections.push("");
    sections.push(fr ? "## Objectif" : "## Objective");
    sections.push(original);
    if (map.goal) sections.push(fr ? `Critère de succès : ${map.goal}` : `Success criteria: ${map.goal}`);

    sections.push("");
    sections.push(fr ? "## Périmètre & Contexte" : "## Scope & Context");
    sections.push(map.scope || (fr
      ? "Inspecte d'abord les fichiers existants concernés avant toute modification."
      : "Inspect the relevant existing files before making changes."));

    sections.push("");
    sections.push(fr ? "## Contraintes" : "## Constraints");
    sections.push(map.constraints
      ? `- ${map.constraints}`
      : (fr
        ? "- Modifications ciblées, sans casser les comportements existants.\n- Pas de fausses données ni de dépendances inutiles."
        : "- Keep changes targeted without breaking existing behavior.\n- Avoid unnecessary dependencies or fabricated placeholders."));

    sections.push("");
    sections.push(fr ? "## Vérification & Livrable" : "## Verification & Deliverable");
    sections.push(map.output || (fr
      ? "- Vérifie la compilation et les tests pertinents.\n- Résume les changements, les vérifications effectuées et les éventuels points ouverts."
      : "- Run relevant build and tests.\n- Summarize changes, verification results, and any open issues."));

    enhanced = sections.join("\n");
  }

  const afterTokens = estimateTokens(enhanced);
  const tokenDelta = afterTokens - beforeTokens;
  const savedPct = beforeTokens ? Math.round(((beforeTokens - afterTokens) / beforeTokens) * 100) : 0;

  return {
    text: enhanced,
    beforeTokens,
    afterTokens,
    tokenDelta,
    savedPct,
    mode,
    targetAgent: provider.id,
    appliedAnswers: answeredEntries.map(([id, value]) => ({ id, value })),
  };
}

/**
 * Computes a clean line-level LCS diff between original and optimized prompts.
 */
export function computePromptDiff(beforeText, afterText) {
  const a = String(beforeText ?? "").split(/\r?\n/);
  const b = String(afterText ?? "").split(/\r?\n/);
  const m = a.length;
  const n = b.length;

  const dp = Array.from({ length: m + 1 }, () => new Uint16Array(n + 1));
  for (let i = m - 1; i >= 0; i--) {
    for (let j = n - 1; j >= 0; j--) {
      dp[i][j] = a[i] === b[j] ? dp[i + 1][j + 1] + 1 : Math.max(dp[i + 1][j], dp[i][j + 1]);
    }
  }

  const lines = [];
  let i = 0;
  let j = 0;
  while (i < m && j < n) {
    if (a[i] === b[j]) {
      lines.push({ type: "equal", text: a[i] });
      i++;
      j++;
    } else if (dp[i + 1][j] >= dp[i][j + 1]) {
      lines.push({ type: "removed", text: a[i] });
      i++;
    } else {
      lines.push({ type: "added", text: b[j] });
      j++;
    }
  }
  while (i < m) lines.push({ type: "removed", text: a[i++] });
  while (j < n) lines.push({ type: "added", text: b[j++] });

  const nonEmpty = lines.filter((l) => l.text.length > 0 || lines.length <= 2);
  return {
    lines: nonEmpty,
    addedLines: nonEmpty.filter((l) => l.type === "added").length,
    removedLines: nonEmpty.filter((l) => l.type === "removed").length,
    unchangedLines: nonEmpty.filter((l) => l.type === "equal").length,
  };
}
