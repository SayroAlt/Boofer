//! Small helpers shared by Boofer Next: ids, time, text, paths and file claims.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::error::{BooferError, NextResult};

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// `conv_01JFG9A0B1…`: time first (sorts by creation), then a counter and some noise so two
/// ids made in the same millisecond, or by two Boofer processes, never collide.
pub fn new_id(prefix: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut n = now_ms() as u128;
    n = (n << 16) | (COUNTER.fetch_add(1, Relaxed) as u128 & 0xFFFF);
    n = (n << 24) | (noise() as u128 & 0xFF_FFFF);
    let mut out = [0u8; 18];
    for slot in out.iter_mut().rev() {
        *slot = ALPHABET[(n & 31) as usize];
        n >>= 5;
    }
    format!("{prefix}_{}", std::str::from_utf8(&out).unwrap_or("0"))
}

fn noise() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    h.finish()
}

/// At most `max` characters, cut on a character boundary, with "…" when cut.
pub fn clip(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The end of a long text (stderr): the useful part of an error is usually last.
pub fn tail(text: &str, max: usize) -> String {
    let count = text.chars().count();
    text.chars().skip(count.saturating_sub(max)).collect::<String>().trim().to_string()
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

/// An argument given to a CLI on its command line. On Windows the agents are npm shims run
/// through `cmd /C`, where `&`, `|`, `^`, `%` or quotes would be read by cmd itself: only
/// plain identifiers (models, session ids) go on the command line, the prompt goes to stdin.
pub fn safe_arg<'a>(field: &str, value: &'a str) -> NextResult<&'a str> {
    // A value starting with "-" would be read as another flag (--dangerously-…).
    let ok = !value.is_empty()
        && !value.starts_with('-')
        && value.len() <= 200
        && value.chars().all(|c| c.is_ascii_alphanumeric() || "-._:/@[]".contains(c));
    if ok {
        Ok(value)
    } else {
        Err(BooferError::invalid(field, format!("\"{value}\" is not a valid {field}.")))
    }
}

/// `src/**/*.rs` → `src/`: the part of a claim before its first wildcard, with `/` separators.
fn literal_prefix(claim: &str) -> String {
    let normalized = claim.trim().replace('\\', "/");
    let normalized = normalized.trim_start_matches("./").to_string();
    match normalized.find(['*', '?', '[']) {
        Some(i) => normalized[..i].to_string(),
        None => normalized,
    }
}

/// Whether two file claims may touch the same file. Conservative: two claims overlap when
/// the literal part of one starts the other (`src/` and `src/main.rs`, `src/*.rs` and
/// `src/lib.rs`). An empty claim or a bare `*` covers everything.
pub fn claims_overlap(a: &str, b: &str) -> bool {
    let (pa, pb) = (literal_prefix(a).to_lowercase(), literal_prefix(b).to_lowercase());
    pa.is_empty() || pb.is_empty() || pa.starts_with(&pb) || pb.starts_with(&pa)
}

/// Whether a changed file falls under a claim (same conservative rule).
pub fn claim_covers(claim: &str, file: &str) -> bool {
    let prefix = literal_prefix(claim).to_lowercase();
    let file = file.replace('\\', "/").to_lowercase();
    let exact = !claim.contains(['*', '?', '[']);
    if exact {
        file == prefix || file.starts_with(&format!("{}/", prefix.trim_end_matches('/')))
    } else {
        file.starts_with(&prefix)
    }
}

/// Rough token count, as src/core/compress.js does: ~3.8 characters per token.
pub fn estimate_tokens(text: &str) -> u32 {
    let n = text.trim().chars().count();
    if n == 0 {
        0
    } else {
        ((n as f64 / 3.8).round() as u32).max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_prefixed_and_sorted_by_time() {
        let a = new_id("conv");
        let b = new_id("conv");
        assert!(a.starts_with("conv_") && a.len() == 23);
        assert_ne!(a, b);
        let ids: std::collections::HashSet<String> = (0..2000).map(|_| new_id("x")).collect();
        assert_eq!(ids.len(), 2000);
    }

    #[test]
    fn clip_keeps_characters_whole() {
        assert_eq!(clip("élève à l'école", 6), "élève…");
        assert_eq!(clip("  short  ", 10), "short");
        assert_eq!(tail("abcdef", 3), "def");
    }

    #[test]
    fn only_plain_identifiers_reach_the_command_line() {
        assert!(safe_arg("model", "claude-sonnet-5-5").is_ok());
        assert!(safe_arg("model", "gpt-6/luna:latest").is_ok());
        assert!(safe_arg("session", "b664171c-978e-4eec-87f1-aa29436e3aeb").is_ok());
        for bad in ["", "--dangerously-bypass-approvals-and-sandbox", "-m", "a b", "x&calc", "x|y", "\"q\"", "%PATH%", "a^b"] {
            assert!(safe_arg("model", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn file_claims_overlap_conservatively() {
        assert!(claims_overlap("src/", "src/main.rs"));
        assert!(claims_overlap("src/*.rs", "src/lib.rs"));
        assert!(claims_overlap("src\\next\\a.rs", "./src/next/a.rs"));
        assert!(claims_overlap("*", "docs/a.md"));
        assert!(!claims_overlap("src/a.rs", "src/b.rs"));
        assert!(!claims_overlap("docs/**", "src/**"));
        assert!(claim_covers("src/next", "src/next/mod.rs"));
        assert!(claim_covers("src/**/*.rs", "src/next/mod.rs"));
        assert!(!claim_covers("src/next.rs", "src/next.rs.bak"));
        assert!(!claim_covers("src/a.rs", "src/ab.rs"));
    }
}
