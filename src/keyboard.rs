//! Sending the game's own copy shortcut.
//!
//! The tool never reads game memory, never hooks the game process and never
//! listens to packets. The only channel into the game is the shortcut the game
//! already provides: `Ctrl+Alt+C` copies the item under the cursor to the
//! clipboard in the advanced format. This module types that shortcut.
//!
//! One press produces one game action. There is no retry loop, no macro chain
//! and no fallback second shortcut: if the key sequence fails, the caller sees
//! an error rather than a silently repeated keystroke.

use crate::error::{Error, Result};

/// Sends one `Ctrl+Alt+C` press.
///
/// The keys are pressed in order and released in reverse. The whole sequence
/// is a single burst; there is no sleep between down and up because the game
/// samples modifiers when it receives the final key.
pub fn send_copy_shortcut() -> Result<()> {
    platform::send_ctrl_alt_c()
}

/// How many times the application has put text on the clipboard through this
/// module. Used by the capture module to know whether a clipboard change can be
/// its own.
pub fn own_writes() -> u64 {
    platform::own_writes()
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_C, VK_CONTROL, VK_MENU,
    };

    static WRITES: AtomicU64 = AtomicU64::new(0);

    pub fn own_writes() -> u64 {
        WRITES.load(Ordering::Relaxed)
    }

    fn key(vk: u16, up: bool) -> INPUT {
        let mut inp: INPUT = unsafe { std::mem::zeroed() };
        inp.r#type = INPUT_KEYBOARD;
        inp.Anonymous.ki = KEYBDINPUT {
            wVk: vk,
            wScan: 0,
            dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
            time: 0,
            dwExtraInfo: 0,
        };
        inp
    }

    pub fn send_ctrl_alt_c() -> Result<()> {
        // Ctrl down, Alt down, C down, C up, Alt up, Ctrl up: one chord.
        let seq = [
            key(VK_CONTROL, false),
            key(VK_MENU, false),
            key(VK_C, false),
            key(VK_C, true),
            key(VK_MENU, true),
            key(VK_CONTROL, true),
        ];
        let sent = unsafe {
            SendInput(
                seq.len() as u32,
                seq.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent as usize != seq.len() {
            return Err(Error::Input(format!(
                "SendInput accepted {sent} of {} events",
                seq.len()
            )));
        }
        // The game copies to the clipboard; that is the game's write, not ours,
        // so the counter is not advanced here. It exists for `set_clipboard`.
        Ok(())
    }

    /// Records that this application wrote to the clipboard.
    pub fn record_write() {
        WRITES.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn own_writes() -> u64 {
        0
    }

    pub fn send_ctrl_alt_c() -> Result<()> {
        Err(Error::Input(
            "sending the copy shortcut is only implemented on Windows".into(),
        ))
    }
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub fn record_write() {}

#[cfg(windows)]
pub use platform::record_write;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_is_unimplemented_off_windows() {
        let r = send_copy_shortcut();
        if cfg!(windows) {
            // On Windows this cannot be asserted: it would type into whatever
            // window has focus. The Windows path is exercised by `capture`.
            return;
        }
        assert!(r.is_err());
        let msg = r.unwrap_err().to_string();
        assert!(msg.contains("only implemented on Windows"), "{msg}");
    }
}
