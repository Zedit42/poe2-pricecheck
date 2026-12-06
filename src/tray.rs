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
///
/// `wake` is how the tray asks for a frame. Without it the flags would only be
/// read the next time something else caused a repaint, and with no main window
/// that could be never: the process is asleep by design.
pub struct Signals {
    pub open: AtomicBool,
    /// "Show status" was clicked: put the status panel on screen.
    pub status: AtomicBool,
    /// "Settings" was clicked: put the settings window on screen.
    pub settings: AtomicBool,
    /// "Categories" was clicked: show or hide the category window.
    pub categories: AtomicBool,
    pub quit: AtomicBool,
    wake: std::sync::Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl Default for Signals {
    fn default() -> Self {
        Signals {
            open: AtomicBool::new(false),
            status: AtomicBool::new(false),
            settings: AtomicBool::new(false),
            categories: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            wake: std::sync::Mutex::new(None),
        }
    }
}

impl std::fmt::Debug for Signals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Signals")
            .field("open", &self.open.load(Ordering::Relaxed))
            .field("status", &self.status.load(Ordering::Relaxed))
            .field("quit", &self.quit.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl Signals {
    pub fn take(flag: &AtomicBool) -> bool {
        flag.swap(false, Ordering::SeqCst)
    }

    /// Installs the "please draw a frame" callback. Called from the UI thread
    /// once, before any tray event can arrive.
    pub fn set_wake<F: Fn() + Send + Sync + 'static>(&self, f: F) {
        if let Ok(mut slot) = self.wake.lock() {
            *slot = Some(Box::new(f));
        }
    }

    fn wake(&self) {
        if let Ok(slot) = self.wake.lock() {
            if let Some(f) = slot.as_ref() {
                f();
            }
        }
    }

    fn raise(&self, flag: &AtomicBool) {
        flag.store(true, Ordering::SeqCst);
        self.wake();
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
        // The first-run screen can be dismissed and never found again, so the
        // current state has to be reachable from here for the rest of the
        // session. This is the only screen a ready tool can show.
        let show_status = MenuItem::new("Show status", true, None);
        // Opacity, hotkey and league are the three things a user needs without
        // editing a file, and the tray is the only way into the tool.
        let settings = MenuItem::new("Settings", true, None);
        // One window for all mechanics: it is the cheapest way to have prices
        // on screen for the thing being run, and it is off until asked for.
        let categories = MenuItem::new("Categories", true, None);
        let quit = MenuItem::new("Quit", true, None);
        let menu = Menu::new();
        menu.append_items(&[
            &open,
            &status,
            &hotkey,
            &PredefinedMenuItem::separator(),
            &show_status,
            &settings,
            &categories,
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

        // `build()` returning Ok only means the crate did not see an error.
        // On Windows the crate calls `Shell_NotifyIconW(NIM_ADD)` and *ignores*
        // its result (tray-icon 0.24, `platform_impl/windows/mod.rs:153`), so a
        // refused icon still looks like a success. `rect()` is the only public
        // call that asks the shell whether the icon is really there:
        // `Shell_NotifyIconGetRect` returns S_OK only for an icon the shell
        // knows about.
        crate::diag::log(&format!(
            "tray icon created (hwnd={:#x})",
            window_handle_of(&icon)
        ));

        let open_id = open.id().clone();
        let status_id = show_status.id().clone();
        let settings_id = settings.id().clone();
        let categories_id = categories.id().clone();
        let quit_id = quit.id().clone();

        // Menu events arrive on the platform's menu thread. They only set
        // flags; every other piece of state belongs to the UI thread.
        //
        // Every branch is logged. A menu click that produces no reaction could
        // mean the event never reached this thread, the flag was never read, or
        // the frame that would read it was never drawn, and without a line per
        // hop there is no way to tell which.
        let s = signals.clone();
        std::thread::spawn(move || {
            let rx = tray_icon::menu::MenuEvent::receiver();
            crate::diag::log("tray menu listener started");
            loop {
                match rx.recv() {
                    Ok(event) => {
                        if event.id == open_id {
                            crate::diag::log("tray menu: Open clicked");
                            s.raise(&s.open);
                        } else if event.id == status_id {
                            crate::diag::log("tray menu: Show status clicked");
                            s.raise(&s.status);
                        } else if event.id == categories_id {
                            crate::diag::log("tray menu: Categories clicked");
                            s.raise(&s.categories);
                        } else if event.id == settings_id {
                            crate::diag::log("tray menu: Settings clicked");
                            s.raise(&s.settings);
                        } else if event.id == quit_id {
                            crate::diag::log("tray quit clicked");
                            s.raise(&s.quit);
                        } else {
                            crate::diag::log("tray menu: unhandled item");
                        }
                    }
                    Err(_) => {
                        crate::diag::log("tray menu listener stopped: channel closed");
                        return;
                    }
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
                    // The crate shows the menu on left click by default, so
                    // this also opens the status panel. Logged because the two
                    // reactions look like one.
                    crate::diag::log("tray icon: left click");
                    s.raise(&s.open);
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

    /// The hotkey line in the menu, replaced when the settings window changes
    /// the key. Without this the menu would keep naming the old one.
    pub fn set_hotkey_label(&self, label: &str) -> bool {
        let text = format!("Hotkey: {label}");
        if text == self.hotkey.text() {
            return false;
        }
        self.hotkey.set_text(text);
        true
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

    /// Asks the shell whether the icon is really in the tray and logs the
    /// answer. `None` from `rect()` means the shell does not know the icon,
    /// which is the visible-nothing failure the log has to catch.
    pub fn probe(&self, when: &str) -> bool {
        match self.icon.rect() {
            Some(r) => {
                crate::diag::log(&format!(
                    "tray icon in tray ({when}): x={:.0} y={:.0} w={} h={}",
                    r.position.x, r.position.y, r.size.width, r.size.height
                ));
                true
            }
            None => {
                crate::diag::log(&format!(
                    "tray icon NOT IN TRAY ({when}): Shell_NotifyIconGetRect failed"
                ));
                false
            }
        }
    }

    pub fn is_attached(&self) -> bool {
        !self.menu.items().is_empty() && self.hotkey.text().starts_with("Hotkey:")
    }
}

/// The icon's own hidden window, for the log. Zero off Windows, where the
/// tray is a status item rather than a window.
#[cfg(windows)]
fn window_handle_of(icon: &tray_icon::TrayIcon) -> isize {
    icon.window_handle() as isize
}

#[cfg(not(windows))]
fn window_handle_of(_icon: &tray_icon::TrayIcon) -> isize {
    0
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
    fn raising_a_flag_wakes_the_ui_thread() {
        use std::sync::atomic::AtomicUsize;
        let s = new_signals();
        let woke = std::sync::Arc::new(AtomicUsize::new(0));
        let counter = woke.clone();
        s.set_wake(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        s.raise(&s.quit);
        s.raise(&s.open);
        assert_eq!(woke.load(Ordering::SeqCst), 2, "every flag wakes the ui");
        assert!(Signals::take(&s.quit));
        assert!(Signals::take(&s.open));
    }

    #[test]
    fn a_flag_without_a_wake_callback_is_still_set() {
        let s = new_signals();
        s.raise(&s.open);
        assert!(
            Signals::take(&s.open),
            "no callback must not lose the click"
        );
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
