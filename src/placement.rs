//! Where the price panel appears, and what happens when the user moves it.
//!
//! Measured 2026-12-12 from a Windows log: the panel opened next to the cursor
//! and landed half off a second monitor. The cursor rule was wrong for the way
//! the tool is actually used — the user looks at the same corner of the same
//! screen all evening, and a panel that moves with the mouse has to be found
//! again every press.
//!
//! The rule now:
//!
//! * a remembered position wins, if it still fits on a monitor;
//! * otherwise the first free spot in the middle of the primary work area;
//! * a user who drags the panel gets that spot remembered;
//! * the panel is always fully on one monitor, so a card that moved, a
//!   resolution change or an unplugged display cannot hide it.
//!
//! Everything here is arithmetic on rectangles: no Win32, no egui. The Windows
//! monitor query is `monitors()`, and the tests below cover the arithmetic.

/// A monitor's work area, in the same units the window position uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Screen {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    /// Whether a rectangle of `size` at `(x, y)` fits entirely inside.
    pub fn holds(&self, x: f32, y: f32, size: (f32, f32)) -> bool {
        x >= self.x && y >= self.y && x + size.0 <= self.right() && y + size.1 <= self.bottom()
    }
}

/// Every monitor's work area, primary first.
///
/// The primary screen comes first because the game is usually on it and the
/// default position is meant to land there. On a platform that cannot answer,
/// the list is empty and the caller falls back to "no constraint".
#[cfg(windows)]
pub fn monitors() -> Vec<Screen> {
    use windows_sys::Win32::Foundation::{BOOL, LPARAM, RECT, TRUE};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };

    /// `MONITORINFOF_PRIMARY` from `winuser.h`. windows-sys 0.59 does not export
    /// it under `Graphics::Gdi`, so the documented value is spelled out here
    /// rather than dropping the "primary first" ordering.
    const MONITORINFOF_PRIMARY: u32 = 1;

    struct Ctx {
        primary: Option<Screen>,
        all: Vec<Screen>,
    }

    unsafe extern "system" fn visit(
        mon: HMONITOR,
        _hdc: HDC,
        _clip: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        // SAFETY: `data` is the `&mut Ctx` passed to `EnumDisplayMonitors`, and
        // it outlives the call.
        let ctx = unsafe { &mut *(data as *mut Ctx) };
        let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(mon, &mut info) } == 0 {
            return TRUE;
        }
        // The work area, not the full screen: the taskbar is not usable space.
        let r = info.rcWork;
        let s = Screen {
            x: r.left as f32,
            y: r.top as f32,
            w: (r.right - r.left) as f32,
            h: (r.bottom - r.top) as f32,
        };
        if info.dwFlags & MONITORINFOF_PRIMARY != 0 {
            ctx.primary = Some(s);
        }
        ctx.all.push(s);
        TRUE
    }

    let mut ctx = Ctx {
        primary: None,
        all: Vec::new(),
    };
    // SAFETY: the callback only touches `ctx`, which outlives the call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(visit),
            &mut ctx as *mut Ctx as LPARAM,
        )
    };
    let primary = ctx.primary;
    let mut all = ctx.all;
    if let Some(p) = primary {
        all.retain(|s| *s != p);
        all.insert(0, p);
    }
    all
}

#[cfg(not(windows))]
pub fn monitors() -> Vec<Screen> {
    Vec::new()
}

/// Distance from the top-left of the work area, as a share of its size. The
/// default position is "slightly right of centre", which clears the character
/// and leaves the inventory visible.
const CENTRE_BIAS: f32 = 0.5;

/// A position that keeps `size` fully on one monitor.
///
/// `want` is honoured when it fits somewhere. Otherwise the position is pulled
/// into the nearest monitor that can hold the panel, so a card that was
/// remembered from a larger screen still opens on screen. With no monitor
/// information (`screens` empty) `want` is returned unchanged: guessing a size
/// for the screen would be worse than trusting the window manager.
pub fn clamp_to_screen(want: (f32, f32), size: (f32, f32), screens: &[Screen]) -> (f32, f32) {
    if screens.is_empty() {
        return want;
    }
    if screens.iter().any(|s| s.holds(want.0, want.1, size)) {
        return want;
    }

    // Nearest monitor by the distance between rectangle centres.
    let cx = want.0 + size.0 / 2.0;
    let cy = want.1 + size.1 / 2.0;
    let nearest = screens
        .iter()
        .min_by(|a, b| {
            let da = (a.x + a.w / 2.0 - cx).abs() + (a.y + a.h / 2.0 - cy).abs();
            let db = (b.x + b.w / 2.0 - cx).abs() + (b.y + b.h / 2.0 - cy).abs();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .copied()
        .unwrap_or(screens[0]);

    // Into that monitor, keeping as much of the requested corner as possible.
    // A panel wider or taller than the monitor is pinned to its top-left
    // corner rather than pushed off the other side.
    let x = want
        .0
        .clamp(nearest.x, (nearest.right() - size.0).max(nearest.x));
    let y = want
        .1
        .clamp(nearest.y, (nearest.bottom() - size.1).max(nearest.y));
    (x, y)
}

/// The position to open at: the remembered one when it is usable, else the
/// middle of the primary monitor.
pub fn open_at(remembered: Option<(f32, f32)>, size: (f32, f32), screens: &[Screen]) -> (f32, f32) {
    let want = match remembered {
        Some(p) => p,
        None => centre_of(screens, size),
    };
    clamp_to_screen(want, size, screens)
}

/// The position a window opens at when it is opened from a menu rather than by
/// the hotkey. Identical rule to [`open_at`], under a name that says which
/// caller it is for: a remembered spot wins, otherwise the middle of the screen.
pub fn first_open(
    remembered: Option<(f32, f32)>,
    size: (f32, f32),
    screens: &[Screen],
) -> (f32, f32) {
    open_at(remembered, size, screens)
}

/// The default spot: horizontally centred on the primary work area and a
/// little above the vertical middle, which is where an item tooltip is not.
fn centre_of(screens: &[Screen], size: (f32, f32)) -> (f32, f32) {
    let Some(s) = screens.first() else {
        return (0.0, 0.0);
    };
    let x = s.x + (s.w - size.0) * CENTRE_BIAS;
    let y = s.y + (s.h - size.1) * 0.35;
    (x, y)
}

/// Whether a window has been dragged far enough to be worth writing down.
///
/// The panel is drawn every frame; saving on every pixel of a drag would write
/// the settings file sixty times a second.
pub fn moved_enough(from: (f32, f32), to: (f32, f32)) -> bool {
    const TOLERANCE: f32 = 4.0;
    (from.0 - to.0).abs() > TOLERANCE || (from.1 - to.1).abs() > TOLERANCE
}

#[cfg(test)]
mod tests {
    use super::*;

    const FHD: Screen = Screen {
        x: 0.0,
        y: 0.0,
        w: 1920.0,
        h: 1040.0,
    };

    /// A second monitor to the left, the layout that produced the bug.
    const LEFT: Screen = Screen {
        x: -1920.0,
        y: 0.0,
        w: 1920.0,
        h: 1040.0,
    };

    const PANEL: (f32, f32) = (520.0, 620.0);

    #[test]
    fn a_remembered_position_that_fits_is_kept() {
        let got = open_at(Some((700.0, 300.0)), PANEL, &[FHD, LEFT]);
        assert_eq!(got, (700.0, 300.0));
    }

    #[test]
    fn the_default_lands_in_the_middle_of_the_primary_screen() {
        let (x, y) = open_at(None, PANEL, &[FHD, LEFT]);
        assert!(x > 400.0 && x < 1200.0, "not centred: {x}");
        assert!(y > 100.0 && y < 600.0, "not in the upper half: {y}");
        assert!(FHD.holds(x, y, PANEL), "off screen: {x},{y}");
    }

    /// The measured bug: the panel opened half off the left monitor. A
    /// remembered position from a monitor that is no longer there must not
    /// leave the panel outside every screen.
    #[test]
    fn a_position_from_a_missing_monitor_is_pulled_back() {
        let gone = Some((3000.0, 200.0));
        let got = open_at(gone, PANEL, &[FHD, LEFT]);
        assert!(
            [FHD, LEFT].iter().any(|s| s.holds(got.0, got.1, PANEL)),
            "{got:?} is on no monitor"
        );
    }

    #[test]
    fn a_negative_position_is_pulled_into_the_left_monitor() {
        // Still valid when the left monitor exists, so it must not move.
        let got = clamp_to_screen((-1500.0, 200.0), PANEL, &[FHD, LEFT]);
        assert_eq!(got, (-1500.0, 200.0));
        // With only the primary screen it has to come back.
        let got = clamp_to_screen((-1500.0, 200.0), PANEL, &[FHD]);
        assert!(FHD.holds(got.0, got.1, PANEL), "{got:?} is off screen");
    }

    #[test]
    fn a_resolution_change_that_shrinks_the_screen_still_fits() {
        let small = Screen {
            x: 0.0,
            y: 0.0,
            w: 1280.0,
            h: 720.0,
        };
        let got = clamp_to_screen((1700.0, 900.0), (520.0, 620.0), &[small]);
        assert!(small.holds(got.0, got.1, (520.0, 620.0)), "{got:?}");
    }

    #[test]
    fn a_panel_bigger_than_the_screen_pins_to_the_corner() {
        let tiny = Screen {
            x: 10.0,
            y: 20.0,
            w: 300.0,
            h: 200.0,
        };
        let got = clamp_to_screen((500.0, 500.0), PANEL, &[tiny]);
        assert_eq!(got, (10.0, 20.0), "the top-left corner is the safe spot");
    }

    #[test]
    fn without_monitor_information_nothing_moves() {
        assert_eq!(
            clamp_to_screen((1234.0, -400.0), PANEL, &[]),
            (1234.0, -400.0)
        );
    }

    #[test]
    fn a_small_nudge_is_not_worth_saving() {
        assert!(!moved_enough((100.0, 100.0), (102.0, 101.0)));
        assert!(moved_enough((100.0, 100.0), (100.0, 120.0)));
    }
}
