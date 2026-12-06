//! Windows extended styles eframe cannot express, and the one Win32 call the
//! event loop needs to exit.
//!
//! `WS_EX_TOOLWINDOW` is what keeps a window out of Alt+Tab as well as the
//! taskbar. egui's `ViewportBuilder::with_taskbar(false)` only reaches winit's
//! `set_skip_taskbar`, which removes the taskbar button through `ITaskbarList`
//! and leaves the window in the switcher.
//!
//! The style has to go on after the window exists. egui does not expose a
//! viewport's native handle, so there are two ways in: the handle eframe hands
//! to the app creator (`apply_root`), and a process-wide enumeration for the
//! panels eframe creates later (`apply`).

/// What one pass changed and what it looked at. Logged verbatim: a pass that
/// changed nothing is the interesting case, and "0" alone does not say whether
/// no window was found or the search ran in the wrong place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Report {
    pub applied: usize,
    /// Top-level windows of this process that the pass saw.
    pub seen: usize,
    /// Of those, the ones that were not visible yet. eframe keeps the root
    /// window hidden until it has painted once, which is why the first pass on
    /// a launch sees a hidden window.
    pub hidden: usize,
}

impl Report {
    pub fn line(&self) -> String {
        format!(
            "applied to {} of {} window(s) ({} hidden)",
            self.applied, self.seen, self.hidden
        )
    }
}

/// Marks the window with this handle as a tool window.
///
/// This is the reliable route for the root window: the handle comes straight
/// from `CreationContext`, so there is nothing to search for and no visibility
/// test to fail.
#[cfg(windows)]
pub fn apply_root(hwnd: isize) -> Report {
    use windows_sys::Win32::Foundation::{HWND, TRUE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, IsWindow, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE,
        SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    let hwnd = hwnd as HWND;
    if hwnd.is_null() || unsafe { IsWindow(hwnd) } != TRUE {
        return Report::default();
    }
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let new = (ex | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
    if new == ex {
        return Report {
            applied: 0,
            seen: 1,
            hidden: 0,
        };
    }
    unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new as isize) };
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
    Report {
        applied: 1,
        seen: 1,
        hidden: 0,
    }
}

#[cfg(not(windows))]
pub fn apply_root(_hwnd: isize) -> Report {
    Report::default()
}

/// Marks every top-level window of this process as a tool window.
///
/// Used for the panels, which are created by eframe after the root and whose
/// handles are not exposed anywhere. The application owns no other windows, so
/// this cannot reach anything it should not.
///
/// Invisible windows are included on purpose. The first version skipped them
/// and logged "applied to 0 window(s)" on every Windows launch, because the
/// root window is still hidden at that moment.
#[cfg(windows)]
pub fn apply() -> Report {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, TRUE};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetParent, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindowVisible,
        SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    struct Ctx {
        pid: u32,
        report: Report,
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
        // Owned windows belong to a top-level one, which is visited separately.
        if !unsafe { GetParent(hwnd) }.is_null() {
            return TRUE;
        }
        ctx.report.seen += 1;
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            ctx.report.hidden += 1;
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
        ctx.report.applied += 1;
        TRUE
    }

    let mut ctx = Ctx {
        pid: unsafe { GetCurrentProcessId() },
        report: Report::default(),
    };
    // SAFETY: the callback only touches `ctx`, and `EnumWindows` returns before
    // `ctx` is read again.
    unsafe { EnumWindows(Some(visit), &mut ctx as *mut Ctx as LPARAM) };
    ctx.report
}

#[cfg(not(windows))]
pub fn apply() -> Report {
    Report::default()
}

/// Moves the window to the foreground, over a borderless game window.
///
/// `WS_EX_TOPMOST` (which `with_always_on_top` sets) puts the panel above other
/// windows in the z-order but does not give it focus, and a game that is
/// running in the foreground keeps it. Measured need: the panel opened behind a
/// fullscreen-windowed game.
#[cfg(windows)]
pub fn bring_to_front(hwnd: isize) -> bool {
    use windows_sys::Win32::Foundation::{HWND, TRUE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsWindow, SetForegroundWindow, SetWindowPos, HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE,
        SWP_SHOWWINDOW,
    };

    let hwnd = hwnd as HWND;
    if hwnd.is_null() || unsafe { IsWindow(hwnd) } != TRUE {
        return false;
    }
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        SetForegroundWindow(hwnd) != 0
    }
}

#[cfg(not(windows))]
pub fn bring_to_front(_hwnd: isize) -> bool {
    false
}

/// Posts `WM_CLOSE` to the window: the native path out of the event loop.
///
/// This is a second route, not a replacement. Measured on macOS 2026-12-11:
/// `ViewportCommand::Close` *does* end the loop one frame later, because
/// egui-winit stores the close as a viewport event and eframe reads it from the
/// next frame's `raw_input`. The Windows launch that reported "Quit does
/// nothing" therefore cannot be explained by the command being a dead end, and
/// this call is issued alongside it so the log can tell the two apart:
///
/// * "tray quit clicked" but no "shutting down" -> the flag was never read, so
///   the problem is the frame, not the close;
/// * both lines and the process still alive -> the close itself is the problem.
#[cfg(windows)]
pub fn post_close(hwnd: isize) -> bool {
    use windows_sys::Win32::Foundation::{HWND, TRUE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW, WM_CLOSE};

    let hwnd = hwnd as HWND;
    if hwnd.is_null() || unsafe { IsWindow(hwnd) } != TRUE {
        return false;
    }
    unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0 }
}

#[cfg(not(windows))]
pub fn post_close(_hwnd: isize) -> bool {
    false
}

/// The handle of the panel window, for the "bring it to the front" call.
///
/// eframe gives no handle per viewport, so the window is identified by shape:
/// the root window is 1x1 and off screen, and everything else this process owns
/// is a panel. Returns the widest visible top-level window that is not the root.
#[cfg(windows)]
pub fn find_panel(root: isize) -> Option<isize> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, TRUE};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetParent, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
    };

    struct Ctx {
        pid: u32,
        root: isize,
        best: Option<(i32, isize)>,
    }

    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the `&mut Ctx` handed to `EnumWindows` below.
        let ctx = unsafe { &mut *(lparam as *mut Ctx) };
        if hwnd as isize == ctx.root {
            return TRUE;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid != ctx.pid {
            return TRUE;
        }
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return TRUE;
        }
        if !unsafe { GetParent(hwnd) }.is_null() {
            return TRUE;
        }
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if unsafe { GetWindowRect(hwnd, &mut r) } == 0 {
            return TRUE;
        }
        let width = r.right - r.left;
        // A panel is at least a hundred points wide; the root is one pixel.
        if width < 100 {
            return TRUE;
        }
        if ctx.best.map(|(w, _)| width > w).unwrap_or(true) {
            ctx.best = Some((width, hwnd as isize));
        }
        TRUE
    }

    let mut ctx = Ctx {
        pid: unsafe { GetCurrentProcessId() },
        root,
        best: None,
    };
    // SAFETY: the callback only touches `ctx`, which outlives the call.
    unsafe { EnumWindows(Some(visit), &mut ctx as *mut Ctx as LPARAM) };
    ctx.best.map(|(_, h)| h)
}

#[cfg(not(windows))]
pub fn find_panel(_root: isize) -> Option<isize> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_is_a_no_op_off_windows() {
        if cfg!(windows) {
            return;
        }
        assert_eq!(apply(), Report::default());
        assert_eq!(apply_root(0), Report::default());
        assert!(!post_close(0));
        assert!(!bring_to_front(0));
        assert_eq!(find_panel(0), None);
    }

    /// The log line has to name all three numbers: "0" on its own is what made
    /// the Windows log useless.
    #[test]
    fn the_report_line_names_every_count() {
        let line = Report {
            applied: 1,
            seen: 2,
            hidden: 1,
        }
        .line();
        assert_eq!(line, "applied to 1 of 2 window(s) (1 hidden)");
        assert!(Report::default().line().contains("applied to 0 of 0"));
    }
}
