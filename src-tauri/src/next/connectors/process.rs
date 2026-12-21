//! Running an agent CLI: prompt on stdin, JSON lines on stdout, stopped on cancel or timeout.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::CancelToken;
use crate::next::error::{BooferError, ErrorCode, NextResult};
use crate::next::util::tail;

/// A CLI installed by npm or natively (`claude`, `codex`). On Windows it is found on PATH by
/// Boofer itself, entry by entry: never in the current folder (a project's own claude.cmd), and
/// a broken PATH entry (a stray quote, which makes cmd ignore every entry after it) does not hide
/// it. The file found is started directly: Rust quotes the arguments of a .cmd file safely.
/// Arguments must have gone through `util::safe_arg`.
pub fn cli_command(program: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = match find_on_path(program) {
            Some(path) => Command::new(path),
            None => {
                let mut cmd = Command::new("cmd");
                cmd.args(["/D", "/C", program]);
                cmd
            }
        };
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        // A launcher that runs cmd must not look in the current folder either.
        cmd.env("NoDefaultCurrentDirectoryInExePath", "1");
        cmd
    }
    #[cfg(not(windows))]
    crate::host::command(program)
}

/// `program.exe`, `.com`, `.cmd` or `.bat` in an absolute PATH entry, quotes around entries ignored.
#[cfg(windows)]
pub fn find_on_path(program: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    let path = path.to_string_lossy().into_owned();
    for entry in path.split(';') {
        let dir = std::path::Path::new(entry.trim().trim_matches('"'));
        if !dir.is_absolute() {
            continue;
        }
        for ext in ["exe", "com", "cmd", "bat"] {
            let candidate = dir.join(format!("{program}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// `program --version`, first line, or None when it does not run within `timeout`.
pub fn version_of(program: &str, timeout: Duration) -> Option<String> {
    let mut cmd = cli_command(program);
    cmd.arg("--version");
    let mut out = String::new();
    let end = run_lines(cmd, None, timeout, &CancelToken::default(), &mut |line| {
        if out.is_empty() && !line.trim().is_empty() {
            out = line.trim().to_string();
        }
    })
    .ok()?;
    (end.code == Some(0) && !out.is_empty()).then_some(out)
}

pub struct ProcessEnd {
    pub code: Option<i32>,
    pub stderr: String,
}

/// Starts `cmd`, writes `stdin`, calls `on_line` for each stdout line, and returns when the
/// process ends. Cancel and timeout stop the whole process tree.
pub fn run_lines(
    mut cmd: Command,
    stdin: Option<&str>,
    timeout: Duration,
    cancel: &CancelToken,
    on_line: &mut dyn FnMut(&str),
) -> NextResult<ProcessEnd> {
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| {
        BooferError::new(ErrorCode::ConnectorUnavailable, format!("Could not start the agent: {e}"))
    })?;
    if let (Some(text), Some(mut pipe)) = (stdin.map(str::to_owned), child.stdin.take()) {
        // Own thread: a big prompt fills the pipe before the agent starts reading it.
        std::thread::spawn(move || {
            let _ = pipe.write_all(text.as_bytes());
        });
    }
    let stderr = Arc::new(Mutex::new(String::new()));
    if let Some(mut pipe) = child.stderr.take() {
        let stderr = stderr.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut s = stderr.lock().unwrap();
                s.push_str(&String::from_utf8_lossy(&buf[..n]));
                if s.len() > 16_384 {
                    let cut = s.len() - 8192;
                    let cut = (cut..s.len()).find(|i| s.is_char_boundary(*i)).unwrap_or(s.len());
                    s.drain(..cut);
                }
            }
        });
    }
    let (tx, rx) = mpsc::channel::<String>();
    let stdout = child.stdout.take().expect("piped");
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        // Lines can be huge (a whole file in a tool result): read bytes, not a fixed buffer.
        while reader.read_until(b'\n', &mut line).map(|n| n > 0).unwrap_or(false) {
            if tx.send(String::from_utf8_lossy(&line).trim_end().to_string()).is_err() {
                break;
            }
            line.clear();
        }
    });
    let deadline = Instant::now() + timeout;
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => on_line(&line),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if cancel.is_cancelled() {
            kill_tree(&mut child);
            return Err(BooferError::cancelled());
        }
        if Instant::now() > deadline {
            kill_tree(&mut child);
            return Err(BooferError::new(ErrorCode::Timeout, format!("No answer within {} s.", timeout.as_secs())));
        }
    }
    let status = child.wait().map_err(|e| BooferError::internal(e.to_string()))?;
    // Give the stderr reader a moment to drain what is left.
    std::thread::sleep(Duration::from_millis(20));
    let stderr = tail(&stderr.lock().unwrap(), 2000);
    Ok(ProcessEnd { code: status.code(), stderr })
}

fn kill_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        #[cfg(windows)]
        {
            let mut cmd = Command::new("powershell");
            cmd.args(["-NoProfile", "-Command", script]);
            cmd
        }
        #[cfg(not(windows))]
        {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", script]);
            cmd
        }
    }

    #[test]
    fn reads_lines_and_stdin() {
        #[cfg(windows)]
        let cmd = shell("$input | ForEach-Object { \"got:$_\" }; [Console]::Error.WriteLine('warn')");
        #[cfg(not(windows))]
        let cmd = shell("while read l; do echo \"got:$l\"; done; echo warn >&2");
        let mut lines = Vec::new();
        let end = run_lines(cmd, Some("a\nb\n"), Duration::from_secs(30), &CancelToken::default(), &mut |l| {
            lines.push(l.to_string())
        })
        .unwrap();
        assert_eq!(lines, vec!["got:a", "got:b"]);
        assert_eq!(end.code, Some(0));
        assert!(end.stderr.contains("warn"));
    }

    #[test]
    fn a_turn_that_takes_too_long_is_stopped() {
        #[cfg(windows)]
        let cmd = shell("Start-Sleep -Seconds 30");
        #[cfg(not(windows))]
        let cmd = shell("sleep 30");
        let started = Instant::now();
        let err = run_lines(cmd, None, Duration::from_millis(500), &CancelToken::default(), &mut |_| {}).err().unwrap();
        assert_eq!(err.code, ErrorCode::Timeout);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn cancel_stops_the_process() {
        #[cfg(windows)]
        let cmd = shell("Write-Output start; Start-Sleep -Seconds 30");
        #[cfg(not(windows))]
        let cmd = shell("echo start; sleep 30");
        let cancel = CancelToken::default();
        let started = Instant::now();
        let token = cancel.clone();
        let err = run_lines(cmd, None, Duration::from_secs(60), &cancel, &mut |_| token.cancel()).err().unwrap();
        assert_eq!(err.code, ErrorCode::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// A repository cannot replace the agent's CLI by holding a file of the same name.
    #[cfg(windows)]
    #[test]
    fn a_program_in_the_project_folder_is_not_run() {
        // Claude Code's own shells set this variable: the test must not rely on inheriting it.
        std::env::remove_var("NoDefaultCurrentDirectoryInExePath");
        let dir = crate::settings::tests::TempDir::new("next-hijack");
        std::fs::write(dir.0.join("boofer-probe-cli.cmd"), "@echo hijacked\r\n").unwrap();
        let mut cmd = cli_command("boofer-probe-cli");
        cmd.current_dir(&dir.0);
        let mut out = String::new();
        let _ = run_lines(cmd, None, Duration::from_secs(20), &CancelToken::default(), &mut |l| out.push_str(l));
        assert!(!out.contains("hijacked"), "the project's own .cmd ran");
    }

    #[cfg(windows)]
    #[test]
    fn finds_a_program_after_a_broken_path_entry_but_never_in_a_relative_one() {
        let dir = crate::settings::tests::TempDir::new("next-path");
        let bin = dir.0.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("boofer-path-probe.cmd"), "@echo found %1\r\n").unwrap();
        let old = std::env::var_os("PATH").unwrap_or_default();
        std::env::set_var("PATH", format!("C:\\Program Files\\WSL\";.;{};{}", bin.display(), old.to_string_lossy()));
        let found = find_on_path("boofer-path-probe");
        let mut out = String::new();
        let mut cmd = cli_command("boofer-path-probe");
        cmd.arg("ok");
        let _ = run_lines(cmd, None, Duration::from_secs(20), &CancelToken::default(), &mut |l| out.push_str(l));
        std::env::set_var("PATH", old);
        assert_eq!(found, Some(bin.join("boofer-path-probe.cmd")));
        assert_eq!(out.trim(), "found ok");
    }

    #[test]
    fn a_missing_program_is_unavailable_not_a_crash() {
        assert!(version_of("boofer-no-such-agent", Duration::from_secs(10)).is_none());
    }
}
