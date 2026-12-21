//! The local rewrite: the request said cleanly, sorted into task / context / constraints /
//! expected output, with the user's answers, in the format the target model reads best.
//! It never adds a requirement: only words of the request and of the answers end up in it
//! (plus, in expert mode, assumptions marked as such).

use super::lexicon::*;
use crate::next::types::*;

/// Removes politeness and fillers, spells out familiar words, drops "can you…" wrappers.
/// Code (between backticks) is left exactly as it is.
pub fn normalize(text: &str, lang: Language) -> String {
    let (mut s, kept) = protect_code(text);
    if lang == Language::Fr {
        s = french_failure(&s);
        s = drop_filler_genre(&s);
    }
    for (phrase, by) in SLANG_FR.iter().chain(SLANG_EN.iter()) {
        // Single letters only mean "you" in English.
        if phrase.len() <= 2 && lang != Language::En {
            continue;
        }
        s = replace_phrase(&s, phrase, by);
    }
    s = strip_greeting(&s);
    let mut unwrapped = false;
    for wrapper in WRAPPERS {
        let (next, removed) = replace_at_clause_start(&s, wrapper);
        s = next;
        unwrapped |= removed;
    }
    let mut s = tidy(&s);
    if lang == Language::Fr {
        s = french_clause_start(&s, unwrapped);
    }
    restore_code(&capitalize(&s), &kept)
}

/// "le login ça marche pas" → "le login qui ne fonctionne pas"; at the start: "ne fonctionne pas".
fn french_failure(text: &str) -> String {
    let mut s = text.to_string();
    for phrase in ["ça marche pas", "ca marche pas", "ça marche plus", "marche pas", "marche plus"] {
        for _ in 0..10 {
            let lower = s.to_lowercase();
            if lower.len() != s.len() {
                return s;
            }
            let Some(at) = find_phrase(&lower, phrase) else { break };
            let before = lower[..at].trim_end();
            let after_word = before.chars().next_back().is_some_and(char::is_alphanumeric);
            let negation = if phrase.ends_with("plus") { "ne fonctionne plus" } else { "ne fonctionne pas" };
            let by = if after_word { format!("qui {negation}") } else { negation.to_string() };
            s.replace_range(at..at + phrase.len(), &by);
        }
    }
    // "faut pas" → "il ne faut pas" (and "il faut pas" too), never touching "il ne faut pas".
    let mut from = 0;
    for _ in 0..10 {
        let lower = s.to_lowercase();
        if lower.len() != s.len() || from >= lower.len() {
            break;
        }
        let Some(rel) = find_phrase(&lower[from..], "faut pas") else { break };
        let at = from + rel;
        let before = lower[..at].trim_end();
        if before.ends_with(" ne") || before == "ne" || before.ends_with("n'") {
            from = at + "faut pas".len();
            continue;
        }
        let start = if before.ends_with(" il") || before == "il" { before.len() - 2 } else { at };
        s.replace_range(start..at + "faut pas".len(), "il ne faut pas");
        from = start + "il ne faut pas".len();
    }
    s
}

/// "genre" as a filler ("en csv genre dans la page"), not as a noun ("le genre du film").
fn drop_filler_genre(text: &str) -> String {
    const DETERMINERS: &[&str] = &["le", "un", "du", "ce", "cet", "quel", "mon", "ton", "son", "notre", "votre", "leur", "de", "au", "en", "même", "bon", "nouveau"];
    let mut s = text.to_string();
    let mut from = 0;
    for _ in 0..10 {
        let lower = s.to_lowercase();
        if lower.len() != s.len() || from >= lower.len() {
            break;
        }
        let Some(rel) = find_phrase(&lower[from..], "genre") else { break };
        let at = from + rel;
        let previous = lower[..at].split(|c: char| !c.is_alphanumeric()).rfind(|w| !w.is_empty()).unwrap_or("");
        if DETERMINERS.contains(&previous) {
            from = at + "genre".len();
            continue;
        }
        let end = at + "genre".len();
        let end = if s[end..].starts_with(',') { end + 1 } else { end };
        s.replace_range(at..end, "");
        from = at;
    }
    s
}

/// The verb of a French request said as an order: "ajouter" (after "tu peux") → "Ajoute",
/// and an English verb at the start of a French request in French: "fix le bug" → "Corrige le bug".
fn french_clause_start(text: &str, unwrapped: bool) -> String {
    const ENGLISH: &[(&str, &str)] = &[
        ("fix", "corrige"), ("check", "vérifie"), ("update", "mets à jour"), ("add", "ajoute"), ("remove", "supprime"),
        ("delete", "supprime"), ("refacto", "remanie"), ("refactor", "remanie"), ("debug", "débogue"), ("rename", "renomme"),
    ];
    text.lines()
        .map(|line| {
            let trimmed = line.trim_start();
            let word_end = trimmed.find(|c: char| !c.is_alphanumeric() && c != 'é' && c != 'è').unwrap_or(trimmed.len());
            let (word, rest) = trimmed.split_at(word_end);
            let lower = word.to_lowercase();
            let replaced = ENGLISH
                .iter()
                .find(|(en, _)| *en == lower)
                .map(|(_, fr)| fr.to_string())
                .or_else(|| unwrapped.then(|| imperative_fr(&lower)).flatten());
            match replaced {
                Some(verb) => format!("{verb}{rest}"),
                None => line.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn imperative_fr(infinitive: &str) -> Option<String> {
    const IRREGULAR: &[(&str, &str)] = &[
        ("faire", "fais"), ("refaire", "refais"), ("mettre", "mets"), ("écrire", "écris"), ("réécrire", "réécris"),
        ("dire", "dis"), ("prendre", "prends"), ("voir", "vois"), ("lire", "lis"), ("relire", "relis"), ("traduire", "traduis"),
        ("construire", "construis"), ("rendre", "rends"), ("aller", "va"), ("venir", "viens"), ("ouvrir", "ouvre"),
        ("offrir", "offre"), ("découvrir", "découvre"), ("produire", "produis"), ("réduire", "réduis"), ("résoudre", "résous"),
        ("décrire", "décris"), ("inscrire", "inscris"), ("permettre", "permets"), ("remettre", "remets"),
    ];
    if let Some((_, imp)) = IRREGULAR.iter().find(|(inf, _)| *inf == infinitive) {
        return Some(imp.to_string());
    }
    if infinitive.chars().count() > 4 && infinitive.ends_with("er") {
        return Some(infinitive[..infinitive.len() - 1].to_string());
    }
    if infinitive.chars().count() > 4 && infinitive.ends_with("ir") {
        return Some(format!("{infinitive}s").replacen("irs", "is", 1));
    }
    None
}

fn protect_code(text: &str) -> (String, Vec<String>) {
    let mut kept = Vec::new();
    let mut out = String::new();
    let mut rest = text;
    loop {
        let block = rest.find("```");
        let inline = rest.find('`');
        let Some(start) = block.or(inline) else { break };
        let (open, close) = if block == Some(start) { ("```", "```") } else { ("`", "`") };
        let Some(end) = rest[start + open.len()..].find(close) else { break };
        let end = start + open.len() + end + close.len();
        out.push_str(&rest[..start]);
        out.push_str(&format!("\u{1}{}\u{1}", kept.len()));
        kept.push(rest[start..end].to_string());
        rest = &rest[end..];
    }
    out.push_str(rest);
    (out, kept)
}

fn restore_code(text: &str, kept: &[String]) -> String {
    let mut out = text.to_string();
    for (i, code) in kept.iter().enumerate() {
        out = out.replace(&format!("\u{1}{i}\u{1}"), code);
    }
    out
}

/// Case-insensitive, whole-word replacement.
fn replace_phrase(text: &str, phrase: &str, by: &str) -> String {
    let mut s = text.to_string();
    for _ in 0..20 {
        let lower = s.to_lowercase();
        if lower.len() != s.len() {
            break; // a character changes size when lowercased: positions would not match
        }
        let Some(at) = find_phrase(&lower, phrase) else { break };
        s.replace_range(at..at + phrase.len(), by);
    }
    s
}

fn replace_at_clause_start(text: &str, wrapper: &str) -> (String, bool) {
    let mut s = text.to_string();
    let mut removed = false;
    for _ in 0..10 {
        let lower = s.to_lowercase();
        if lower.len() != s.len() {
            break;
        }
        let found = find_phrase(&lower, wrapper.trim_end()).filter(|&at| {
            let before = lower[..at].trim_end();
            before.is_empty() || before.ends_with(['.', '!', '?', ';', ':', ',', '\n'])
        });
        let Some(at) = found else { break };
        let end = (at + wrapper.len()).min(s.len());
        s.replace_range(at..end, "");
        removed = true;
    }
    (s, removed)
}

fn tidy(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = false;
    for c in s.chars() {
        if c == ' ' || c == '\t' {
            if !last_space && !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            last_space = true;
            continue;
        }
        if ",.;:!?".contains(c) && out.ends_with(' ') {
            out.pop();
        }
        // ", ," left by a removed word.
        if c == ',' && out.trim_end().ends_with(',') {
            last_space = false;
            continue;
        }
        out.push(c);
        last_space = false;
    }
    let out = out.lines().map(|l| l.trim().trim_start_matches([',', ';']).trim()).collect::<Vec<_>>().join("\n");
    let mut out = out.trim().trim_end_matches(',').trim().to_string();
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    out
}

fn strip_greeting(s: &str) -> String {
    let trimmed = s.trim_start();
    let lower = trimmed.to_lowercase();
    for g in GREETINGS {
        if lower.starts_with(g) && lower[g.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric()) && lower.len() == trimmed.len() {
            let rest = trimmed[g.len()..].trim_start_matches(|c: char| c.is_whitespace() || ",!.".contains(c));
            return rest.to_string();
        }
    }
    s.to_string()
}

/// First letter up, unless the text starts with a path, a name or code (`src/…`, `parse_date`).
fn capitalize(s: &str) -> String {
    let first_word = s.split_whitespace().next().unwrap_or("");
    // Paths, code and names written their own way (iOS, eBay) stay as they are.
    if first_word.chars().any(|c| "/\\._`\u{1}0123456789".contains(c)) || first_word.chars().skip(1).any(char::is_uppercase) {
        return s.to_string();
    }
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Task,
    Context,
    Constraint,
    Output,
}

const CONSTRAINT_MARKERS: &[&str] = &[
    "ne pas", "n'utilise pas", "ne touche pas", "ne modifie pas", "ne change pas", "jamais", "sans", "évite", "eviter",
    "il faut", "doit", "doivent", "toujours", "garde", "conserve", "obligatoire", "important", "don't", "do not", "never",
    "without", "avoid", "must", "always", "keep", "only", "uniquement", "seulement", "make sure", "faut pas",
    "il faut pas", "faut", "mais ne", "mais sans", "but don't", "but do not",
];
const CONTEXT_MARKERS: &[&str] = &[
    "parce que", "car", "vu que", "because", "since", "j'utilise", "on utilise", "nous utilisons", "i use", "we use",
    "le projet", "mon projet", "notre projet", "my project", "our project", "c'est un", "c'est une", "it's a", "it is a",
    "version", "environnement", "environment", "actuellement", "currently", "pour info", "fyi", "contexte", "context",
];
const OUTPUT_MARKERS: &[&str] = &[
    "réponds en", "answer in", "reply in", "format", "en markdown", "in markdown", "en json", "in json", "as json",
    "sous forme de", "as a table", "en tableau", "en liste", "as a list", "donne-moi", "give me", "renvoie-moi",
    "en français", "in french", "in english", "en anglais", "résultat attendu", "expected output",
];

fn classify(clause: &str) -> Part {
    let lower = clause.to_lowercase();
    let any = |list: &[&str]| list.iter().any(|m| has_phrase(&lower, m));
    if any(OUTPUT_MARKERS) {
        Part::Output
    } else if any(CONSTRAINT_MARKERS) {
        Part::Constraint
    } else if any(CONTEXT_MARKERS) {
        Part::Context
    } else {
        Part::Task
    }
}

/// Sentences of the request, code blocks kept whole.
fn clauses(text: &str) -> Vec<String> {
    let (protected, kept) = protect_code(text);
    let mut out = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = protected.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied();
        let end = c == '\n' || c == ';' || (".!?".contains(c) && next.is_none_or(char::is_whitespace));
        if end {
            if ".!?".contains(c) {
                current.push(c);
            }
            for part in split_on_markers(current.trim()) {
                out.push(restore_code(&part, &kept));
            }
            current.clear();
        } else {
            current.push(c);
        }
    }
    for part in split_on_markers(current.trim()) {
        out.push(restore_code(&part, &kept));
    }
    out
}

/// "ajoute un bouton, faut pas casser le reste" → two clauses: the second one is a constraint.
fn split_on_markers(sentence: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest = sentence;
    while let Some(i) = rest.find(", ").filter(|&i| {
        let tail = rest[i + 2..].to_lowercase();
        CONSTRAINT_MARKERS.iter().chain(CONTEXT_MARKERS).any(|m| find_phrase(&tail, m) == Some(0))
    }) {
        parts.push(rest[..i].trim().to_string());
        rest = &rest[i + 2..];
    }
    parts.push(rest.trim().to_string());
    parts.into_iter().filter(|p| !p.is_empty()).collect()
}

struct Sections {
    task: Vec<String>,
    context: Vec<String>,
    constraints: Vec<String>,
    output: Vec<String>,
    criteria: Vec<String>,
    assumptions: Vec<String>,
}

fn answer<'a>(request: &'a EnhanceRequest, id: &str) -> Option<&'a str> {
    request.answers.iter().find(|a| a.question_id == id).map(|a| a.answer.trim()).filter(|a| !a.is_empty())
}

fn labels(lang: Language) -> [&'static str; 14] {
    if lang == Language::Fr {
        ["Tâche", "Contexte", "Contraintes", "Résultat attendu", "Critères de réussite", "Hypothèses (à corriger si besoin)",
         "Projet", "Fichiers", "Symptôme", "Emplacement", "Plateforme", "Comportement attendu", "Technologie", "Sauvegarde et périmètre"]
    } else {
        ["Task", "Context", "Constraints", "Expected output", "Success criteria", "Assumptions (correct them if wrong)",
         "Project", "Files", "Symptom", "Location", "Platform", "Expected behaviour", "Technology", "Backup and scope"]
    }
}

fn sections(request: &EnhanceRequest, analysis: &EnhanceAnalysis) -> Sections {
    let lang = analysis.language;
    let l = labels(lang);
    let mut s = Sections { task: vec![], context: vec![], constraints: vec![], output: vec![], criteria: vec![], assumptions: vec![] };
    let list = clauses(&request.text);
    let first_task = list.iter().position(|c| classify(c) == Part::Task).unwrap_or(0);
    for (i, clause) in list.iter().enumerate() {
        let clean = normalize(clause, lang);
        if clean.is_empty() {
            continue;
        }
        let part = if i == first_task { Part::Task } else { classify(clause) };
        match part {
            Part::Task => s.task.push(clean),
            Part::Context => s.context.push(clean),
            Part::Constraint => s.constraints.push(clean),
            Part::Output => s.output.push(clean),
        }
    }
    for id in ["q_subject", "q_reference"] {
        if let Some(a) = answer(request, id) {
            s.task.push(normalize(a, lang));
        }
    }
    if let Some(ctx) = &request.context {
        if let Some(p) = ctx.project.as_deref().filter(|p| !p.trim().is_empty()) {
            s.context.insert(0, format!("{} : {p}", l[6]));
        }
        if !ctx.files.is_empty() {
            s.context.push(format!("{} : {}", l[7], ctx.files.join(", ")));
        }
    }
    for (id, label) in [("q_symptom", l[8]), ("q_location", l[9]), ("q_platform", l[10]), ("q_expected", l[11]), ("q_stack", l[12]), ("q_backup", l[13])] {
        if let Some(a) = answer(request, id) {
            s.context.push(format!("{label} : {}", normalize(a, lang)));
        }
    }
    for id in ["q_priority", "q_scope"] {
        if let Some(a) = answer(request, id) {
            s.constraints.push(normalize(a, lang));
        }
    }
    if let Some(a) = answer(request, "q_criteria") {
        s.criteria.push(normalize(a, lang));
    }
    if let Some(a) = answer(request, "q_format") {
        s.output.push(normalize(a, lang));
    }
    if request.mode == EnhanceMode::Expert {
        for q in analysis.questions.iter().filter(|q| !q.blocking) {
            if let Some(default) = &q.default_answer {
                s.assumptions.push(if lang == Language::Fr {
                    format!("{} → {default}, sauf indication contraire.", q.text)
                } else {
                    format!("{} → {default}, unless told otherwise.", q.text)
                });
            }
        }
    }
    if lang != Language::En {
        for line in s.context.iter_mut() {
            *line = line.replacen(" : ", if lang == Language::Fr { " : " } else { ": " }, 1);
        }
    } else {
        for line in s.context.iter_mut() {
            *line = line.replacen(" : ", ": ", 1);
        }
    }
    s
}

/// The rewritten prompt and its format.
pub fn rebuild(request: &EnhanceRequest, analysis: &EnhanceAnalysis) -> (String, PromptFormat) {
    if request.mode == EnhanceMode::Quick {
        return (normalize(&request.text, analysis.language), PromptFormat::Plain);
    }
    let s = sections(request, analysis);
    let l = labels(analysis.language);
    let bullets = |items: &[String]| items.iter().map(|i| format!("- {i}")).collect::<Vec<_>>().join("\n");
    let task = s.task.join(" ");
    match request.target.family {
        TargetFamily::Claude => {
            let mut out = format!("<task>\n{task}\n</task>");
            for (tag, items) in [
                ("context", &s.context),
                ("constraints", &s.constraints),
                ("success_criteria", &s.criteria),
                ("expected_output", &s.output),
                ("assumptions", &s.assumptions),
            ] {
                if !items.is_empty() {
                    out += &format!("\n\n<{tag}>\n{}\n</{tag}>", bullets(items));
                }
            }
            (out, PromptFormat::Xml)
        }
        family => {
            let mut parts: Vec<(&str, String)> = Vec::new();
            let task_part = (l[0], task);
            // Gemini reads long context better before the question.
            if family != TargetFamily::Gemini {
                parts.push(task_part.clone());
            }
            for (label, items) in [(l[1], &s.context), (l[2], &s.constraints), (l[4], &s.criteria), (l[3], &s.output), (l[5], &s.assumptions)] {
                if !items.is_empty() {
                    parts.push((label, bullets(items)));
                }
            }
            if family == TargetFamily::Gemini {
                parts.push(task_part);
            }
            let out = parts.iter().map(|(h, b)| format!("## {h}\n{b}")).collect::<Vec<_>>().join("\n\n");
            (out, PromptFormat::Markdown)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::analyze::analyze;
    use super::*;

    fn req(text: &str, mode: EnhanceMode, family: TargetFamily) -> EnhanceRequest {
        EnhanceRequest {
            text: text.into(),
            mode,
            target: EnhanceTarget { family, model: None, connector_id: None },
            answers: vec![],
            provider: "local".into(),
            context: None,
        }
    }

    #[test]
    fn familiar_language_becomes_plain_without_losing_code() {
        assert_eq!(normalize("fix le bug du login stp ça marche pas sur mobile", Language::Fr), "Corrige le bug du login qui ne fonctionne pas sur mobile");
        assert_eq!(normalize("tu peux m'ajouter un bouton, genre dans la page today", Language::Fr), "Ajoute un bouton, dans la page today");
        assert_eq!(normalize("le genre du film", Language::Fr), "Le genre du film");
        assert_eq!(normalize("can you pls make `u` work, thx", Language::En), "Make `u` work");
        assert_eq!(normalize("tu peux renommer `stp_count` ?", Language::Fr), "Renomme `stp_count`?");
        assert_eq!(normalize("ajoute X, faut pas casser le reste", Language::Fr), "Ajoute X, il ne faut pas casser le reste");
        assert_eq!(normalize("il ne faut pas casser", Language::Fr), "Il ne faut pas casser");
        assert_eq!(normalize("src/auth.ts plante", Language::Fr), "src/auth.ts plante");
        assert_eq!(normalize("idk why u crash", Language::En), "I don't know why you crash");
    }

    #[test]
    fn sorts_the_request_for_claude() {
        let mut r = req(
            "Ajoute un export CSV de la page Today. N'utilise pas de nouvelle dépendance. On utilise Tauri 2 et Rust. Réponds en français.",
            EnhanceMode::Smart,
            TargetFamily::Claude,
        );
        r.context = Some(EnhanceContext { project: Some("Boofer".into()), files: vec!["src-tauri/src/session_stats.rs".into()] });
        let (analysis, _) = analyze(&r);
        let (prompt, format) = rebuild(&r, &analysis);
        assert_eq!(format, PromptFormat::Xml);
        assert!(prompt.starts_with("<task>\nAjoute un export CSV de la page Today.\n</task>"), "{prompt}");
        assert!(prompt.contains("<context>\n- Projet : Boofer\n- On utilise Tauri 2 et Rust.\n- Fichiers : src-tauri/src/session_stats.rs\n</context>"), "{prompt}");
        assert!(prompt.contains("<constraints>\n- N'utilise pas de nouvelle dépendance.\n</constraints>"), "{prompt}");
        assert!(prompt.contains("<expected_output>\n- Réponds en français.\n</expected_output>"), "{prompt}");
    }

    #[test]
    fn answers_go_where_they_belong_and_gemini_gets_the_task_last() {
        let mut r = req("fix the login bug on mobile", EnhanceMode::Expert, TargetFamily::Gemini);
        r.answers = vec![
            QuestionAnswer { question_id: "q_symptom".into(), answer: "after OAuth it loops back to /login".into() },
            QuestionAnswer { question_id: "q_location".into(), answer: "src/auth/session.ts".into() },
        ];
        let (analysis, _) = analyze(&r);
        let (prompt, format) = rebuild(&r, &analysis);
        assert_eq!(format, PromptFormat::Markdown);
        assert!(prompt.contains("- Symptom: After OAuth it loops back to /login"), "{prompt}");
        assert!(prompt.contains("- Location: Src/auth/session.ts") || prompt.contains("- Location: src/auth/session.ts"), "{prompt}");
        assert!(prompt.trim_end().ends_with("## Task\nFix the login bug on mobile"), "{prompt}");
        // The unanswered platform question becomes a stated assumption, in expert mode only.
        assert!(prompt.contains("## Assumptions"), "{prompt}");
    }

    #[test]
    fn quick_mode_is_one_clean_paragraph() {
        let r = req("salut ! tu peux m'expliquer les closures en Rust stp", EnhanceMode::Quick, TargetFamily::Generic);
        let (analysis, _) = analyze(&r);
        let (prompt, format) = rebuild(&r, &analysis);
        assert_eq!(format, PromptFormat::Plain);
        assert!(!prompt.to_lowercase().contains("stp") && prompt.contains("closures en Rust"), "{prompt}");
    }
}
