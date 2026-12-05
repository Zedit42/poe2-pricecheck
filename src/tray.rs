//! Tray icon and its menu.
//!
//! The application must never be invisible: the window is hidden most of the
//! time and the hotkey is the only other entry point. The tray icon shows the
//! state as its tooltip and offers Open, a status line, the hotkey in use and
//! Quit.
//!
//! The icon is drawn at runtime instead of being shipped as a file: a program
//! that is handed over as a single executable should not need a resource on
//! disk.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const WIDTH: usize = 32;
pub const HEIGHT: usize = 32;

/// What the icon is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    Loading,
    Error,
}

impl State {
    pub fn tip(self) -> &'static str {
        match self {
            State::Ready => "poe2-pricecheck: ready",
            State::Loading => "poe2-pricecheck: downloading game data",
            State::Error => "poe2-pricecheck: needs attention",
        }
    }

    /// RGB of the state colour.
    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            State::Ready => (60, 190, 90),
            State::Loading => (220, 170, 40),
            State::Error => (210, 70, 70),
        }
    }
}

/// RGBA pixels: a solid state-coloured disc on a transparent square.
pub fn rgba(state: State) -> Vec<u8> {
    let (r, g, b) = state.rgb();
    let mut out = Vec::with_capacity(WIDTH * HEIGHT * 4);
    let c = (WIDTH as f32 - 1.0) / 2.0;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            if (dx * dx + dy * dy).sqrt() <= c - 1.0 {
                out.extend_from_slice(&[r, g, b, 255]);
            } else {
                out.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    out
}

/// Flags the tray sets for the UI thread. Nothing else crosses that boundary.
#[derive(Debug, Default)]
pub struct Signals {
    pub open: AtomicBool,
    pub quit: AtomicBool,
}

impl Signals {
    pub fn take(flag: &AtomicBool) -> bool {
        flag.swap(false, Ordering::SeqCst)
    }
}

pub type Shared = Arc<Signals>;

pub fn new_signals() -> Shared {
    Arc::new(Signals::default())
}

/// A tray icon that is alive while this value is.
pub struct Tray {
    icon: tray_icon::TrayIcon,
    menu: tray_icon::menu::Menu,
    status: tray_icon::menu::MenuItem,
    hotkey: tray_icon::menu::MenuItem,
    state: State,
}

impl Tray {
    /// Installs the icon. Keep the returned value alive: dropping it removes
    /// the icon from the tray.
    pub fn install(signals: Shared, hotkey_label: &str) -> Result<Tray, String> {
        use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
        use tray_icon::{Icon, TrayIconBuilder};

        let picture = Icon::from_rgba(rgba(State::Loading), WIDTH as u32, HEIGHT as u32)
            .map_err(|e| format!("tray icon pixels: {e}"))?;

        let open = MenuItem::new("Open", true, None);
        let status = MenuItem::new("Downloading game data", false, None);
        let hotkey = MenuItem::new(format!("Hotkey: {hotkey_label}"), false, None);
        let quit = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &open,
            &status,
            &hotkey,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .map_err(|e| format!("tray menu: {e}"))?;

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_tooltip(State::Loading.tip())
            .with_icon(picture)
            .build()
            .map_err(|e| format!("tray icon: {e}"))?;

        let (open_id, quit_id) = (open.id().clone(), quit.id().clone());

        // Menu events arrive on the platform's menu thread. They only set
        // flags; every other piece of state belongs to the UI thread.
        let s = signals.clone();
        std::thread::spawn(move || {
            let rx = tray_icon::menu::MenuEvent::receiver();
            while let Ok(event) = rx.recv() {
                if event.id == open_id {
                    s.open.store(true, Ordering::SeqCst);
                } else if event.id == quit_id {
                    s.quit.store(true, Ordering::SeqCst);
                }
            }
        });

        // A left click opens the window instead of only showing the menu.
        let s = signals;
        std::thread::spawn(move || {
            let rx = tray_icon::TrayIconEvent::receiver();
            while let Ok(event) = rx.recv() {
                if let tray_icon::TrayIconEvent::Click {
                    button: tray_icon::MouseButton::Left,
                    button_state: tray_icon::MouseButtonState::Up,
                    ..
                } = event
                {
                    s.open.store(true, Ordering::SeqCst);
                }
            }
        });

        Ok(Tray {
            icon,
            menu,
            status,
            hotkey,
            state: State::Loading,
        })
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Updates colour, tooltip and the status line in the menu.
    pub fn set_state(&mut self, state: State) -> Result<(), String> {
        let icon = tray_icon::Icon::from_rgba(rgba(state), WIDTH as u32, HEIGHT as u32)
            .map_err(|e| format!("tray icon pixels: {e}"))?;
        self.icon
            .set_icon(Some(icon))
            .map_err(|e| format!("tray icon update: {e}"))?;
        self.icon
            .set_tooltip(Some(state.tip()))
            .map_err(|e| format!("tray tooltip update: {e}"))?;
        self.status.set_text(short_status(state));
        self.state = state;
        Ok(())
    }

    pub fn is_attached(&self) -> bool {
        !self.menu.items().is_empty() && self.hotkey.text().starts_with("Hotkey:")
    }
}

fn short_status(state: State) -> &'static str {
    match state {
        State::Ready => "Ready",
        State::Loading => "Downloading game data",
        State::Error => "Error - open for details",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_has_four_bytes_per_pixel() {
        for s in [State::Ready, State::Loading, State::Error] {
            assert_eq!(rgba(s).len(), WIDTH * HEIGHT * 4);
        }
    }

    #[test]
    fn corner_is_transparent_and_centre_is_opaque() {
        let px = rgba(State::Ready);
        assert_eq!(px[3], 0, "top-left corner must be transparent");
        let mid = ((HEIGHT / 2) * WIDTH + WIDTH / 2) * 4;
        assert_eq!(px[mid + 3], 255, "centre must be opaque");
    }

    #[test]
    fn states_are_colour_coded_and_labelled() {
        let mut seen = Vec::new();
        for s in [State::Ready, State::Loading, State::Error] {
            assert!(s.tip().starts_with("poe2-pricecheck: "));
            assert!(!seen.contains(&s.rgb()), "{s:?} repeats a colour");
            seen.push(s.rgb());
            assert!(!short_status(s).is_empty());
        }
    }

    #[test]
    fn signals_start_clear_and_clear_when_taken() {
        let s = new_signals();
        assert!(!Signals::take(&s.quit));
        s.quit.store(true, Ordering::SeqCst);
        assert!(Signals::take(&s.quit));
        assert!(!Signals::take(&s.quit), "take must consume the flag");
    }
}
