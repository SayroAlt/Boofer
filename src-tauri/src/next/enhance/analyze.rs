//! Reads a prompt the way a careful colleague would: what is asked, in which language and
//! tone, what is missing to do it without guessing, what contradicts itself, what is risky.
//! Local and instant: no model is involved. Questions only come from a detected gap, so a
//! clear request gets none.

use super::lexicon::*;
use crate::next::types::*;
use crate::next::util::clip;

/// What the rewrite needs besides the analysis.
#[derive(Clone, Debug, Default)]
pub struct Findings {
    pub symptom: bool,
    pub expected: bool,
    pub location: bool,
    pub content_words: usize,
}

pub fn detect_language(text: &str) -> Language {
    let words = words_of(&text.to_lowercase());
    let score = |list: &[&str]| words.iter().filter(|w| list.contains(&w.as_str())).count();
    let scores = [
        (Language::Fr, score(STOP_FR) + slang_hits(text, SLANG_FR)),
        (Language::En, score(STOP_EN) + slang_hits(text, SLANG_EN)),
        (Language::Es, score(STOP_ES)),
        (Language::De, score(STOP_DE)),
        (Language::It, score(STOP_IT)),
        (Language::Pt, score(STOP_PT)),
    ];
    let best = scores.iter().max_by_key(|(_, s)| *s).copied().unwrap_or((Language::Other, 0));
    if best.1 == 0 {
        // "fix login bug": no grammar word at all. Accents still tell French apart.
        if text.chars().any(|c| "éèêàùçôîœ".contains(c)) {
            Language::Fr
        } else if text.is_ascii() && !words.is_empty() {
            Language::En
        } else {
            Language::Other
        }
    } else {
        best.0
    }
}

fn slang_hits(text: &str, list: &[(&str, &str)]) -> usize {
    let lower = text.to_lowercase();
    list.iter().filter(|(s, _)| has_phrase(&lower, s)).count()
}

pub fn detect_register(text: &str, lang: Language) -> Register {
    let lower = text.to_lowercase();
    let heavy = ["mdr", "ptdr", "wesh", "jsp", "lol", "idk", "osef", "tkt", "wtf"].iter().any(|w| has_phrase(&lower, w));
    let slang = slang_hits(text, SLANG_FR) + slang_hits(text, SLANG_EN);
    if heavy || slang >= 2 {
        return Register::Slang;
    }
    let formal = ["vous", "pourriez", "veuillez", "je souhaiterais", "merci de bien vouloir", "could you please", "would you", "kindly", "i would like", "dear"]
        .iter()
        .any(|w| has_phrase(&lower, w));
    if formal {
        return Register::Formal;
    }
    let words = words_of(&lower);
    let stops = words.iter().filter(|w| is_stopword(w, lang)).count();
    if words.len() <= 14 && (stops == 0 || lower.contains("->") || lower.matches(';').count() >= 2) {
        return Register::Telegraphic;
    }
    if slang == 1 {
        Register::Casual
    } else if stops * 5 < words.len() && words.len() > 4 {
        Register::Telegraphic
    } else {
        Register::Casual
    }
}

pub fn detect_task(lower: &str) -> TaskKind {
    let mut best = (TaskKind::Other, 0usize);
    for (task, words) in TASK_WORDS {
        let score = words.iter().filter(|w| has_phrase(lower, w)).count();
        if score > best.1 {
            best = (*task, score);
        }
    }
    best.0
}

/// Words, names, numbers and code the rewrite must keep, in order of appearance.
pub fn key_terms(text: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    let mut push = |t: &str| {
        let t = t.trim().trim_matches(|c: char| ",;:!?()[]{}".contains(c)).trim_end_matches('.');
        if t.chars().count() >= 2 && !terms.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            terms.push(t.to_string());
        }
    };
    // Code: inline spans whole, blocks by their first line.
    let mut rest = text;
    while let Some(start) = rest.find("```") {
        let after = &rest[start + 3..];
        let Some(end) = after.find("```") else { break };
        let block = &after[..end];
        let body = block.split_once('\n').map_or(block, |(_, b)| b);
        if let Some(first) = body.lines().map(str::trim).find(|l| !l.is_empty()) {
            push(first);
        }
        rest = &after[end + 3..];
    }
    let without_blocks = strip_code_blocks(text);
    let mut in_code = false;
    let mut current = String::new();
    for c in without_blocks.chars() {
        if c == '`' {
            if in_code && !current.is_empty() {
                push(&format!("`{current}`"));
            }
            in_code = !in_code;
            current.clear();
        } else if in_code {
            current.push(c);
        }
    }
    // Quoted text.
    for (open, close) in [('"', '"'), ('«', '»'), ('“', '”')] {
        let mut start = None;
        for (i, c) in without_blocks.char_indices() {
            if start.is_none() && c == open {
                start = Some(i + c.len_utf8());
            } else if let Some(s) = start {
                if c == close {
                    let quoted = without_blocks[s..i].trim();
                    if quoted.chars().count() <= 80 {
                        push(quoted);
                    }
                    start = None;
                }
            }
        }
    }
    let lower = without_blocks.to_lowercase();
    for raw in without_blocks.split(|c: char| c.is_whitespace() || ",;()[]{}<>\"«»“”`".contains(c)) {
        let token = raw.trim_matches(|c: char| ".:!?'’".contains(c));
        if token.is_empty() {
            continue;
        }
        let is_url = token.starts_with("http://") || token.starts_with("https://");
        let is_path = looks_like_file(token)
            || (token.starts_with('/') && token.len() > 1 && token[1..].chars().all(|c| c.is_alphanumeric() || "/-_".contains(c)));
        let is_ident = looks_like_identifier(token);
        let is_number = token.chars().any(|c| c.is_ascii_digit()) && token.chars().count() >= 2 && !token.contains("'");
        if is_url || is_path || is_ident || is_number {
            push(token);
        }
    }
    // Technical words and proper nouns.
    for word in TECH_WORDS {
        if has_phrase(&lower, word) {
            push(word);
        }
    }
    for proper in proper_nouns(&without_blocks) {
        push(&proper);
    }
    terms.truncate(24);
    terms
}

fn looks_like_file(token: &str) -> bool {
    let Some((stem, ext)) = token.rsplit_once('.') else { return false };
    !stem.is_empty()
        && (1..=6).contains(&ext.len())
        && ext.chars().all(|c| c.is_ascii_alphanumeric())
        && ext.chars().any(|c| c.is_ascii_alphabetic())
        && stem.chars().all(|c| c.is_alphanumeric() || "_-./\\".contains(c))
        && !["etc", "ex", "eg", "ie"].contains(&ext.to_lowercase().as_str())
}

fn looks_like_identifier(token: &str) -> bool {
    let ascii = token.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ascii || token.len() < 3 {
        return false;
    }
    let snake = token.contains('_') && token.chars().any(|c| c.is_ascii_alphabetic());
    let inner_upper = token.chars().skip(1).any(|c| c.is_ascii_uppercase()) && token.chars().any(|c| c.is_ascii_lowercase());
    snake || inner_upper || token.ends_with("()")
}

/// Capitalised words that do not start a sentence: product and project names.
fn proper_nouns(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut sentence_start = true;
    for raw in text.split_whitespace() {
        let word = raw.trim_matches(|c: char| !c.is_alphanumeric());
        let first_upper = word.chars().next().is_some_and(|c| c.is_uppercase());
        if !sentence_start && first_upper && word.chars().count() >= 3 && !word.chars().all(|c| c.is_uppercase() || !c.is_alphabetic()) {
            out.push(word.to_string());
        } else if !sentence_start && word.chars().count() >= 2 && word.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) && word.chars().any(|c| c.is_ascii_alphabetic()) {
            out.push(word.to_string()); // API, CSV, iOS-like acronyms
        }
        sentence_start = raw.ends_with(['.', '!', '?', ':']) || raw.ends_with('\n');
    }
    out
}

fn tr(lang: Language, fr: &str, en: &str) -> String {
    if lang == Language::Fr { fr.into() } else { en.into() }
}

struct Draft {
    issues: Vec<EnhanceIssue>,
    questions: Vec<(EnhanceQuestion, Severity, &'static [&'static str])>,
}

impl Draft {
    fn issue(&mut self, id: &str, kind: IssueKind, severity: Severity, message: String, excerpt: Option<String>) {
        if !self.issues.iter().any(|i| i.id == id) {
            self.issues.push(EnhanceIssue { id: id.into(), kind, severity, message, excerpt });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn question(&mut self, id: &str, text: String, why: String, options: Vec<String>, blocking: bool, default: Option<String>, severity: Severity, resolves: &'static [&'static str]) {
        if !self.questions.iter().any(|(q, _, _)| q.id == id) {
            let kind = if options.is_empty() { QuestionKind::Text } else { QuestionKind::Choice };
            self.questions.push((EnhanceQuestion { id: id.into(), text, why, kind, options, blocking, default_answer: default }, severity, resolves));
        }
    }
}

pub fn analyze(request: &EnhanceRequest) -> (EnhanceAnalysis, Findings) {
    let text = request.text.trim();
    let lang = detect_language(text);
    let register = detect_register(text, lang);
    let prose = strip_code_blocks(text);
    let lower = prose.to_lowercase();
    let task = detect_task(&lower);
    let mut terms = key_terms(text);
    let files = request.context.as_ref().map(|c| c.files.clone()).unwrap_or_default();
    let project = request.context.as_ref().and_then(|c| c.project.clone());
    let answered = |id: &str| request.answers.iter().any(|a| a.question_id == id && !a.answer.trim().is_empty());
    let expert = request.mode == EnhanceMode::Expert;

    let words = words_of(&lower);
    let content: Vec<&String> =
        words.iter().filter(|w| !is_stopword(w, lang) && !DEICTIC.contains(&w.as_str()) && !FILLER_WORDS.contains(&w.as_str())).collect();
    let specific_terms = terms.iter().filter(|t| !TECH_WORDS.contains(&t.to_lowercase().as_str())).count();
    let findings = Findings {
        symptom: SYMPTOM_HINTS.iter().any(|h| has_phrase(&lower, h)) || terms.iter().any(|t| t.contains("Error") || t.starts_with('`')) || text.contains("```"),
        expected: EXPECTED_HINTS.iter().any(|h| has_phrase(&lower, h)),
        location: specific_terms > 0 || !files.is_empty(),
        content_words: content.len(),
    };
    let mut d = Draft { issues: Vec::new(), questions: Vec::new() };

    // Nothing to work on: "fix it", "fais ça".
    if content.len() < 2 && specific_terms == 0 && !text.contains("```") {
        d.issue("iss_no_subject", IssueKind::Ambiguity, Severity::Blocking,
            tr(lang, "La demande ne dit pas sur quoi travailler.", "The request does not say what to work on."), Some(clip(text, 60)));
        d.question("q_subject", tr(lang, "Sur quoi exactement dois-je travailler ?", "What exactly should be worked on?"),
            tr(lang, "Sans sujet, l'IA devra deviner.", "Without a subject the AI has to guess."), vec![], true, None, Severity::Blocking, &["iss_no_subject"]);
    } else if DEICTIC_START.iter().any(|p| lower.starts_with(p)) && words.len() < 12 && specific_terms == 0 {
        d.issue("iss_unclear_reference", IssueKind::Ambiguity, Severity::Warning,
            tr(lang, "« ça » / « ce truc » ne désigne rien de précis pour l'IA.", "\"it\" / \"this\" points to nothing the AI can see."),
            DEICTIC_START.iter().find(|p| lower.starts_with(*p)).map(|p| p.trim().to_string()));
        d.question("q_reference", tr(lang, "À quoi fais-tu référence (fichier, fonction, écran) ?", "What does \"it\" refer to (file, function, screen)?"),
            tr(lang, "L'IA ne voit pas ce que tu as sous les yeux.", "The AI cannot see what you are looking at."), vec![], false,
            None, Severity::Warning, &["iss_unclear_reference"]);
    }

    // Debugging without a symptom.
    if task == TaskKind::Debug && !findings.symptom {
        let excerpt = VAGUE_FAILURE.iter().find(|p| has_phrase(&lower, p)).map(|p| p.to_string());
        d.issue("iss_missing_symptom", IssueKind::MissingInfo, Severity::Blocking,
            tr(lang, "Le symptôme n'est pas décrit : message d'erreur, page blanche, mauvais résultat ?", "The symptom is not described: error message, blank page, wrong result?"), excerpt);
        d.question("q_symptom", tr(lang, "Que se passe-t-il exactement ? (message d'erreur, comportement observé)", "What happens exactly? (error message, observed behaviour)"),
            tr(lang, "Sans symptôme, l'agent devra deviner la cause.", "Without a symptom the agent has to guess the cause."), vec![], true, None, Severity::Blocking, &["iss_missing_symptom"]);
    }
    if task == TaskKind::Debug && findings.symptom && !findings.expected && expert {
        d.issue("iss_missing_expected", IssueKind::MissingInfo, Severity::Info,
            tr(lang, "Le comportement attendu n'est pas précisé.", "The expected behaviour is not stated."), None);
        d.question("q_expected", tr(lang, "Que devrait-il se passer à la place ?", "What should happen instead?"),
            tr(lang, "Ça permet de vérifier le correctif.", "It lets the fix be checked."), vec![], false, None, Severity::Info, &["iss_missing_expected"]);
    }
    // Platform: only when the request names one vaguely.
    if task == TaskKind::Debug && has_phrase(&lower, "mobile") && !PLATFORMS.iter().any(|p| has_phrase(&lower, p)) {
        d.question("q_platform", tr(lang, "Sur quelle plateforme ?", "On which platform?"),
            tr(lang, "Le correctif peut dépendre du navigateur.", "The fix may depend on the browser."),
            vec![tr(lang, "iOS Safari", "iOS Safari"), tr(lang, "Android Chrome", "Android Chrome"), tr(lang, "Les deux", "Both"), tr(lang, "Je ne sais pas", "I don't know")],
            false, Some(tr(lang, "Je ne sais pas", "I don't know")), Severity::Warning, &[]);
    }

    // Where in the project.
    if matches!(task, TaskKind::Debug | TaskKind::Refactor | TaskKind::Review) && !findings.location && content.len() >= 2 {
        d.issue("iss_missing_location", IssueKind::MissingInfo, Severity::Warning,
            tr(lang, "Aucun fichier, composant ou fonction n'est cité.", "No file, component or function is named."), None);
        d.question("q_location", tr(lang, "Dans quel fichier ou composant ?", "In which file or component?"),
            tr(lang, "L'agent gagnera du temps (et des tokens) à ne pas chercher.", "The agent saves time (and tokens) by not searching."), vec![], false,
            Some(tr(lang, "Cherche-le dans le projet", "Find it in the project")), Severity::Warning, &["iss_missing_location"]);
    }

    // Vague goals: "améliore", "optimise" without a measure.
    let has_measure = terms.iter().any(|t| t.chars().any(|c| c.is_ascii_digit())) || MEASURE_HINTS.iter().any(|h| has_phrase(&lower, h));
    if let Some(word) = VAGUE_GOALS.iter().find(|w| has_phrase(&lower, w)) {
        if !has_measure {
            d.issue("iss_vague_goal", IssueKind::Vague, Severity::Warning,
                tr(lang, &format!("« {word} » sans critère : mieux selon quoi ?"), &format!("\"{word}\" without a criterion: better by what measure?")), Some(word.to_string()));
            d.question("q_criteria", tr(lang, "Comment saura-t-on que c'est réussi ?", "How will we know it worked?"),
                tr(lang, "Un critère mesurable évite un résultat à côté.", "A measurable criterion avoids an off-target result."), vec![], false,
                Some(tr(lang, "Explique tes choix et leurs compromis", "Explain your choices and their trade-offs")), Severity::Warning, &["iss_vague_goal"]);
        }
    }

    // Too broad for one prompt.
    let broad = BROAD_SCOPE.iter().find(|w| has_phrase(&lower, w));
    if let Some(word) = broad.filter(|_| words.len() < 45) {
        d.issue("iss_too_broad", IssueKind::TooBroad, Severity::Warning,
            tr(lang, "Le périmètre est très large pour une seule demande.", "The scope is very wide for a single request."), Some(word.to_string()));
        d.question("q_scope", tr(lang, "Par quelle partie commencer, ou faut-il d'abord un plan ?", "Which part first, or should it start with a plan?"),
            tr(lang, "Une demande trop large donne un résultat superficiel.", "A request this wide gives a shallow result."), vec![], expert,
            Some(tr(lang, "Propose d'abord un plan découpé en étapes", "Propose a step-by-step plan first")), Severity::Warning, &["iss_too_broad"]);
    }
    // A new piece of software with no technology named.
    let creates = CREATE_WORDS.iter().any(|w| has_phrase(&lower, w));
    if expert && task == TaskKind::Code && creates && !TECH_WORDS.iter().any(|w| has_phrase(&lower, w)) && project.is_none() {
        d.question("q_stack", tr(lang, "Avec quelle technologie ?", "With which technology?"),
            tr(lang, "Sinon l'IA en choisira une à ta place.", "Otherwise the AI picks one for you."), vec![], false,
            Some(tr(lang, "Celle déjà utilisée par le projet", "The one the project already uses")), Severity::Info, &[]);
    }
    // Writing without audience or length.
    if expert && task == TaskKind::Write && !FORMAT_HINTS.iter().any(|w| has_phrase(&lower, w)) {
        d.issue("iss_missing_format", IssueKind::MissingInfo, Severity::Info,
            tr(lang, "Ni le public, ni la longueur, ni le ton ne sont précisés.", "Audience, length and tone are not stated."), None);
        d.question("q_format", tr(lang, "Pour qui, quelle longueur, quel ton ?", "For whom, how long, which tone?"),
            tr(lang, "Le même texte change beaucoup selon le lecteur.", "The same text changes a lot with the reader."), vec![], false,
            None, Severity::Info, &["iss_missing_format"]);
    }

    // Contradictions.
    for (id, a, b, fr, en) in CONFLICTS {
        let left = a.iter().find(|w| has_phrase(&lower, w));
        let right = b.iter().find(|w| has_phrase(&lower, w));
        if let (Some(l), Some(r)) = (left, right) {
            if !answered("q_priority") {
                d.issue(id, IssueKind::Conflict, Severity::Blocking, tr(lang, fr, en), Some(format!("{l} / {r}")));
                d.question("q_priority", tr(lang, &format!("« {l} » ou « {r} » : lequel prime ?"), &format!("\"{l}\" or \"{r}\": which one wins?")),
                    tr(lang, "Les deux exigences s'excluent.", "The two requirements exclude each other."),
                    vec![l.to_string(), r.to_string()], true, None, Severity::Blocking, &["iss_conflict_brevity", "iss_conflict_dependencies", "iss_conflict_delete_keep", "iss_conflict_change"]);
            }
            break;
        }
    }
    // Guarantees nobody can give.
    if let Some(word) = ABSOLUTES.iter().find(|w| has_phrase(&lower, w)) {
        d.issue("iss_absolute", IssueKind::Unfeasible, Severity::Warning,
            tr(lang, "Une garantie absolue ne peut pas être tenue : demande plutôt des tests ou des critères vérifiables.",
               "An absolute guarantee cannot be kept: ask for tests or checkable criteria instead."), Some(word.to_string()));
    }
    // Destructive actions.
    if let Some(word) = DESTRUCTIVE.iter().find(|w| has_phrase(&lower, w)) {
        let unsafe_context = PRODUCTION.iter().any(|w| has_phrase(&lower, w)) || NO_BACKUP.iter().any(|w| has_phrase(&lower, w));
        if unsafe_context && !answered("q_backup") {
            d.issue("iss_destructive_unsafe", IssueKind::Risky, Severity::Blocking,
                tr(lang, "Action destructrice sur des données réelles sans sauvegarde mentionnée.", "Destructive action on real data with no backup mentioned."), Some(word.to_string()));
            d.question("q_backup", tr(lang, "Une sauvegarde existe-t-elle, et sur quel périmètre exact agir ?", "Is there a backup, and what exact scope should be affected?"),
                tr(lang, "Une erreur ici serait irréversible.", "A mistake here cannot be undone."), vec![], true, None, Severity::Blocking, &["iss_destructive_unsafe"]);
        } else {
            d.issue("iss_destructive", IssueKind::Risky, Severity::Warning,
                tr(lang, "Action destructrice : l'agent devra confirmer avant d'agir.", "Destructive action: the agent should confirm before acting."), Some(word.to_string()));
        }
    }

    // Answers close the gaps they were asked for.
    let answered_ids: Vec<&str> = d.questions.iter().filter(|(q, _, _)| answered(&q.id)).flat_map(|(_, _, r)| r.iter().copied()).collect();
    d.issues.retain(|i| !answered_ids.contains(&i.id.as_str()));
    for a in &request.answers {
        for t in key_terms(&a.answer) {
            if !terms.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                terms.push(t);
            }
        }
    }

    // Questions kept for this mode: blocking first, at most 3 (smart) or 6 (expert).
    let max = match request.mode {
        EnhanceMode::Quick => 0,
        EnhanceMode::Smart => 3,
        EnhanceMode::Expert => 6,
    };
    let mut questions: Vec<(EnhanceQuestion, Severity)> = d
        .questions
        .into_iter()
        .filter(|(q, _, _)| !answered(&q.id))
        .filter(|(_, s, _)| expert || *s != Severity::Info)
        .map(|(q, s, _)| (q, s))
        .collect();
    questions.sort_by_key(|(q, s)| (!q.blocking, match s { Severity::Blocking => 0, Severity::Warning => 1, Severity::Info => 2 }));
    let questions: Vec<EnhanceQuestion> = questions.into_iter().take(max).map(|(q, _)| q).collect();

    // Scores.
    let warn = |kinds: &[IssueKind]| d.issues.iter().filter(|i| kinds.contains(&i.kind)).map(|i| match i.severity {
        Severity::Blocking => 35i32, Severity::Warning => 15, Severity::Info => 5 }).sum::<i32>();
    let precision = 70 + (specific_terms.min(4) as i32) * 6 + if words.len() > 15 { 8 } else { 0 }
        - warn(&[IssueKind::Ambiguity, IssueKind::Vague, IssueKind::MissingInfo]);
    let answers_bonus = request.answers.iter().filter(|a| !a.answer.trim().is_empty()).count() as i32 * 10;
    let context = 25
        + if findings.location { 15 } else { 0 }
        + if project.is_some() { 15 } else { 0 }
        + if findings.symptom { 10 } else { 0 }
        + if findings.expected { 10 } else { 0 }
        + if TECH_WORDS.iter().any(|w| has_phrase(&lower, w)) { 10 } else { 0 }
        + if words.len() > 25 { 10 } else { 0 }
        + answers_bonus;
    let feasibility = 100 - warn(&[IssueKind::Conflict, IssueKind::Unfeasible, IssueKind::TooBroad, IssueKind::Risky]);
    let clamp = |v: i32| v.clamp(5, 100) as u8;
    let (precision, context, feasibility) = (clamp(precision), clamp(context), clamp(feasibility));
    let overall = ((precision as f32 * 0.4) + (context as f32 * 0.3) + (feasibility as f32 * 0.3)).round() as u8;

    let challenge_issue = d.issues.iter().find(|i| i.severity == Severity::Blocking && matches!(i.kind, IssueKind::Conflict | IssueKind::Unfeasible | IssueKind::Risky));
    let challenge = challenge_issue.map(|i| match i.kind {
        IssueKind::Risky => tr(lang,
            &format!("{} Proposition : fais d'abord une sauvegarde, puis limite l'action à un périmètre précis et demande une confirmation avant de l'exécuter.", i.message),
            &format!("{} Suggestion: back up first, limit the action to an exact scope, and ask for confirmation before running it.", i.message)),
        _ => tr(lang,
            &format!("{} Proposition : garde une seule des deux exigences, ou dis laquelle l'emporte en cas de doute.", i.message),
            &format!("{} Suggestion: keep only one of the two requirements, or say which one wins when they clash.", i.message)),
    });
    let blocking_open = questions.iter().any(|q| q.blocking);
    let verdict = if challenge.is_some() {
        Verdict::Challenge
    } else if blocking_open && request.mode != EnhanceMode::Quick {
        Verdict::NeedsAnswers
    } else if overall < 75 || d.issues.iter().any(|i| i.severity != Severity::Info) {
        Verdict::Improvable
    } else {
        Verdict::Ready
    };

    let analysis = EnhanceAnalysis {
        language: lang,
        register,
        task,
        summary: summary(lang, task, text),
        scores: Scores { precision, context, feasibility, overall },
        issues: d.issues,
        questions,
        verdict,
        challenge,
        key_terms: terms,
    };
    (analysis, findings)
}

fn summary(lang: Language, task: TaskKind, text: &str) -> String {
    let label = match (lang == Language::Fr, task) {
        (true, TaskKind::Code) => "Développer",
        (true, TaskKind::Debug) => "Corriger",
        (true, TaskKind::Refactor) => "Remanier",
        (true, TaskKind::Review) => "Relire",
        (true, TaskKind::Explain) => "Expliquer",
        (true, TaskKind::Write) => "Rédiger",
        (true, TaskKind::Translate) => "Traduire",
        (true, TaskKind::Research) => "Rechercher",
        (true, TaskKind::Data) => "Analyser des données",
        (true, TaskKind::Design) => "Concevoir",
        (true, TaskKind::Plan) => "Planifier",
        (true, TaskKind::Other) => "Demande",
        (false, TaskKind::Code) => "Build",
        (false, TaskKind::Debug) => "Fix",
        (false, TaskKind::Refactor) => "Refactor",
        (false, TaskKind::Review) => "Review",
        (false, TaskKind::Explain) => "Explain",
        (false, TaskKind::Write) => "Write",
        (false, TaskKind::Translate) => "Translate",
        (false, TaskKind::Research) => "Research",
        (false, TaskKind::Data) => "Analyse data",
        (false, TaskKind::Design) => "Design",
        (false, TaskKind::Plan) => "Plan",
        (false, TaskKind::Other) => "Request",
    };
    let first = strip_code_blocks(text).split(['\n', '.', '!', '?']).map(str::trim).find(|s| !s.is_empty()).unwrap_or("").to_string();
    format!("{label} : {}", clip(&super::rebuild::normalize(&first, lang), 120)).replace(" : ", if lang == Language::Fr { " : " } else { ": " })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn req(text: &str, mode: EnhanceMode) -> EnhanceRequest {
        EnhanceRequest {
            text: text.into(),
            mode,
            target: EnhanceTarget { family: TargetFamily::Claude, model: None, connector_id: None },
            answers: vec![],
            provider: "local".into(),
            context: None,
        }
    }

    fn ids(a: &EnhanceAnalysis) -> Vec<&str> {
        a.issues.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn detects_languages_including_casual_ones() {
        assert_eq!(detect_language("fix le bug du login stp ça marche pas sur mobile"), Language::Fr);
        assert_eq!(detect_language("can you please refactor the parser so it is faster"), Language::En);
        assert_eq!(detect_language("necesito que el botón de pago funcione con la tarjeta"), Language::Es);
        assert_eq!(detect_language("bitte schreibe eine Funktion, die das Datum und die Zeit formatiert"), Language::De);
        assert_eq!(detect_language("fix login bug"), Language::En);
        assert_eq!(detect_language("répare pet.rs"), Language::Fr);
    }

    #[test]
    fn detects_register() {
        assert_eq!(detect_register("wesh jsp pk ça crash mdr", Language::Fr), Register::Slang);
        assert_eq!(detect_register("Pourriez-vous rédiger une note de synthèse pour le comité ?", Language::Fr), Register::Formal);
        assert_eq!(detect_register("parser.rs -> handle utf8; tests; no unwrap", Language::En), Register::Telegraphic);
    }

    #[test]
    fn the_contract_example_asks_only_what_is_missing() {
        let mut r = req("fix le bug du login stp ça marche pas sur mobile", EnhanceMode::Smart);
        r.context = Some(EnhanceContext { project: Some("Boofer".into()), files: vec![] });
        let (a, _) = analyze(&r);
        assert_eq!((a.language, a.task, a.verdict), (Language::Fr, TaskKind::Debug, Verdict::NeedsAnswers));
        assert!(ids(&a).contains(&"iss_missing_symptom"));
        assert!(ids(&a).contains(&"iss_missing_location"));
        assert_eq!(a.questions[0].id, "q_symptom");
        assert!(a.questions[0].blocking);
        assert!(a.questions.iter().any(|q| q.id == "q_platform" && !q.blocking && q.default_answer.is_some()));
        assert!(a.questions.len() <= 3);
        assert!(a.key_terms.contains(&"login".to_string()) && a.key_terms.contains(&"mobile".to_string()));
    }

    #[test]
    fn a_clear_request_gets_no_questions() {
        let text = "In src/parser.rs, `parse_date` panics on \"2026-02-30\" with `ParseError::OutOfRange`. It should return Err instead. Add a unit test.";
        let (a, _) = analyze(&req(text, EnhanceMode::Expert));
        assert!(a.questions.iter().all(|q| !q.blocking), "{:?}", a.questions);
        assert!(matches!(a.verdict, Verdict::Ready | Verdict::Improvable));
        assert!(a.scores.precision >= 80, "{:?}", a.scores);
        for term in ["src/parser.rs", "`parse_date`", "2026-02-30", "`ParseError::OutOfRange`"] {
            assert!(a.key_terms.contains(&term.to_string()), "{term} in {:?}", a.key_terms);
        }
    }

    #[test]
    fn quick_mode_never_asks() {
        let (a, _) = analyze(&req("fix it", EnhanceMode::Quick));
        assert!(a.questions.is_empty());
        assert_ne!(a.verdict, Verdict::NeedsAnswers);
        let (a, _) = analyze(&req("fix it", EnhanceMode::Smart));
        assert_eq!(a.verdict, Verdict::NeedsAnswers);
    }

    #[test]
    fn challenges_contradictions_and_unsafe_destruction() {
        let (a, _) = analyze(&req("Write a short but exhaustive summary of the report", EnhanceMode::Smart));
        assert_eq!(a.verdict, Verdict::Challenge);
        assert!(a.challenge.unwrap().contains("Suggestion"));
        let (a, _) = analyze(&req("supprime toutes les tables de la base en prod, pas besoin de backup", EnhanceMode::Smart));
        assert_eq!(a.verdict, Verdict::Challenge);
        assert!(ids(&a).contains(&"iss_destructive_unsafe"));
        // Answering the question resolves the challenge.
        let mut r = req("Write a short but exhaustive summary of the report", EnhanceMode::Smart);
        r.answers.push(QuestionAnswer { question_id: "q_priority".into(), answer: "short".into() });
        assert_ne!(analyze(&r).0.verdict, Verdict::Challenge);
    }

    #[test]
    fn vague_goals_and_broad_scopes_are_flagged_without_blocking() {
        let (a, _) = analyze(&req("améliore les performances de l'app", EnhanceMode::Smart));
        assert!(ids(&a).contains(&"iss_vague_goal"));
        assert!(a.questions.iter().all(|q| !q.blocking));
        let (a, _) = analyze(&req("améliore le temps de démarrage sous 200 ms", EnhanceMode::Smart));
        assert!(!ids(&a).contains(&"iss_vague_goal"));
        let (a, _) = analyze(&req("build me a full app like Airbnb", EnhanceMode::Expert));
        assert!(ids(&a).contains(&"iss_too_broad"));
        assert!(a.questions.iter().any(|q| q.id == "q_scope" && q.blocking));
    }

    #[test]
    fn answers_close_the_gaps() {
        let mut r = req("fix le bug du login stp ça marche pas sur mobile", EnhanceMode::Smart);
        r.answers.push(QuestionAnswer { question_id: "q_symptom".into(), answer: "Après l'OAuth, retour sur /login en boucle".into() });
        let (a, _) = analyze(&r);
        assert!(!ids(&a).contains(&"iss_missing_symptom"));
        assert_ne!(a.verdict, Verdict::NeedsAnswers);
        assert!(a.key_terms.iter().any(|t| t == "/login" || t == "OAuth"), "{:?}", a.key_terms);
    }
}
