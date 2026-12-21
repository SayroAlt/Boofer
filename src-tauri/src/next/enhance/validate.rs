//! Checks that a rewrite still asks for what the user asked: every key term kept, most of the
//! request's words still there, no requirement that came from nowhere.

use super::analyze::detect_language;
use super::lexicon::*;
use crate::next::types::*;
use crate::next::util::clip;

const CONSTRAINT_WORDS: &[&str] = &[
    "must", "never", "always", "do not", "don't", "should not", "required", "mandatory", "only", "ensure", "make sure",
    "doit", "doivent", "jamais", "toujours", "ne pas", "obligatoire", "uniquement", "seulement", "assure-toi", "veille à",
];

fn stem(word: &str) -> String {
    word.chars().take(5).collect()
}

fn content_stems(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    words_of(&lower)
        .into_iter()
        .filter(|w| w.chars().count() >= 4)
        .filter(|w| ![STOP_FR, STOP_EN, STOP_ES, STOP_DE, STOP_IT, STOP_PT].iter().any(|l| l.contains(&w.as_str())))
        .map(|w| stem(&w))
        .collect()
}

fn contains_term(haystack_lower: &str, term: &str) -> bool {
    let t = term.to_lowercase();
    let t = t.trim_matches('`');
    let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    squash(haystack_lower).contains(&squash(t))
}

pub fn validate(request: &EnhanceRequest, analysis: &EnhanceAnalysis, rewrite: &str) -> IntentValidation {
    let rewrite_lower = rewrite.to_lowercase();
    let missing: Vec<String> = analysis.key_terms.iter().filter(|t| !contains_term(&rewrite_lower, t)).cloned().collect();
    let coverage = if analysis.key_terms.is_empty() { 1.0 } else { 1.0 - missing.len() as f32 / analysis.key_terms.len() as f32 };

    let mut source = request.text.clone();
    for a in &request.answers {
        source.push('\n');
        source.push_str(&a.answer);
    }
    if let Some(ctx) = &request.context {
        source.push('\n');
        source.push_str(ctx.project.as_deref().unwrap_or(""));
        source.push('\n');
        source.push_str(&ctx.files.join(" "));
    }
    let source_stems = content_stems(&source);
    let original_stems = content_stems(&request.text);
    let rewrite_stems = content_stems(rewrite);
    let overlap = if original_stems.is_empty() {
        1.0
    } else {
        original_stems.iter().filter(|s| rewrite_stems.contains(s)).count() as f32 / original_stems.len() as f32
    };

    // A constraint sentence whose words mostly come from nowhere was invented.
    let mut added = Vec::new();
    for line in rewrite.split(['\n', '.', ';']).map(str::trim).filter(|l| !l.is_empty()) {
        let lower = line.to_lowercase();
        if line.starts_with('<') || !CONSTRAINT_WORDS.iter().any(|w| has_phrase(&lower, w)) {
            continue;
        }
        // Assumptions are allowed when marked as such.
        if ["unless told otherwise", "sauf indication contraire", "assume", "hypothèse"].iter().any(|m| lower.contains(m)) {
            continue;
        }
        let stems = content_stems(line);
        if stems.len() < 2 {
            continue;
        }
        let foreign = stems.iter().filter(|s| !source_stems.contains(s)).count();
        if foreign * 2 > stems.len() {
            added.push(clip(line.trim_start_matches(['-', '*', ' ']), 120));
        }
    }

    let score = (70.0 * coverage + 30.0 * overlap.min(1.0)).round() as i32 - 10 * added.len() as i32;
    let intent_score = score.clamp(0, 100) as u8;
    let mut warnings = Vec::new();
    let rewrite_lang = detect_language(rewrite);
    if rewrite_lang != analysis.language && analysis.language != Language::Other && rewrite_lang != Language::Other {
        warnings.push("The rewrite is not in the language of the request.".into());
    }
    if !added.is_empty() {
        warnings.push("The rewrite adds requirements that were not asked for.".into());
    }
    IntentValidation { preserved: missing.is_empty() && intent_score >= 70, intent_score, missing_terms: missing, added_constraints: added, warnings }
}

#[cfg(test)]
mod tests {
    use super::super::analyze::analyze;
    use super::*;

    fn req(text: &str) -> EnhanceRequest {
        EnhanceRequest {
            text: text.into(),
            mode: EnhanceMode::Smart,
            target: EnhanceTarget { family: TargetFamily::Generic, model: None, connector_id: None },
            answers: vec![],
            provider: "local".into(),
            context: None,
        }
    }

    const TEXT: &str = "In src/parser.rs make `parse_date` return an error for \"2026-02-30\" instead of panicking.";

    #[test]
    fn a_faithful_rewrite_passes() {
        let r = req(TEXT);
        let (a, _) = analyze(&r);
        let v = validate(&r, &a, "## Task\nIn src/parser.rs, make `parse_date` return an error for \"2026-02-30\" instead of panicking.");
        assert!(v.preserved, "{v:?}");
        assert!(v.intent_score >= 90);
        assert!(v.missing_terms.is_empty() && v.added_constraints.is_empty());
    }

    #[test]
    fn dropping_a_term_or_inventing_a_rule_is_caught() {
        let r = req(TEXT);
        let (a, _) = analyze(&r);
        let v = validate(&r, &a, "Make the date parser return an error instead of panicking.");
        assert!(!v.preserved);
        assert!(v.missing_terms.contains(&"src/parser.rs".to_string()));
        let v = validate(
            &r,
            &a,
            "In src/parser.rs make `parse_date` return an error for \"2026-02-30\" instead of panicking.\nYou must also migrate everything to the chrono crate and always log telemetry.",
        );
        assert_eq!(v.added_constraints.len(), 1, "{v:?}");
        assert!(v.warnings.iter().any(|w| w.contains("not asked")));
    }

    #[test]
    fn answers_count_as_source() {
        let mut r = req("fix the login bug");
        r.answers.push(QuestionAnswer { question_id: "q_symptom".into(), answer: "the session cookie must survive the OAuth redirect".into() });
        let (a, _) = analyze(&r);
        let v = validate(&r, &a, "Fix the login bug.\nThe session cookie must survive the OAuth redirect.");
        assert!(v.added_constraints.is_empty(), "{v:?}");
    }
}
