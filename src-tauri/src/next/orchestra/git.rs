//! Which files a mission changed: `git status` before and after its turn, plus each dirty
//! file's size and modification time (a file already modified before is caught when it
//! changes again). Nothing is written to the repository.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

pub type Snapshot = HashMap<String, (u64, u128)>;

fn git(project: &str) -> Command {
    let mut cmd = Command::new("git");
    // A repository's own config must not run a program on `git status` (core.fsmonitor).
    cmd.args(["-c", "core.fsmonitor=false", "-C", project]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// Dirty files of the repository at `project`, or None when it is not a git repository.
pub fn snapshot(project: &str) -> Option<Snapshot> {
    let out = git(project).args(["status", "--porcelain=v1", "-uall", "-z"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let root = git(project).args(["rev-parse", "--show-toplevel"]).output().ok()?;
    let root = String::from_utf8_lossy(&root.stdout).trim().to_string();
    let mut files = Snapshot::new();
    let text = String::from_utf8_lossy(&out.stdout);
    let mut entries = text.split('\0').filter(|e| !e.is_empty());
    while let Some(entry) = entries.next() {
        if entry.len() < 4 {
            continue;
        }
        let (code, path) = entry.split_at(3);
        // A rename is followed by its old path: skip it.
        if code.starts_with('R') || code.starts_with('C') {
            entries.next();
        }
        let meta = std::fs::metadata(Path::new(&root).join(path)).ok();
        let stamp = meta.map_or((0, 0), |m| {
            (m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos()))
        });
        files.insert(path.to_string(), stamp);
    }
    Some(files)
}

/// Files that became dirty, changed again, or were cleaned (reverted or committed).
pub fn changed(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    let mut out: Vec<String> = after.iter().filter(|(p, s)| before.get(*p) != Some(s)).map(|(p, _)| p.clone()).collect();
    out.extend(before.keys().filter(|p| !after.contains_key(*p)).cloned());
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::tests::TempDir;

    #[test]
    fn finds_new_modified_and_rewritten_files() {
        let dir = TempDir::new("next-git");
        let p = dir.0.to_string_lossy().into_owned();
        if !git(&p).args(["init", "-q"]).status().is_ok_and(|s| s.success()) {
            return; // no git on this machine
        }
        std::fs::write(dir.0.join("a.txt"), "a").unwrap();
        let before = snapshot(&p).unwrap();
        std::fs::write(dir.0.join("b.txt"), "b").unwrap();
        std::fs::create_dir_all(dir.0.join("src")).unwrap();
        std::fs::write(dir.0.join("src").join("c.rs"), "c").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.0.join("a.txt"), "a changed").unwrap();
        let after = snapshot(&p).unwrap();
        assert_eq!(changed(&before, &after), vec!["a.txt", "b.txt", "src/c.rs"]);
        assert!(changed(&after, &after).is_empty());
        assert!(snapshot(&std::env::temp_dir().join("boofer-no-such-dir").to_string_lossy()).is_none());
    }
}
