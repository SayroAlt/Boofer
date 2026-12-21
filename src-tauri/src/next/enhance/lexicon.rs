//! Word lists of the Enhance engine. Matching is on whole words or phrases (see `has_phrase`),
//! on lowercase text. French and English are covered in depth; Spanish, German, Italian and
//! Portuguese are recognised (language detection) and get English questions.

use crate::next::types::Language;

pub const STOP_FR: &[&str] = &[
    "le", "la", "les", "des", "du", "de", "un", "une", "est", "et", "que", "qui", "pour", "avec", "dans", "sur", "je", "tu",
    "il", "elle", "on", "nous", "vous", "pas", "ne", "ça", "ce", "cette", "mon", "ma", "mes", "ton", "ta", "au", "aux", "mais",
    "ou", "donc", "fait", "faire", "quand", "comme", "plus", "moi", "toi", "c", "j", "l", "d", "qu", "n", "y", "en",
];
pub const STOP_EN: &[&str] = &[
    "the", "and", "is", "are", "to", "of", "for", "with", "in", "on", "you", "it", "that", "this", "my", "i", "can", "be", "a",
    "an", "so", "but", "or", "when", "what", "how", "should", "would", "could", "do", "does", "not", "from", "at", "by",
    "your", "me", "we", "our", "they", "them", "its", "if", "then", "into",
];
pub const STOP_ES: &[&str] = &[
    "el", "los", "las", "que", "de", "para", "con", "por", "una", "es", "está", "y", "mi", "tu", "como", "hacer", "del", "se",
    "lo", "al", "pero", "necesito", "quiero",
];
pub const STOP_DE: &[&str] = &[
    "der", "die", "das", "und", "ist", "nicht", "mit", "für", "ein", "eine", "ich", "du", "zu", "auf", "bitte", "mein", "dem",
    "den", "es", "wie", "sie", "wir", "auch", "kann",
];
pub const STOP_IT: &[&str] = &[
    "il", "lo", "gli", "che", "di", "per", "con", "una", "è", "non", "e", "mi", "fare", "come", "questo", "sono", "della",
    "del", "nel", "anche", "voglio",
];
pub const STOP_PT: &[&str] = &[
    "o", "os", "as", "que", "de", "para", "com", "uma", "é", "não", "e", "meu", "você", "fazer", "como", "isso", "do", "da",
    "no", "na", "quero", "preciso",
];

/// Familiar words and what they mean, for the rewrite. An empty meaning removes the word.
pub const SLANG_FR: &[(&str, &str)] = &[
    ("s'il te plaît", ""), ("s'il vous plaît", ""), ("stp", ""), ("svp", ""), ("merci d'avance", ""), ("tkt", ""), ("mdr", ""),
    ("ptdr", ""), ("wesh", ""), ("ça marche pas", "ne fonctionne pas"), ("ca marche pas", "ne fonctionne pas"),
    ("marche pas", "ne fonctionne pas"), ("ça bug", "il y a un bug"), ("jsp", "je ne sais pas"), ("pk", "pourquoi"),
    ("pq", "pourquoi"), ("bcp", "beaucoup"), ("chelou", "anormal"), ("jveux", "je veux"), ("chui", "je suis"),
    ("osef", "peu importe"), ("trkl", ""), ("cimer", ""), ("du coup", ""), ("en gros", ""), ("vite fait", ""),
];
pub const SLANG_EN: &[(&str, &str)] = &[
    ("please", ""), ("pls", ""), ("plz", ""), ("thanks in advance", ""), ("thanks", ""), ("thx", ""), ("lol", ""), ("btw", ""),
    ("gonna", "going to"), ("wanna", "want to"), ("gotta", "have to"), ("idk", "I don't know"), ("u", "you"), ("ur", "your"),
    ("kinda", "somewhat"), ("sorta", "somewhat"), ("dunno", "don't know"), ("dont", "don't"), ("doesnt", "doesn't"),
    ("wtf", ""), ("basically", ""),
];

/// "Can you…", "J'aimerais que tu…": the model knows it is being asked.
pub const WRAPPERS: &[&str] = &[
    "est-ce que tu peux m'", "est-ce que tu pourrais m'", "tu peux m'", "tu pourrais m'", "peux-tu m'", "pourrais-tu m'",
    "tu peux me ", "tu pourrais me ", "peux-tu me ", "pourrais-tu ",
    "est-ce que tu peux ", "est-ce que tu pourrais ", "tu peux ", "tu pourrais ", "vous pouvez ", "pourriez-vous ", "peux-tu ",
    "j'aimerais que tu ", "je voudrais que tu ", "je veux que tu ", "il faut que tu ", "j'ai besoin que tu ",
    "can you ", "could you ", "would you ", "i'd like you to ", "i would like you to ", "i want you to ", "i need you to ",
];

/// Greetings, removed at the very start of a request only.
pub const GREETINGS: &[&str] = &["salut", "coucou", "bonjour", "bonsoir", "hello", "hi", "hey", "yo"];

pub const DEICTIC: &[&str] = &["ça", "ca", "cela", "ceci", "it", "this", "that", "truc", "chose", "thing", "stuff", "machin"];
pub const DEICTIC_START: &[&str] = &[
    "ça ", "ca ", "cela ", "ceci ", "le truc ", "ce truc ", "it ", "this ", "that ", "the thing ", "fix it", "corrige ça",
    "répare ça", "fais ça", "do it", "do this",
];
pub const FILLER_WORDS: &[&str] = &[
    "stp", "svp", "please", "pls", "merci", "thanks", "juste", "just", "vraiment", "really", "fix", "corrige", "répare",
    "fais", "do", "make", "fait", "help", "aide", "moi",
];

/// (task, words), in priority order when two tasks tie.
pub const TASK_WORDS: &[(crate::next::types::TaskKind, &[&str])] = {
    use crate::next::types::TaskKind::*;
    &[
        (Debug, &["bug", "bugs", "fix", "corrige", "répare", "repare", "erreur", "error", "crash", "crashes", "plante", "marche pas",
            "ne fonctionne pas", "doesn't work", "does not work", "broken", "cassé", "exception", "failing", "échoue", "panic",
            "panics", "undefined", "segfault", "debug", "débugue", "débogue", "freeze", "bloque"]),
        (Refactor, &["refactor", "refacto", "refactorise", "nettoie", "clean up", "cleanup", "restructure", "simplifie",
            "simplify", "renomme", "rename", "découpe", "split", "réorganise", "dedupe", "deduplicate"]),
        (Review, &["review", "relis", "relecture", "audit", "audite", "code review", "critique", "vérifie le code", "check my code"]),
        (Translate, &["traduis", "traduire", "translate", "traduction", "translation", "en anglais", "into english", "in english",
            "en français", "into french"]),
        (Explain, &["explique", "explain", "comment fonctionne", "how does", "how do", "pourquoi", "why", "c'est quoi",
            "what is", "qu'est-ce", "comprendre", "understand"]),
        (Data, &["données", "data", "csv", "sql", "requête", "query", "excel", "tableau", "dataset", "statistiques",
            "statistics", "graphique", "chart", "dashboard"]),
        (Design, &["design", "ui", "ux", "maquette", "mockup", "wireframe", "logo", "couleurs", "palette", "layout",
            "mise en page"]),
        (Plan, &["plan", "planifie", "roadmap", "étapes", "steps", "architecture", "organise", "stratégie", "strategy",
            "planning"]),
        (Write, &["écris", "écrire", "rédige", "rédiger", "write", "draft", "email", "mail", "article", "post", "lettre",
            "letter", "résume", "summarize", "summarise", "résumé", "summary", "synthèse", "note"]),
        (Research, &["cherche", "recherche", "compare", "comparer", "find", "research", "benchmark", "état de l'art",
            "sources", "meilleures", "best", "alternatives"]),
        (Code, &["code", "implémente", "implement", "ajoute", "add", "crée", "create", "build", "fonction", "function", "api",
            "endpoint", "script", "app", "application", "feature", "fonctionnalité", "component", "composant", "page",
            "programme", "test", "tests", "développe", "develop"]),
    ]
};

pub const TECH_WORDS: &[&str] = &[
    "login", "logout", "oauth", "jwt", "cookie", "cookies", "session", "auth", "mobile", "desktop", "api", "rest", "graphql",
    "websocket", "database", "base de données", "sql", "postgres", "postgresql", "mysql", "sqlite", "mongodb", "redis",
    "docker", "kubernetes", "aws", "gcp", "azure", "react", "vue", "angular", "svelte", "next.js", "nextjs", "node", "nodejs",
    "deno", "rust", "python", "django", "flask", "fastapi", "javascript", "typescript", "java", "kotlin", "swift", "go",
    "golang", "c#", "c++", "php", "laravel", "ruby", "rails", "tauri", "electron", "vite", "webpack", "tailwind", "css",
    "html", "json", "yaml", "csv", "pdf", "git", "github", "ci", "linux", "windows", "macos", "ios", "android", "safari",
    "chrome", "firefox", "cache", "frontend", "backend", "cli", "npm", "cargo", "pip", "regex", "unicode", "utf-8", "https",
    "dns", "ssl", "tls", "cors", "csrf", "xss", "webhook", "stripe", "paypal", "firebase", "supabase", "unity", "godot",
];

pub const SYMPTOM_HINTS: &[&str] = &[
    "erreur :", "error:", "affiche", "affichage", "shows", "displays", "returns", "renvoie", "retourne", "page blanche",
    "blank page", "blank screen", "écran blanc", "crash", "crashes", "plante", "freeze", "gèle", "lent", "slow", "timeout",
    "time out", "404", "500", "403", "401", "null", "undefined", "nan", "boucle", "loop", "redirige", "redirects",
    "exception", "stack trace", "panic", "panics", "message", "au lieu de", "instead of", "disparaît", "disappears",
    "ne s'affiche pas", "doesn't show", "doesn't load", "ne charge pas", "reste bloqué", "stuck", "segfault", "warning",
];
pub const EXPECTED_HINTS: &[&str] = &[
    "devrait", "devraient", "should", "expected", "attendu", "au lieu de", "instead of", "supposed to", "censé", "il faut que",
    "must",
];
pub const VAGUE_FAILURE: &[&str] =
    &["ça marche pas", "marche pas", "ne fonctionne pas", "doesn't work", "does not work", "broken", "bug", "cassé"];
pub const PLATFORMS: &[&str] = &["ios", "android", "safari", "chrome", "iphone", "ipad", "samsung", "firefox", "pixel"];
pub const MEASURE_HINTS: &[&str] = &[
    "moins de", "plus de", "under", "below", "above", "at least", "at most", "au moins", "au plus", "ms", "fps", "%",
    "secondes", "seconds", "lisibilité", "readability", "mémoire", "memory", "taille du bundle", "bundle size",
];
pub const VAGUE_GOALS: &[&str] = &[
    "améliore", "améliorer", "optimise", "optimiser", "mieux", "meilleur", "plus propre", "plus joli", "plus rapide",
    "improve", "optimize", "optimise", "better", "nicer", "cleaner", "faster", "make it good", "rends-le beau", "modernise",
    "modernize",
];
pub const BROAD_SCOPE: &[&str] = &[
    "toute l'app", "toute l'application", "tout le projet", "tout le site", "toute la codebase", "entire app", "whole app",
    "entire project", "whole project", "entire codebase", "whole codebase", "from scratch", "de zéro", "un clone de",
    "a clone of", "like facebook", "like airbnb", "like uber", "like netflix", "comme facebook", "comme airbnb",
    "comme uber", "comme netflix", "full app", "complete app", "app complète", "application complète", "everything",
    "tout refaire", "rewrite everything", "réécris tout",
];
pub const CREATE_WORDS: &[&str] =
    &["crée", "créer", "create", "build", "make", "fais", "développe", "develop", "génère", "generate", "nouvelle", "new"];
pub const FORMAT_HINTS: &[&str] = &[
    "pour", "for", "mots", "words", "ligne", "lines", "phrases", "sentences", "paragraphe", "paragraph", "ton", "tone",
    "formel", "formal", "public", "audience", "page", "pages", "court", "short", "long", "bullet", "liste", "list",
];

/// (issue id, one side, the other side, French message, English message).
pub const CONFLICTS: &[(&str, &[&str], &[&str], &str, &str)] = &[
    (
        "iss_conflict_brevity",
        &["court", "courte", "bref", "brève", "concis", "concise", "short", "brief", "concise", "en une phrase", "one sentence", "one line"],
        &["détaillé", "détaillée", "exhaustif", "exhaustive", "complet", "complète", "en détail", "detailed", "exhaustive", "comprehensive", "thorough", "in depth"],
        "La demande veut à la fois un résultat court et exhaustif.",
        "The request asks for a result that is both short and exhaustive.",
    ),
    (
        "iss_conflict_dependencies",
        &["sans dépendance", "sans dépendances", "sans librairie", "sans bibliothèque", "no dependencies", "no dependency", "without dependencies", "without any library", "vanilla", "zero dependency"],
        &["utilise react", "use react", "lodash", "jquery", "axios", "moment.js", "avec react", "with react", "npm install", "installe"],
        "La demande interdit les dépendances tout en en demandant une.",
        "The request forbids dependencies while asking for one.",
    ),
    (
        "iss_conflict_delete_keep",
        &["supprime tout", "efface tout", "delete everything", "remove everything", "wipe"],
        &["garde", "conserve", "keep", "preserve", "sans rien perdre", "without losing"],
        "La demande veut tout supprimer et tout garder à la fois.",
        "The request wants to delete everything and keep everything.",
    ),
    (
        "iss_conflict_change",
        &["ne change rien", "ne modifie rien", "ne touche à rien", "touche à rien", "don't change anything", "do not change anything", "without changing anything"],
        &["refactor", "refacto", "réécris", "rewrite", "restructure", "renomme", "rename", "ajoute", "add"],
        "La demande interdit tout changement tout en demandant d'en faire.",
        "The request forbids any change while asking for changes.",
    ),
];

pub const ABSOLUTES: &[&str] = &[
    "100% sans bug", "zéro bug", "aucun bug", "sans aucun bug", "bug-free", "bug free", "100% secure", "100% sécurisé",
    "totalement sécurisé", "jamais planter", "never crash", "never fail", "never fails", "garanti", "guaranteed",
    "guarantee", "parfait", "perfect", "100% fiable", "100% reliable",
];
pub const DESTRUCTIVE: &[&str] = &[
    "rm -rf", "drop table", "drop database", "truncate", "supprime tout", "supprime toutes", "supprime la base",
    "efface tout", "vide la base", "delete all", "delete everything", "delete the database", "wipe", "reset --hard",
    "push --force", "force push", "push -f", "désactive la sécurité", "disable auth", "disable ssl", "verify=false",
    "chmod 777", "désactive l'authentification",
];
pub const PRODUCTION: &[&str] = &["prod", "production", "en prod", "in prod", "live database", "base de prod", "serveur de prod"];
pub const NO_BACKUP: &[&str] = &[
    "pas besoin de backup", "pas besoin de sauvegarde", "sans backup", "sans sauvegarde", "no backup", "without backup",
    "without a backup", "skip the backup",
];

/// Words of a lowercase text: letters and digits only.
pub fn words_of(lower: &str) -> Vec<String> {
    lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

pub fn is_stopword(word: &str, lang: Language) -> bool {
    let list = match lang {
        Language::Fr => STOP_FR,
        Language::Es => STOP_ES,
        Language::De => STOP_DE,
        Language::It => STOP_IT,
        Language::Pt => STOP_PT,
        _ => STOP_EN,
    };
    list.contains(&word)
}

fn boundary(c: Option<char>) -> bool {
    c.is_none_or(|c| !c.is_alphanumeric())
}

/// `phrase` appears in `lower` as whole words ("bug" in "le bug", not in "debug").
pub fn has_phrase(lower: &str, phrase: &str) -> bool {
    find_phrase(lower, phrase).is_some()
}

pub fn find_phrase(lower: &str, phrase: &str) -> Option<usize> {
    if phrase.is_empty() {
        return None;
    }
    let mut from = 0;
    while let Some(i) = lower[from..].find(phrase) {
        let at = from + i;
        let before = lower[..at].chars().next_back();
        let after = lower[at + phrase.len()..].chars().next();
        let starts_word = phrase.chars().next().is_some_and(|c| c.is_alphanumeric());
        let ends_word = phrase.chars().next_back().is_some_and(|c| c.is_alphanumeric());
        if (!starts_word || boundary(before)) && (!ends_word || boundary(after)) {
            return Some(at);
        }
        from = at + phrase.chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// The text without its fenced code blocks (their content is not prose to analyse).
pub fn strip_code_blocks(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("```") {
        out.push_str(&rest[..start]);
        match rest[start + 3..].find("```") {
            Some(end) => rest = &rest[start + 3 + end + 3..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_match_whole_words_only() {
        assert!(has_phrase("le bug du login", "bug"));
        assert!(!has_phrase("debug the app", "bug"));
        assert!(has_phrase("ça marche pas", "marche pas"));
        assert!(has_phrase("pourriez-vous", "pourriez"));
        assert!(has_phrase("run rm -rf /tmp", "rm -rf"));
        assert!(has_phrase("under 200 ms", "ms"));
        assert!(!has_phrase("items", "ms"));
        assert!(has_phrase("100% sure", "%"));
    }

    #[test]
    fn code_blocks_are_not_prose() {
        assert_eq!(strip_code_blocks("a ```rust\nfn x(){}\n``` b"), "a  b");
        assert_eq!(strip_code_blocks("a ```open"), "a ");
    }
}
