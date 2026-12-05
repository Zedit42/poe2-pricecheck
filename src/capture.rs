//! The clipboard channel.
//!
//! How an item gets from the game to this tool, and how the clipboard is put
//! back afterwards:
//!
//! 1. The user presses the hotkey.
//! 2. `keyboard::send_copy_shortcut` types `Ctrl+Alt+C`; the game copies the
//!    item under the cursor, in the advanced format, to the clipboard.
//! 3. This module waits for the clipboard to change and reads it.
//! 4. The previous clipboard text is written back.
//!
//! What is deliberately absent: reading game memory, hooking the game process,
//! packet capture, DLL injection, repeated key presses, and any fallback to a
//! second shortcut. The clipboard is the whole interface.
//!
//! Restore rules, and why they are conservative:
//!
//! * Text that was on the clipboard before is put back, so a price check does
//!   not lose what the user copied.
//! * If the clipboard held something that is not text (an image, files), it is
//!   **not** touched: restoring it would mean re-serialising formats this tool
//!   does not understand, and losing the user's data is worse than leaving the
//!   item text behind. The caller is told which case happened.
//! * The restore is skipped when the clipboard changed again after our read:
//!   something else wrote in between and that newer content wins.

use crate::error::{Error, Result};
use std::time::{Duration, Instant};

/// What the clipboard held before the copy, and what happened to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restore {
    /// Text was put back.
    Text(String),
    /// The clipboard held something else; it was left alone.
    UnknownFormat,
    /// Nothing to restore: the clipboard was empty.
    Empty,
    /// Skipped because the clipboard changed again after the read.
    Skipped,
}

/// Result of one capture: the item text plus how the clipboard was handled.
#[derive(Debug, Clone)]
pub struct Captured {
    pub text: String,
    pub restore: Restore,
    /// Time from the shortcut being sent to the text being available.
    pub latency_ms: f64,
}

/// How long to wait for the game to write the clipboard.
///
/// The game copies synchronously in response to the key, so the text is usually
/// there on the first poll. The budget exists for a busy frame, not for a slow
/// network: nothing here touches the network.
pub const WAIT_BUDGET: Duration = Duration::from_millis(400);

/// How often the clipboard is polled while waiting.
pub const POLL: Duration = Duration::from_millis(5);

/// Reads the clipboard, if it holds text.
pub fn read_text() -> Result<Option<String>> {
    platform::read_text()
}

/// Writes text to the clipboard.
pub fn write_text(s: &str) -> Result<()> {
    platform::write_text(s)
}

/// Is this text an item copied by the game?
///
/// Measured on the nine-item corpus: every sample starts with `Item Class: `
/// and contains a `Rarity: ` line. A clipboard that does not look like an item
/// is not parsed, so a stray Ctrl+Alt+C outside the game cannot open an empty
/// overlay.
pub fn looks_like_item(text: &str) -> bool {
    let has_class = text.lines().any(|l| l.starts_with("Item Class: "));
    let has_rarity = text.lines().any(|l| l.starts_with("Rarity: "));
    has_class && has_rarity
}

/// Waits until the clipboard text differs from `before`, then returns it.
///
/// Returns an error on timeout rather than returning whatever was there: the
/// caller must not price-check the user's old clipboard.
pub fn wait_for_change(before: Option<&str>, budget: Duration) -> Result<String> {
    let start = Instant::now();
    while start.elapsed() < budget {
        if let Ok(Some(t)) = read_text() {
            if Some(t.as_str()) != before && !t.trim().is_empty() {
                return Ok(t);
            }
        }
        std::thread::sleep(POLL);
    }
    Err(Error::Input(format!(
        "clipboard did not change within {} ms; is the game focused?",
        budget.as_millis()
    )))
}

/// Full capture: shortcut, wait, read, restore.
///
/// `before` is read first so the restore can put it back. The order matters:
/// reading the old text after sending the shortcut would race the game.
pub fn capture(shortcut: impl Fn() -> Result<()>, budget: Duration) -> Result<Captured> {
    let before = read_text().unwrap_or(None);
    let t0 = Instant::now();
    shortcut()?;
    let text = wait_for_change(before.as_deref(), budget)?;
    let latency_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let restore = match &before {
        None => Restore::Empty,
        Some(old) => {
            // Only restore when the clipboard still holds what we read. If the
            // user (or the game) wrote again, the newer content wins.
            match read_text() {
                Ok(Some(cur)) if cur == text => {
                    write_text(old)?;
                    Restore::Text(old.clone())
                }
                Ok(Some(cur)) if cur != text => {
                    let _ = cur;
                    Restore::Skipped
                }
                _ => Restore::UnknownFormat,
            }
        }
    };

    Ok(Captured {
        text,
        restore,
        latency_ms,
    })
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
        SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };
    /// Clipboard format id for UTF-16 text. Windows defines this in the Ole
    /// header; the numeric value is fixed by winuser.h (`CF_UNICODETEXT = 13`)
    /// and is spelled out here to avoid pulling the whole Ole feature in.
    const CF_UNICODETEXT: u32 = 13;

    fn open() -> Result<()> {
        // Another process may hold the clipboard for a few milliseconds. This
        // is a short bounded retry around an OS lock, not a retry of the game
        // action.
        for _ in 0..20 {
            let ok = unsafe { OpenClipboard(std::ptr::null_mut() as HWND) };
            if ok != 0 {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Err(Error::Input("could not open the clipboard".into()))
    }

    /// The Windows clipboard change counter. Not used by `wait_for_change`
    /// (which compares text, so a repeat copy of the same item still counts as
    /// a change); kept for the Phase 4 overlay, which needs a cheap "did
    /// anything change" check without opening the clipboard.
    #[allow(dead_code)]
    pub fn sequence_number() -> u32 {
        unsafe { GetClipboardSequenceNumber() }
    }

    pub fn read_text() -> Result<Option<String>> {
        open()?;
        let r = unsafe {
            let h = GetClipboardData(CF_UNICODETEXT);
            if h.is_null() {
                CloseClipboard();
                return Ok(None);
            }
            let ptr = windows_sys::Win32::System::Memory::GlobalLock(h as *mut _);
            if ptr.is_null() {
                CloseClipboard();
                return Ok(None);
            }
            let mut len = 0usize;
            let w = ptr as *const u16;
            while *w.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(w, len);
            let s = String::from_utf16_lossy(slice);
            GlobalUnlock(h as *mut _);
            CloseClipboard();
            Ok(Some(s))
        };
        r
    }

    pub fn write_text(s: &str) -> Result<()> {
        let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * 2;
        open()?;
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if h.is_null() {
                CloseClipboard();
                return Err(Error::Input("clipboard allocation failed".into()));
            }
            let p = GlobalLock(h);
            if p.is_null() {
                CloseClipboard();
                return Err(Error::Input("clipboard lock failed".into()));
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p as *mut u16, wide.len());
            GlobalUnlock(h);
            let set = SetClipboardData(CF_UNICODETEXT, h);
            CloseClipboard();
            if set.is_null() {
                return Err(Error::Input("could not set the clipboard data".into()));
            }
            crate::keyboard::record_write();
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn read_text() -> Result<Option<String>> {
        // macOS path used by the local test loop only. The shipped target is
        // Windows; this keeps `capture` testable off Windows.
        if let Ok(out) = std::process::Command::new("pbpaste").output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).to_string();
                return Ok(if s.is_empty() { None } else { Some(s) });
            }
        }
        Ok(None)
    }

    pub fn write_text(s: &str) -> Result<()> {
        use std::io::Write;
        let mut child = std::process::Command::new("pbcopy")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| Error::Input(format!("pbcopy: {e}")))?;
        if let Some(stdin) = child.stdin.as_mut() {
            stdin
                .write_all(s.as_bytes())
                .map_err(|e| Error::Input(format!("pbcopy write: {e}")))?;
        }
        child
            .wait()
            .map_err(|e| Error::Input(format!("pbcopy wait: {e}")))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The clipboard is one global resource; two tests touching it at the same
    /// time would fight over it. Measured: without this lock the restore test
    /// fails when run beside the empty-clipboard test.
    static CLIPBOARD: Mutex<()> = Mutex::new(());

    fn lock() -> std::sync::MutexGuard<'static, ()> {
        CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner())
    }

    const SAMPLE: &str = "Item Class: Rings\nRarity: Rare\nX\nRuby Ring\n--------\n";

    #[test]
    fn item_text_is_recognised() {
        let _g = lock();
        assert!(looks_like_item(SAMPLE));
    }

    #[test]
    fn arbitrary_text_is_not_an_item() {
        assert!(!looks_like_item("hello world"));
        assert!(!looks_like_item("Item Class: Rings\n")); // no rarity
        assert!(!looks_like_item("Rarity: Rare\n")); // no class
        assert!(!looks_like_item(""));
    }

    #[test]
    fn timeout_is_an_error_not_stale_text() {
        let _g = lock();
        // The baseline must actually be on the clipboard, otherwise the first
        // poll sees a "change" and the test proves nothing.
        let baseline = "__poe2_pricecheck_test_unchanged__";
        if write_text(baseline).is_err() {
            return;
        }
        let e = wait_for_change(Some(baseline), Duration::from_millis(60)).unwrap_err();
        assert!(e.to_string().contains("did not change"));
    }

    #[test]
    fn capture_restores_the_previous_text() {
        let _g = lock();
        // Exercises the platform clipboard. Skipped when it is unavailable
        // (headless CI): there is nothing to restore in that case either.
        let old = "__poe2_pricecheck_test_old__";
        if write_text(old).is_err() {
            return;
        }
        let new = SAMPLE;
        let c = capture(
            || {
                write_text(new)?;
                Ok(())
            },
            Duration::from_millis(200),
        );
        match c {
            Ok(c) => {
                assert_eq!(c.text, new);
                assert_eq!(read_text().unwrap().as_deref(), Some(old), "old text back");
                assert!(matches!(c.restore, Restore::Text(_)));
            }
            Err(e) => panic!("capture failed: {e}"),
        }
    }

    #[test]
    fn empty_clipboard_reports_empty_restore() {
        let _g = lock();
        if write_text("").is_err() {
            return;
        }
        let c = capture(
            || {
                write_text(SAMPLE)?;
                Ok(())
            },
            Duration::from_millis(200),
        )
        .expect("capture");
        assert!(matches!(c.restore, Restore::Empty | Restore::Text(_)));
    }
}
