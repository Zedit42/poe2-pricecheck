//! Where the mouse is, so the overlay can open next to it.
//!
//! The position is read once, at the moment the hotkey fires, and never
//! tracked: a price check is anchored where the user was looking, and a window
//! that follows the cursor afterwards is harder to read, not easier.

/// Cursor position in physical screen pixels, or `None` when the platform
/// cannot say. A `None` lets the overlay open at the window manager's default
/// position instead of guessing `(0, 0)`, which would be the top-left corner
/// of the primary screen on every multi-monitor setup.
#[cfg(windows)]
pub fn position() -> Option<(f32, f32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: `GetCursorPos` writes into a `POINT` this frame owns. It returns
    // zero on failure, which is checked before the value is read.
    let ok = unsafe { GetCursorPos(&mut p) };
    if ok == 0 {
        None
    } else {
        Some((p.x as f32, p.y as f32))
    }
}

#[cfg(not(windows))]
pub fn position() -> Option<(f32, f32)> {
    None
}

/// Top-left corner for an overlay of `size`, placed just below-right of the
/// cursor so the item's tooltip is not covered, and pulled back on screen when
/// the cursor is near an edge.
///
/// `screen` is the monitor size when it is known. Without it the placement is
/// still sane: the overlay is only moved when it would land in negative
/// coordinates.
pub fn place(pos: (f32, f32), size: (f32, f32), screen: Option<(f32, f32)>) -> (f32, f32) {
    const GAP: f32 = 18.0;
    let mut x = pos.0 + GAP;
    let mut y = pos.1 + GAP;

    if x < 0.0 {
        x = 0.0;
    }
    if y < 0.0 {
        y = 0.0;
    }
    if let Some((w, h)) = screen {
        if x + size.0 > w {
            // No room on the right: flip to the left of the cursor.
            x = (pos.0 - size.0 - GAP).max(0.0);
        }
        if y + size.1 > h {
            y = (h - size.1).max(0.0);
        }
    }
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overlay_opens_below_and_right_of_the_cursor() {
        let p = place((300.0, 200.0), (520.0, 640.0), Some((1920.0, 1080.0)));
        assert_eq!(p, (318.0, 218.0));
    }

    #[test]
    fn a_cursor_at_the_right_edge_flips_the_overlay_to_the_left() {
        let p = place((1800.0, 100.0), (520.0, 640.0), Some((1920.0, 1080.0)));
        assert!(p.0 < 1800.0, "the overlay would hang off the screen: {p:?}");
        assert!(p.0 + 520.0 <= 1920.0, "{p:?}");
    }

    #[test]
    fn a_cursor_at_the_bottom_edge_is_pulled_up() {
        let p = place((100.0, 1000.0), (520.0, 640.0), Some((1920.0, 1080.0)));
        assert_eq!(p.1, 440.0, "the overlay must fit on screen: {p:?}");
    }

    #[test]
    fn negative_coordinates_never_leak_through() {
        let p = place((-50.0, -80.0), (520.0, 640.0), None);
        assert_eq!(p, (0.0, 0.0));
    }

    #[test]
    fn without_a_screen_size_only_the_origin_is_respected() {
        let p = place((1500.0, 900.0), (520.0, 640.0), None);
        assert_eq!(p, (1518.0, 918.0));
    }
}
