//! Windows extended styles eframe cannot express.
//!
//! `WS_EX_TOOLWINDOW` is what keeps a window out of Alt+Tab as well as the
//! taskbar. egui's `ViewportBuilder::with_taskbar(false)` only reaches winit's
//! `set_skip_taskbar`, which removes the taskbar button through `ITaskbarList`
//! and leaves the window in the switcher. Measured 2026-12-09: with
//! `with_taskbar(false)` alone the panel still appeared in Alt+Tab.
//!
//! The style has to go on after the window exists, and egui does not expose a
//! viewport's native handle, so the window is found by process id instead:
//! every visible top-level window belonging to this process gets the style.
//! The application has no other visible windows, so this cannot reach anything
//! it should not.

/// Marks every visible top-level window of this process as a tool window.
/// Returns how many were changed. Zero on every platform that is not Windows.
#[cfg(windows)]
pub fn apply() -> usize {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, TRUE};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetParent, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindowVisible,
        SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    struct Ctx {
        pid: u32,
        applied: usize,
    }

    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the `&mut Ctx` handed to `EnumWindows` below, and
        // it outlives the call.
        let ctx = unsafe { &mut *(lparam as *mut Ctx) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid != ctx.pid {
            return TRUE;
        }
        // A hidden window needs no style, and the hidden root window is the
        // normal case here.
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return TRUE;
        }
        // Owned windows belong to a top-level one, which is visited separately.
        if !unsafe { GetParent(hwnd) }.is_null() {
            return TRUE;
        }

        let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        if ex & WS_EX_TOOLWINDOW != 0 {
            return TRUE;
        }
        // `WS_EX_APPWINDOW` forces a taskbar button and would undo the style.
        let new = (ex | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
        unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new as isize) };
        // The change only reaches the window manager after a frame change.
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
            )
        };
        ctx.applied += 1;
        TRUE
    }

    let mut ctx = Ctx {
        pid: unsafe { GetCurrentProcessId() },
        applied: 0,
    };
    // SAFETY: the callback only touches `ctx`, and `EnumWindows` returns before
    // `ctx` is read again.
    unsafe { EnumWindows(Some(visit), &mut ctx as *mut Ctx as LPARAM) };
    ctx.applied
}

#[cfg(not(windows))]
pub fn apply() -> usize {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Off Windows this is a no-op, and saying so is the point: the caller
    /// logs the returned count, so a silent zero would look like a failure.
    #[test]
    fn apply_is_a_no_op_off_windows() {
        if cfg!(windows) {
            return;
        }
        assert_eq!(apply(), 0);
    }
}
