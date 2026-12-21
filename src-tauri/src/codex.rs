//! Live watcher for Codex (desktop app, CLI, IDE extension).
//! Codex writes sessions to `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl[.zst]` as it
//! goes; we decode what is there so far and forward the new steps as `agent-event`
//! with `source: "codex"` (see src/agents/codex.js).

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter};

use crate::RawAgentEvent;

const POLL: Duration = Duration::from_millis(1500);
/// Only files written this recently are looked at.
const ACTIVE: Duration = Duration::from_secs(10 * 60);
/// On startup, a session written this recently may still be mid-turn: replay its current turn.
const REPLAY: Duration = Duration::from_secs(120);

#[derive(Default)]
struct Session {
    len: u64,
    lines: usize,
    id: String,
    project: String,
    model: String,
}

pub fn start_watcher(app: AppHandle) {
    let Some(root) = std::env::var_os("CODEX_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(|home| PathBuf::from(home).join(".codex"))
        })
        .map(|home| home.join("sessions"))
    else {
        return;
    };
    std::thread::spawn(move || {
        let mut sessions: HashMap<PathBuf, Session> = HashMap::new();
        let started = SystemTime::now();
        loop {
            for (path, len, modified) in recent_files(&root) {
                let first = !sessions.contains_key(&path);
                let session = sessions.entry(path.clone()).or_default();
                if session.len == len {
                    continue;
                }
                session.len = len;
                let text = decode_partial(&path);
                let lines: Vec<&str> = text.lines().collect();
                // Complete lines only: the last one may still be cut by the compressor.
                let complete = if text.ends_with('\n') { lines.len() } else { lines.len().saturating_sub(1) };
                let from = if first {
                    let fresh = started.duration_since(modified).map_or(true, |age| age < REPLAY);
                    if fresh { current_turn_start(&lines[..complete]) } else { complete }
                } else {
                    session.lines
                };
                // Session details live at the top: read them even when skipping old lines.
                for line in &lines[..from.min(complete)] {
                    remember(session, line);
                }
                for line in &lines[from.min(complete)..complete] {
                    remember(session, line);
                    if let Some(payload) = step(session, line) {
                        let _ = app.emit("agent-event", RawAgentEvent { source: "codex".into(), payload });
                    }
                }
                session.lines = complete;
            }
            std::thread::sleep(POLL);
        }
    });
}

/// Rollouts modified within ACTIVE, including sessions resumed in old date folders.
fn recent_files(root: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    recent_files_at(root, SystemTime::now())
}

fn recent_files_at(root: &Path, now: SystemTime) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            let Ok(modified) = meta.modified() else { continue };
            let recent = now.duration_since(modified).map_or(true, |age| age < ACTIVE);
            let path = entry.path();
            // Appending to a rollout does not update its parent directory's mtime.
            // Inspect old date folders too: an IDE can resume a session weeks later.
            if meta.is_dir() {
                if !entry.file_type().map_or(true, |kind| kind.is_symlink()) {
                    pending.push(path);
                }
            } else if recent && is_rollout(&path) {
                found.push((path, meta.len(), modified));
            }
        }
    }
    found
}

fn is_rollout(path: &Path) -> bool {
    path.file_name().and_then(|name| name.to_str()).is_some_and(|name| {
        name.starts_with("rollout-") && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"))
    })
}

/// Everything decodable so far (the end of a file being written may be incomplete).
pub(crate) fn decode_partial(path: &Path) -> String {
    let mut out = Vec::new();
    if let Ok(mut file) = std::fs::File::open(path) {
        if path.extension().is_some_and(|ext| ext == "jsonl") {
            let _ = file.read_to_end(&mut out);
        } else if let Ok(mut decoder) = zstd::stream::read::Decoder::new(file) {
            let mut buf = [0u8; 64 * 1024];
            while let Ok(n) = decoder.read(&mut buf) {
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n]);
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Index of the last `task_started` if that turn hasn't ended, else the end.
fn current_turn_start(lines: &[&str]) -> usize {
    for (i, line) in lines.iter().enumerate().rev() {
        if line.contains("\"task_complete\"") || line.contains("\"turn_aborted\"") {
            return lines.len();
        }
        if line.contains("\"task_started\"") {
            return i;
        }
    }
    lines.len()
}

fn remember(session: &mut Session, line: &str) {
    if !(line.contains("\"session_meta\"") || line.contains("\"turn_context\"")) {
        return;
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { return };
    let p = &v["payload"];
    match v["type"].as_str() {
        Some("session_meta") => {
            session.id = p["id"].as_str().unwrap_or_default().to_string();
            session.project = p["cwd"]
                .as_str()
                .and_then(|cwd| cwd.rsplit(['\\', '/']).find(|part| !part.is_empty()))
                .unwrap_or_default()
                .to_string();
        }
        Some("turn_context") => {
            if let Some(model) = p["model"].as_str() {
                session.model = model.to_string();
            }
        }
        _ => {}
    }
}

/// One rollout line → what the JS adapter needs, or None for bookkeeping lines.
fn step(session: &Session, line: &str) -> Option<serde_json::Value> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let p = &v["payload"];
    let kind = match (v["type"].as_str()?, p["type"].as_str()) {
        ("event_msg", Some("task_started")) => serde_json::json!({ "kind": "start" }),
        ("event_msg", Some("task_complete")) => serde_json::json!({ "kind": "done" }),
        ("event_msg", Some("turn_aborted")) => serde_json::json!({ "kind": "aborted" }),
        ("compacted", _) => serde_json::json!({ "kind": "compacted" }),
        ("response_item", Some("reasoning")) => serde_json::json!({ "kind": "thinking" }),
        ("response_item", Some("message")) if p["role"] == "user" => {
            let text = p["content"][0]["text"].as_str().unwrap_or_default();
            // Codex's own context blocks (<environment_context>, <recommended_plugins>…) aren't prompts.
            if text.trim_start().starts_with('<') {
                return None;
            }
            serde_json::json!({ "kind": "prompt", "text": text.chars().take(200).collect::<String>() })
        }
        ("response_item", Some("custom_tool_call" | "function_call" | "local_shell_call")) => {
            let input = p["input"].as_str().or(p["arguments"].as_str()).unwrap_or_default();
            serde_json::json!({
                "kind": "tool",
                "name": p["name"].as_str().unwrap_or("outil"),
                "input": input.chars().take(400).collect::<String>(),
            })
        }
        _ => return None,
    };
    let mut payload = kind;
    payload["session_id"] = session.id.clone().into();
    payload["project"] = session.project.clone().into();
    payload["model"] = session.model.clone().into();
    Some(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let unique = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
            let path = std::env::temp_dir().join(format!("boofer-codex-{}-{unique}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    const ROLLOUT: &str = concat!(
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"ide-session\",\"cwd\":\"E:/Dev/Boofer\",\"originator\":\"codex_vscode\"}}\n",
        "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\"}}\n",
        "{\"type\":\"turn_context\",\"payload\":{\"model\":\"test-model\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"function_call\",\"name\":\"exec_command\",\"arguments\":\"{}\"}}\n",
    );

    #[test]
    fn plain_and_compressed_ide_rollouts_produce_the_same_events() {
        let dir = Temp::new();
        for (name, data) in [
            ("rollout-ide.jsonl", ROLLOUT.as_bytes().to_vec()),
            ("rollout-desktop.jsonl.zst", zstd::stream::encode_all(ROLLOUT.as_bytes(), 1).unwrap()),
        ] {
            let path = dir.0.join(name);
            std::fs::write(&path, data).unwrap();
            let text = decode_partial(&path);
            assert_eq!(text, ROLLOUT);
            let lines: Vec<_> = text.lines().collect();
            assert_eq!(current_turn_start(&lines), 1);
            let mut session = Session::default();
            let mut events = Vec::new();
            for line in lines {
                remember(&mut session, line);
                if let Some(event) = step(&session, line) { events.push(event); }
            }
            assert_eq!(events[0]["kind"], "start");
            assert_eq!(events[1]["kind"], "tool");
            assert_eq!(events[1]["session_id"], "ide-session");
            assert_eq!(events[1]["project"], "Boofer");
            assert_eq!(events[1]["model"], "test-model");
        }
        assert_eq!(recent_files(&dir.0).len(), 2);
    }

    #[test]
    fn resumed_rollout_is_found_in_an_old_date_folder() {
        let dir = Temp::new();
        let day = dir.0.join("2025/01/01");
        std::fs::create_dir_all(&day).unwrap();
        let path = day.join("rollout-resumed.jsonl");
        std::fs::write(&path, ROLLOUT).unwrap();
        std::fs::write(day.join("rollout-inactive.jsonl"), ROLLOUT).unwrap();
        std::fs::write(day.join("unrelated.jsonl"), ROLLOUT).unwrap();
        // Simulate resuming later without changing any ancestor directory's timestamp.
        let later = SystemTime::now() + ACTIVE * 2;
        std::fs::File::options().write(true).open(&path).unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(later)).unwrap();
        let files = recent_files_at(&dir.0, later);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, path);
    }

    #[test]
    fn missing_folder_can_be_discovered_after_startup() {
        let dir = Temp::new();
        let root = dir.0.join("sessions");
        assert!(recent_files(&root).is_empty());
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("rollout-new.jsonl"), ROLLOUT).unwrap();
        assert_eq!(recent_files(&root).len(), 1);
    }

    #[test]
    fn completed_turns_are_not_replayed_and_partial_events_are_ignored() {
        let text = format!("{ROLLOUT}{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\"}}}}\n");
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(current_turn_start(&lines), lines.len());
        assert!(step(&Session::default(), "{\"type\":").is_none());
        assert!(!is_rollout(Path::new("settings.jsonl")));
    }
}
