//! User-facing messages and the technical log.
//!
//! The rule for this file: the user sees a sentence that tells them what to do
//! next, never a stack trace or an OS error code. The technical detail goes to
//! a log file next to the configuration.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Human-readable message for a failure the user can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    NoNetwork,
    DataDownloadFailed,
    DataUnreadable,
    HotkeyUnavailable,
    AlreadyRunning,
}

impl Problem {
    /// The sentence shown in the window.
    pub fn message(self) -> &'static str {
        match self {
            Problem::NoNetwork => "No internet connection.",
            Problem::DataDownloadFailed => "Could not download game data. Try again.",
            Problem::DataUnreadable => "Game data could not be read. Try again.",
            Problem::HotkeyUnavailable => {
                "The hotkey could not be registered. Another program may be using it."
            }
            Problem::AlreadyRunning => {
                "poe2-pricecheck is already running. Look for it in the tray."
            }
        }
    }

    /// One-line hint under the message, when there is a useful one.
    pub fn hint(self) -> Option<&'static str> {
        match self {
            Problem::NoNetwork => Some("Check the connection, then press Retry."),
            Problem::DataDownloadFailed => Some("First launch needs an internet connection."),
            Problem::DataUnreadable => {
                Some("Press Retry; if it keeps failing, delete the data folder.")
            }
            Problem::HotkeyUnavailable => Some("Change hotkey.key in config.toml and restart."),
            Problem::AlreadyRunning => None,
        }
    }
}

/// One rate limit wait, attributed to the rule that caused it.
///
/// Format, on one line so it greps:
///   wait search window-full 5/5@10s free_in=9.4s unseen=5 policy=trade-search-request-limit
pub fn log_wait(which: &str, w: &crate::governor::Wait) {
    log(&format_wait(which, w));
}

/// The line `log_wait` writes. Separate so a test can check it without
/// touching the log file.
pub fn format_wait(which: &str, w: &crate::governor::Wait) -> String {
    let kind = match w.kind {
        crate::governor::WaitKind::Penalty => "penalty",
        crate::governor::WaitKind::WindowFull => "window-full",
    };
    let rule = match &w.rule {
        Some(r) => format!("{}/{}@{}s", r.used, r.max, r.window_secs),
        None => "-".to_string(),
    };
    format!(
        "wait {} {} {} free_in={:.1}s unseen={} policy={}",
        which,
        kind,
        rule,
        w.free_in.as_secs_f64(),
        w.unseen_hits,
        w.policy
    )
}

/// Technical detail for the log, keyed by the same problems.
pub fn log_origin(problem: Problem, detail: &str) {
    log(&format!("{problem:?}: {detail}"));
}

fn timestamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    now.to_string()
}

/// Log file path: the same directory as config.toml.
pub fn log_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("dev", "poe2pricecheck", "poe2-pricecheck")
        .map(|p| p.config_dir().join("pricecheck.log"))
}

/// Appends one line. Logging never fails the caller: a missing log file is not
/// worth an error path in the middle of a price check.
pub fn log(message: &str) {
    // A test must not write into the log of the copy the user is running.
    // Measured 2026-12-13: the lifetime tests put forty `hotkey listener
    // survived: boom` lines into the live log, and the log is the only evidence
    // for "the panel stopped opening". Tests that need to see a line use
    // `capture_into` instead.
    if cfg!(test) {
        return;
    }
    if let Some(p) = log_path() {
        append(&p, message);
    }
}

/// Appends to a chosen file, for tests that want to assert on what was logged.
pub fn append_for_test(path: &Path, message: &str) {
    append(path, message);
}

pub fn append(path: &Path, message: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "[{}] {}", timestamp(), message);
    }
}

/// Keeps the log from growing without limit: rewrites it to its last `keep`
/// lines once it passes `max_bytes`.
pub fn trim(path: &Path, max_bytes: u64, keep: usize) {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size <= max_bytes {
        return;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let lines: Vec<&str> = text.lines().collect();
    let tail = &lines[lines.len().saturating_sub(keep)..];
    let _ = std::fs::write(path, format!("{}\n", tail.join("\n")));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_problem_has_a_sentence_ending_in_a_period() {
        for p in [
            Problem::NoNetwork,
            Problem::DataDownloadFailed,
            Problem::DataUnreadable,
            Problem::HotkeyUnavailable,
            Problem::AlreadyRunning,
        ] {
            let m = p.message();
            assert!(!m.is_empty(), "{p:?} has no message");
            assert!(
                m.ends_with('.'),
                "{p:?} message does not end in a period: {m}"
            );
            // No technical noise in front of the user.
            for bad in ["errno", "0x", "panic", "expect(", "unwrap"] {
                assert!(!m.contains(bad), "{p:?} leaks {bad}: {m}");
            }
        }
    }

    #[test]
    fn a_wait_line_names_the_rule_that_caused_it() {
        use crate::governor::{Wait, WaitKind};
        use crate::ratelimit::Rule;
        use std::time::Duration;

        let w = Wait {
            policy: "trade-search-request-limit".into(),
            kind: WaitKind::WindowFull,
            rule: Some(Rule {
                max: 5,
                window_secs: 10,
                penalty_secs: 60,
                used: 5,
                active_penalty_secs: 0,
            }),
            free_in: Duration::from_millis(9400),
            unseen_hits: 5,
        };
        let line = format_wait("search", &w);
        assert!(
            line.starts_with("wait search window-full 5/5@10s"),
            "{line}"
        );
        assert!(line.contains("free_in=9.4s"), "{line}");
        assert!(line.contains("unseen=5"), "{line}");
        assert!(line.contains("policy=trade-search-request-limit"), "{line}");
        // One line, so a grep over the log finds every wait.
        assert!(!line.contains('\n'), "{line}");
    }

    #[test]
    fn a_penalty_line_has_no_rule_to_name() {
        use crate::governor::{Wait, WaitKind};
        use std::time::Duration;

        let w = Wait {
            policy: "trade-search-request-limit".into(),
            kind: WaitKind::Penalty,
            rule: None,
            free_in: Duration::from_secs(509),
            unseen_hits: 0,
        };
        let line = format_wait("search", &w);
        assert!(
            line.contains("wait search penalty - free_in=509.0s"),
            "{line}"
        );
    }

    #[test]
    fn trimming_keeps_the_last_lines() {
        let mut p = std::env::temp_dir();
        p.push(format!("poe2pc-log-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&p);
        for i in 0..100 {
            append(&p, &format!("line {i}"));
        }
        trim(&p, 100, 5);
        let text = std::fs::read_to_string(&p).unwrap();
        assert_eq!(text.lines().count(), 5);
        assert!(text.contains("line 99"));
        let _ = std::fs::remove_file(&p);
    }
}

#[cfg(test)]
mod test_isolation {
    use super::*;

    /// The log is the only evidence a user can hand over when the panel stops
    /// opening. A test run must not write into it: measured 2026-12-13, a test
    /// put forty lines of made-up "hotkey listener survived: boom" into the
    /// live log and buried the real open/close history underneath.
    #[test]
    fn a_test_does_not_write_into_the_live_log() {
        let Some(path) = log_path() else {
            return; // no config dir in this environment: nothing to protect
        };
        let before = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        log("this line must never reach the user's log");
        let after = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        assert_eq!(
            before,
            after,
            "a test wrote {} bytes into {}",
            after - before,
            path.display()
        );
    }

    /// The writer itself still works, which is what the other tests rely on.
    #[test]
    fn the_writer_appends_what_it_is_given() {
        let dir = std::env::temp_dir().join(format!("diag-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.log");
        let _ = std::fs::remove_file(&path);
        append_for_test(&path, "first");
        append_for_test(&path, "second");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("first") && text.contains("second"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
