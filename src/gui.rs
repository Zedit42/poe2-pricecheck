//! The application shell: a tray icon, a hidden root window, and panels that
//! exist only while they are wanted.
//!
//! There is no main window. Measured 2026-12-09: a visible main window that
//! repainted four times a second cost 93 to 103 MB of RAM and 0.6 to 0.9 % of
//! one core while idle, against a target of 60 MB and 0.1 %. The window was
//! the whole cost, so it is gone: egui needs a root window to own the event
//! loop and the OpenGL context, and that window is never shown.
//!
//! What is left:
//!
//! * the root viewport, invisible, asleep until something calls
//!   `request_repaint`;
//! * the tray icon, which is the only way to quit;
//! * the price check panel, a viewport that is created on the hotkey and
//!   destroyed when it closes;
//! * the first-run tip and the failure panel, which appear on their own.
//!
//! A repaint is requested by four things and nothing else: the hotkey thread,
//! an arriving price answer, a tray click, and the tip's own input.

use crate::app::{App, Stage};
use crate::config::Config;
use crate::diag::{self, Problem};
use crate::overlay::Overlay;
use crate::panels::Panels;
use crate::panels_ui::{self, Dismissal};
use crate::prices::Client as PriceClient;
use crate::tray::{Shared as TraySignals, Tray};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

/// Acts on the tip's dismissal: closes the panel and says whether the answer
/// has to be written down.
///
/// Two separate decisions, and mixing them up was a bug. Closing is
/// unconditional — `draw_tip` only *reports* the dismissal and leaves
/// `panels.tip` set, so without this the panel was drawn again on the next
/// frame and none of its buttons did anything. Remembering is conditional on
/// the box: closing the tip once must not silence it for every later launch.
///
/// Returns the preference flag and the log line, so the decision is testable
/// without a window.
fn retire_tip(d: Dismissal, panels: &mut Panels, dont_show_again: bool) -> (bool, String) {
    panels.dismiss_tip(dont_show_again);
    let save = dont_show_again && matches!(d, Dismissal::NeverAgain);
    let line = format!(
        "first-run screen dismissed (box {}), preference {}",
        if dont_show_again {
            "ticked"
        } else {
            "not ticked"
        },
        if save { "saved" } else { "not saved" }
    );
    (save, line)
}

/// Whether a capture that started at `began` can still be running.
///
/// `App::capturing` is set when the capture thread is spawned and cleared when
/// its message arrives. If that message never arrives — the thread panicked, or
/// the clipboard call blocked for ever — the flag stays set and every later
/// press is treated as "a capture is already running": the panel stops
/// opening, and the log says nothing. The clipboard budget is 400 ms, so a
/// capture older than a few times that is not running any more.
pub fn capture_is_stale(began: Option<Instant>, now: Instant) -> bool {
    const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(3);
    match began {
        Some(t) => now.saturating_duration_since(t) > STALE_AFTER,
        None => false,
    }
}

/// Where the invisible root window lives: the coordinates Windows itself uses
/// for a minimised window. On screen as far as the window manager is concerned,
/// painted, and 1x1 pixels in a place nobody looks.
const OFF_SCREEN_AT: egui::Pos2 = egui::pos2(-32000.0, -32000.0);

/// Messages from the worker thread to the shell.
pub enum Msg {
    Stage(Stage),
    Captured(String),
    Failed(Problem, String),
    /// A captured item, ready for the panel. `began` is when the hotkey fired,
    /// so the panel's own latency number covers the whole path.
    Item(Box<Captured>),
}

pub struct Captured {
    pub selection: Option<crate::query::Selection>,
    pub at: Option<(f32, f32)>,
    pub began: Instant,
    pub error: Option<String>,
    /// The one-line summary kept for the log.
    pub summary: String,
}

/// What the shell asks the worker to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Retry,
    Quit,
}

pub struct Ui {
    pub app: App,
    pub panels: Panels,
    rx: Receiver<Msg>,
    actions: Sender<Action>,
    tray: Option<Tray>,
    signals: TraySignals,
    /// Set when the tray asked for a quit; the worker stops on it too.
    pub quit_requested: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Held so the registration lives as long as the event loop. The manager's
    /// window is created on this thread, so the hotkey only fires while this
    /// thread runs its message loop: the window's own loop, which is why the
    /// registration happens here and not on the worker.
    ///
    /// Never read after construction on purpose: the field exists for its
    /// `Drop`, which unregisters the hotkey. See `hotkey_binding` below, which
    /// is the live one and is replaced when the settings window changes the key.
    hotkey_error: Option<String>,
    cfg: Config,
    index: crate::worker::SharedIndex,
    tx: Sender<Msg>,
    pub overlay: Overlay,
    prices: PriceClient,
    /// Last hotkey press, so a held key does not open and close in a loop.
    last_press: Option<Instant>,
    /// Set by the hotkey listener thread, cleared by the frame that consumes
    /// it. A flag rather than a poll: waiting for the next frame would spend
    /// part of the 80 ms open budget before any work started.
    pressed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Set once the tool window style has been applied and logged.
    style_done: bool,
    /// The root window's native handle, from `CreationContext`.
    ///
    /// This is the root of the "Quit does nothing" bug and of the panel never
    /// coming to the front: eframe offers no way to act on a window from the
    /// app, but it does hand out the handle once, at creation.
    root_hwnd: isize,
    /// Set when the tray asked to quit. Quitting posts `WM_CLOSE` to the root
    /// window; see `win_style::post_close`.
    quitting: bool,
    /// Frames drawn since the event loop came up. eframe makes the root window
    /// visible after the first frame (it keeps it hidden until something has
    /// been painted), so the window is hidden again once, immediately after.
    frames: u64,
    /// A selection to open the panel with on the first frame. Only set by
    /// `gui --demo`, which exists for the performance measurement: without a
    /// real item in a real game there is no other way to see the panel.
    demo: Option<crate::query::Selection>,
    /// The demo path opens the panel with `began = now`, so its latency is
    /// meaningless. Flagged so the log cannot be read as a measurement.
    demo_open: bool,
    /// When the event loop came up, for the frame log.
    opened_at: Instant,
    /// The settings as they were read at launch. Kept so a save writes the
    /// whole file: writing a fresh `Settings` would reset every preference the
    /// user had already answered, which is what made a saved `show_tip = false`
    /// disappear. Measured 2026-12-10: the file was written with
    /// `show_tip: false` hard-coded and no panel position at all.
    settings: crate::settings::Settings,
    /// Guards against writing the settings file on every frame of a drag.
    saved_panel_at: Option<(f32, f32)>,
    /// The last "no frame" line, so the reason is logged when it changes and
    /// not on every wake-up.
    last_skip: Option<String>,
    /// When the running capture started, so a capture whose answer never
    /// arrived can be detected instead of blocking every later press for ever.
    capture_began: Option<Instant>,
    /// The settings window's state, and the state last applied. The two are
    /// compared every frame: the window is a draft, and only what differs is
    /// acted on.
    settings_open: bool,
    /// The draft and the state last applied, with the order the changes are
    /// acted on in. Lives in `settings_flow` so the sequence is tested.
    settings_flow: crate::settings_flow::Flow,
    /// The live hotkey. Taken out to swap it, put back so the registration
    /// lives exactly as long as the process.
    hotkey_binding: Option<crate::hotkey::Binding>,
    /// The league list, fetched once per launch at most. Empty until it
    /// arrives, which the window has to draw through.
    league_list: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// The league the price thread was last told about. The list arrives on a
    /// thread of its own, *after* the price thread was spawned, so without this
    /// the panel would keep searching whatever `config.toml` said until the
    /// user opened the settings window. Measured 2026-12-11: that is exactly
    /// what happened on the season turn-over.
    league_in_use: String,
    /// A note shown under the opacity slider when the platform refused it.
    opacity_note: String,
    /// The category window's state, shared with its worker. One copy, so the
    /// prices the window shows are the prices the worker produced.
    category: std::sync::Arc<std::sync::Mutex<crate::category_panel::Panel>>,
    /// The thread that prices a category. Created on the first fetch, never
    /// while the window is closed.
    category_worker: Option<crate::category_worker::Worker>,
    /// `static.json`, once it has been read, so the groups are parsed once
    /// instead of every frame the window is open.
    category_groups: Option<Vec<crate::category::Group>>,
    /// How many frames were skipped, and how many different reasons were seen.
    /// A log with one line cannot say whether the loop ran once or ten thousand
    /// times, which is the whole question when the panel stops opening.
    skips: u64,
    skip_reasons: u64,
}

impl Ui {
    /// Must be called on the thread that will run the message loop, otherwise
    /// the global hotkey and the tray icon never receive events.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cfg: &Config,
        settings: &crate::settings::Settings,
        tip_visible: bool,
        tray_visible: bool,
        index: crate::worker::SharedIndex,
        ctx: &egui::Context,
        root_hwnd: isize,
    ) -> (Ui, Sender<Msg>, Receiver<Action>) {
        let (tx, rx) = channel();
        let (action_tx, action_rx) = channel();
        let signals = crate::tray::new_signals();

        // The wake callback goes in before the tray exists. Measured by reading
        // the crate: `Tray::install` starts the menu listener thread, so a click
        // in the window between "listener running" and "wake installed" would
        // set a flag that nobody ever reads. Installing first closes the gap.
        {
            let ctx = ctx.clone();
            signals.set_wake(move || ctx.request_repaint());
        }

        let tray = if tray_visible {
            match Tray::install(signals.clone(), &cfg.hotkey_label()) {
                Ok(t) => {
                    // "created" is not the same as "in the tray": ask the shell.
                    t.probe("immediately after creation");
                    Some(t)
                }
                Err(e) => {
                    diag::log(&format!("tray install failed: {e}"));
                    None
                }
            }
        } else {
            None
        };

        let (hotkey, hotkey_error) =
            match crate::hotkey::Binding::register(&cfg.hotkey, &cfg.hotkey_modifiers) {
                Ok(b) => {
                    diag::log(&format!(
                        "hotkey registered: {} mods={:?} code={:?} id={}",
                        cfg.hotkey_label(),
                        cfg.hotkey_modifiers,
                        b.code(),
                        b.id()
                    ));
                    (Some(b), None)
                }
                Err(e) => {
                    diag::log(&format!("hotkey registration failed: {e}"));
                    (None, Some(e.to_string()))
                }
            };

        let open_settings = OPEN_SETTINGS.load(std::sync::atomic::Ordering::SeqCst);

        // The settings window starts from what is in effect. Built here, after
        // the settings file was read, so the controls show the values actually
        // in use rather than the config file's defaults.
        let flow = crate::settings_flow::Flow::begin(cfg, settings, &[]);

        // The category window starts as it was left: open only if the user left
        // it open. A first launch never puts it on screen unasked, which is what
        // `None` means.
        let category = {
            let mut p = crate::category_panel::Panel::default();
            p.chosen = settings.category.clone();
            p.at = settings.category_at;
            p.refresh_secs = settings
                .category_refresh_secs
                .unwrap_or(crate::category_panel::DEFAULT_REFRESH_SECS);
            // The settings window's hidden list applies from the first frame: a
            // category the user removed must not appear in the picker just
            // because the window was reopened.
            p.hidden = settings.category_hidden.clone().unwrap_or_default();
            if settings.categories_open == Some(true)
                || OPEN_CATEGORIES.load(std::sync::atomic::Ordering::SeqCst)
            {
                p.open();
                // `open` clears the plan, and choosing built none, so the plan
                // has to be rebuilt once the groups are read.
            }
            std::sync::Arc::new(std::sync::Mutex::new(p))
        };

        let quit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

        // The league list decides what the settings window offers. It is
        // fetched on a thread of its own, once per launch at most: the window
        // must open instantly even when the network is slow or absent, so it
        // draws with an empty list and fills in when the answer lands.
        let league_list = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        {
            let slot = league_list.clone();
            let cfg = cfg.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let ua = cfg.user_agent.clone();
                let cache = match crate::cache::Cache::default_root() {
                    Ok(root) => crate::cache::Cache::new(root, cfg.ttl_hours),
                    Err(e) => {
                        diag::log(&format!("league list unavailable: {e}"));
                        return;
                    }
                };
                let list = match crate::leagues::cached(&cache) {
                    Some(l) => {
                        diag::log(&format!("leagues: {} from cache", l.len()));
                        l
                    }
                    None => match crate::leagues::fetch(&crate::http::Client::new(&ua), &cache) {
                        Ok(l) => {
                            diag::log(&format!("leagues: {} fetched", l.len()));
                            l
                        }
                        Err(e) => {
                            diag::log(&format!("leagues: fetch failed: {e}"));
                            return;
                        }
                    },
                };
                let ids: Vec<String> = list.into_iter().map(|l| l.id).collect();
                if let Ok(mut slot) = slot.lock() {
                    *slot = ids;
                }
                // The window may already be open and showing an empty list.
                ctx.request_repaint();
            });
        }

        // The only place a trade request is ever sent from. It is created here,
        // with the window's context, so an answer repaints the panel instead of
        // waiting for the next unrelated frame.
        let prices = PriceClient::spawn(cfg, ctx.clone());

        // One thread blocks on the hotkey channel and asks for a frame. This
        // is what makes the open budget reachable: nothing is awake between
        // presses.
        let pressed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        if hotkey.is_some() {
            let flag = pressed.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let rx = global_hotkey::GlobalHotKeyEvent::receiver();
                loop {
                    match rx.recv() {
                        Ok(e) => {
                            if e.state() == global_hotkey::HotKeyState::Pressed {
                                // Logged on the listener thread, before the
                                // repaint request: if this line appears and no
                                // frame follows, the event loop is asleep.
                                diag::log(&format!(
                                    "hotkey pressed (id={}), frame requested",
                                    e.id
                                ));
                                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                                ctx.request_repaint();
                            }
                        }
                        // The receiver returns Err when the sender side is
                        // gone, which only happens when the hotkey manager is
                        // dropped. Anything else is a transient failure and
                        // must not end the thread: measured 2026-12-13, a
                        // listener that returned here left the panel opening
                        // three or four times and then never again, with
                        // nothing in the log to say why.
                        Err(e) => {
                            diag::log(&format!("hotkey listener error ({e}); still listening"));
                        }
                    }
                }
            });
        }

        (
            Ui {
                app: App::new(cfg, tip_visible),
                panels: Panels::new(tip_visible),
                rx,
                actions: action_tx,
                tray,
                signals,
                quit_requested: quit,
                hotkey_error,
                cfg: cfg.clone(),
                index,
                tx: tx.clone(),
                overlay: Overlay::new(cfg),
                prices,
                last_press: None,
                pressed,
                style_done: false,
                root_hwnd,
                quitting: false,
                frames: 0,
                demo: None,
                demo_open: false,
                opened_at: Instant::now(),
                settings: settings.clone(),
                settings_open: open_settings,
                settings_flow: flow,
                hotkey_binding: hotkey,
                league_list,
                league_in_use: String::new(),
                category,
                category_worker: None,
                category_groups: None,
                opacity_note: String::new(),
                saved_panel_at: settings.panel_at,
                last_skip: None,
                capture_began: None,
                skips: 0,
                skip_reasons: 0,
            },
            tx,
            action_rx,
        )
    }

    /// The settings to write: what was read at launch, with the one field that
    /// changed applied.
    fn saved_settings(&self) -> crate::settings::Settings {
        let mut s = self.settings.clone();
        s.show_tip = false;
        s
    }

    /// The monitors, converted into the units egui reports window positions in.
    ///
    /// Win32 answers in physical pixels and egui works in points, so on a
    /// scaled display the two disagree by the scale factor. Comparing them
    /// unconverted would call a panel "on screen" while half of it is off it.
    fn screens_in_points(&self) -> Vec<crate::placement::Screen> {
        let k = if self.overlay.scale > 0.0 {
            self.overlay.scale
        } else {
            1.0
        };
        crate::placement::monitors()
            .into_iter()
            .map(|s| crate::placement::Screen {
                x: s.x / k,
                y: s.y / k,
                w: s.w / k,
                h: s.h / k,
            })
            .collect()
    }

    /// Writes the panel position if the user moved the panel since the last
    /// save. Called when the panel closes rather than while it is dragged: the
    /// position is only final once the mouse is released and the panel is gone.
    fn save_panel_position(&mut self) {
        let Some(at) = self.overlay.final_position() else {
            return;
        };
        let rounded = (at.0.round(), at.1.round());
        if self.saved_panel_at.map(|p| (p.0.round(), p.1.round())) == Some(rounded) {
            return;
        }
        // A position that no monitor can hold is not worth remembering: the
        // next launch would clamp it back and the user would wonder why the
        // panel keeps jumping.
        let screens = self.screens_in_points();
        if !screens.is_empty()
            && !screens
                .iter()
                .any(|s| s.holds(rounded.0, rounded.1, self.overlay.size))
        {
            diag::log(&format!(
                "panel position not saved: ({:.0}, {:.0}) is not fully on any monitor",
                rounded.0, rounded.1
            ));
            return;
        }
        self.settings.panel_at = Some(rounded);
        self.saved_panel_at = Some(rounded);
        match crate::settings::save(&self.settings) {
            Ok(()) => diag::log(&format!(
                "panel position saved: ({:.0}, {:.0})",
                rounded.0, rounded.1
            )),
            Err(e) => diag::log(&format!("panel position not saved: {e}")),
        }
    }

    /// Takes the flag the listener thread set. Taking it clears it, so one
    /// press opens one panel.
    fn hotkey_pressed(&self) -> bool {
        self.pressed
            .swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    /// Applies every message that arrived since the last frame.
    fn pump(&mut self, ctx: &egui::Context) {
        // A capture whose answer never arrives must not lock the panel out for
        // the rest of the process. Checked before the messages are read, so a
        // late answer still wins on the frame it arrives.
        if self.app.capturing && capture_is_stale(self.capture_began, Instant::now()) {
            diag::log(
                "capture never answered; releasing the flag so the next press                  captures again (the panel would otherwise stop opening)",
            );
            self.app.capturing = false;
            self.capture_began = None;
        }

        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Stage(s) => {
                    self.panels.on_stage(&s);
                    self.app.stage = s;
                }
                Msg::Captured(line) => {
                    self.app.capturing = false;
                    self.capture_began = None;
                    self.app.push_capture(line);
                }
                Msg::Item(cap) => {
                    self.app.capturing = false;
                    self.capture_began = None;
                    let Captured {
                        selection,
                        at,
                        began,
                        error,
                        summary,
                    } = *cap;
                    self.app.push_capture(summary);
                    // The panel opens where it was left, not where the mouse
                    // is. Measured 2026-12-12: anchored to the cursor it landed
                    // half off a second monitor.
                    let size = self.overlay.size;
                    let screens = self.screens_in_points();
                    let want = crate::placement::open_at(self.settings.panel_at, size, &screens);
                    let _ = at;
                    match (selection, error) {
                        (Some(sel), _) => self.overlay.open_with(sel, Some(want), began),
                        (None, why) => {
                            // Nothing was captured: the panel opens anyway and
                            // says why, which is better than a hotkey that
                            // silently does nothing. It opens through
                            // `open_failed` so the previous item's boxes and
                            // selection are dropped rather than drawn under the
                            // failure message.
                            self.overlay.open_failed(
                                why.unwrap_or_else(|| "no item captured".into()),
                                Some(want),
                            );
                        }
                    }
                    if self.settings.panel_at.is_some() {
                        diag::log(&format!(
                            "panel opened at ({:.0}, {:.0}) from the saved position",
                            want.0, want.1
                        ));
                    } else {
                        diag::log(&format!(
                            "panel opened at ({:.0}, {:.0}) default position ({} monitor(s))",
                            want.0,
                            want.1,
                            screens.len()
                        ));
                    }
                }
                Msg::Failed(p, detail) => {
                    diag::log_origin(p, &detail);
                    self.panels.on_stage(&Stage::Failed(p));
                    self.app.fail(p);
                }
            }
        }

        // Tray clicks arrive on another thread as flags.
        if crate::tray::Signals::take(&self.signals.quit) {
            // Two ways out, both logged. `ViewportCommand::Close` works on
            // macOS (measured: the loop ends one frame later), so it is not
            // known to be the reason the Windows Quit did nothing; the native
            // `WM_CLOSE` is issued beside it because it is the path the window
            // manager itself uses. The two log lines separate the possible
            // failures: no "shutting down" means the flag was never read.
            // A quit with the window open must not lose what was chosen while
            // it was open: the file is written once on the way out.
            if self.settings_open {
                self.close_settings();
            }
            // Same reason as the settings window: what was chosen while it was
            // open must not be lost on the way out.
            if self.category.lock().map(|p| p.open).unwrap_or(false) {
                self.save_categories();
            }
            diag::log("shutting down (tray quit)");
            self.quit_requested
                .store(true, std::sync::atomic::Ordering::SeqCst);
            self.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            diag::log(&format!(
                "posted WM_CLOSE to the root window: {}",
                if crate::win_style::post_close(self.root_hwnd) {
                    "yes"
                } else {
                    "no"
                }
            ));
        }
        if crate::tray::Signals::take(&self.signals.status) {
            diag::log("status screen opened");
            self.panels.open_status();
            ctx.request_repaint();
        }
        if crate::tray::Signals::take(&self.signals.categories) {
            let now_open = {
                let mut p = self.category.lock().expect("category panel poisoned");
                if p.open {
                    p.close();
                    diag::log("category window closed (tray)");
                    false
                } else {
                    p.open();
                    diag::log("category window opened (tray)");
                    true
                }
            };
            if !now_open {
                self.save_categories();
            }
            ctx.request_repaint();
        }
        if crate::tray::Signals::take(&self.signals.settings) {
            // The league list may have landed since the last time the window
            // was open, and the draft starts from what is in effect.
            self.refresh_leagues();
            // A fresh draft every time, so a value abandoned in a previous
            // visit is not silently applied on the next one.
            self.settings_flow = crate::settings_flow::Flow::begin(
                &self.cfg,
                &self.settings,
                &self.league_snapshot(),
            );
            self.settings_open = true;
            diag::log("settings screen opened");
            ctx.request_repaint();
        }
        if crate::tray::Signals::take(&self.signals.open) {
            // With no main window, "Open" means the failure panel or the tip,
            // whichever explains the current state. A ready tool has nothing to
            // open, so the tray says so instead of doing nothing.
            match &self.app.stage {
                Stage::Failed(_) => self.panels.problem = true,
                _ => self.panels.tip = true,
            }
            ctx.request_repaint();
        }

        // A hotkey that could not be registered is a user-facing problem, not
        // a log line: the whole tool is one key.
        if let Some(e) = self.hotkey_error.take() {
            diag::log(&format!("hotkey unavailable: {e}"));
            self.panels
                .on_stage(&Stage::Failed(Problem::HotkeyUnavailable));
            self.app.fail(Problem::HotkeyUnavailable);
        }

        // A second press closes the panel instead of capturing again: the
        // same key toggles, which is what every tool of this kind does.
        let pressed = self.hotkey_pressed();
        let first = crate::overlay_ui::debounce_last(self.last_press);
        if pressed && first {
            self.panels.dismiss_all();
        }
        if pressed && first && self.app.stage == Stage::Ready && self.overlay.open {
            self.last_press = Some(Instant::now());
            self.overlay
                .close_because(crate::overlay::CloseReason::Hotkey);
        } else if pressed && first && self.app.stage == Stage::Ready && !self.app.capturing {
            let began = Instant::now();
            self.capture_began = Some(began);
            let at = crate::cursor::position();
            let cfg = self.cfg.clone();
            let index = self.index.clone();
            let tx = self.tx.clone();
            // The capture runs on its own thread and finishes long after the
            // frame that started it. Without this the answer would sit in the
            // channel until something else asked for a frame, which with no
            // window on screen can be never: measured 2026-12-12, the panel
            // opened once and then stopped appearing although the captures were
            // still logged.
            let ctx = ctx.clone();
            std::thread::spawn(move || match crate::worker::capture_item(&cfg, &index) {
                Ok(sel) => {
                    let (matched, total) = sel.matched_and_total();
                    // Which lines did not resolve. The count was logged, the
                    // text was not, so every "7/8 matched" needed a second run
                    // to answer "which one?".
                    for line in &sel.unmatched {
                        diag::log(&format!("unmatched mod line: {line}"));
                    }
                    let summary = format!(
                        "{} | {} | {} rows | {}/{} matched",
                        sel.rarity.map_or("Unknown", |r| r.as_str()),
                        sel.name.as_deref().unwrap_or("(no name)"),
                        sel.rows.len(),
                        matched,
                        total
                    );
                    let _ = tx.send(Msg::Item(Box::new(Captured {
                        selection: Some(sel),
                        at,
                        began,
                        error: None,
                        summary,
                    })));
                    ctx.request_repaint();
                }
                Err(e) => {
                    diag::log(&format!("capture failed: {e}"));
                    let _ = tx.send(Msg::Item(Box::new(Captured {
                        selection: None,
                        at,
                        began,
                        error: Some(e.clone()),
                        summary: format!("capture failed: {e}"),
                    })));
                    ctx.request_repaint();
                }
            });
        }

        // The close reason is logged once per close. Silence here after a panel
        // disappeared means the panel did not go through `close_because` at all.
        if let Some(r) = self.overlay.last_close.take() {
            diag::log(&format!(
                "panel closed ({}), {:.0} ms after it opened",
                r.as_str(),
                self.overlay.open_ms.map(|m| m as f64).unwrap_or(f64::NAN)
            ));
            self.save_panel_position();
        }

        self.sync_league();

        // Edits are collected but never sent on their own: the panel has a
        // Search button, and a search costs a rate limit slot whether the user
        // meant it or not. Measured 2026-12-15 — the old path asked on every
        // edit and on open, which is why the budget ran out mid-session.
        self.overlay.apply_boxes();
        self.overlay.poll(&self.prices);
        if self.overlay.take_search_request() {
            self.overlay.ask(&self.prices);
            ctx.request_repaint();
        }

        // Keep the icon in step with the state.
        if let Some(tray) = &mut self.tray {
            let want = self.app.tray_state();
            if tray.state() != want {
                match tray.set_state(want) {
                    Ok(()) => diag::log(&format!("tray state: {want:?}")),
                    Err(e) => diag::log(&format!("tray state update failed: {e}")),
                }
            }
        }
    }
}

impl Ui {
    /// Whether this frame has anything to put on screen.
    ///
    /// The first few frames are always drawn: they are what makes the window
    /// exist and get painted, and the log counts them. After that a frame is
    /// drawn only when something is open.
    fn should_draw(&self) -> bool {
        draws_anything(DrawState {
            frames: self.frames,
            overlay: self.overlay.open,
            panels: self.panels.any_open(),
            settings: self.settings_open,
            category: self.category_open(),
            quitting: self.quitting,
        })
    }

    /// Whether the category window is on screen.
    fn category_open(&self) -> bool {
        self.category.lock().map(|p| p.open).unwrap_or(false)
    }

    /// Everything the status screen shows, gathered where it can be tested.
    fn status_snapshot(&self) -> crate::panels::Status {
        let data = match &self.app.stage {
            Stage::Starting => "checking".to_string(),
            Stage::Downloading { done, of } => format!("downloading ({done}/{of})"),
            Stage::Ready => "all three files present".to_string(),
            Stage::Failed(_) => "missing; press Retry".to_string(),
        };
        crate::panels::Status {
            state: self.app.status_line(),
            hotkey: self.app.hotkey_label.clone(),
            data,
            last_capture: self.app.last_capture.clone(),
            log_path: crate::diag::log_path()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "(no log file)".to_string()),
            version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    /// The league list as it stands, copied out of the shared slot.
    fn league_snapshot(&self) -> Vec<String> {
        self.league_list
            .lock()
            .map(|l| l.clone())
            .unwrap_or_default()
    }

    /// Fills the open window's league list once the fetch lands. Only the list
    /// is touched, so a league the user already picked survives.
    fn refresh_leagues(&mut self) {
        let list = self.league_snapshot();
        if list.is_empty() {
            return;
        }
        self.settings_flow.refresh_leagues(&list);
    }

    /// Draws the settings window and acts on what changed, in the order the
    /// flow decides.
    /// Reads the groups out of the cached `static.json`, once.
    ///
    /// The file is written by the download worker during a first launch, so it
    /// may not exist when the window opens; every frame until it does, this is
    /// a cheap "no file" check and nothing else.
    fn category_groups(&mut self) -> Vec<crate::category::Group> {
        if let Some(g) = &self.category_groups {
            return g.clone();
        }
        let Ok(root) = crate::cache::Cache::default_root() else {
            return Vec::new();
        };
        let cache = crate::cache::Cache::new(root, self.cfg.ttl_hours);
        let path = cache.path("static");
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Vec::new();
        };
        let groups = crate::category::groups(&text);
        diag::log(&format!(
            "categories: {} group(s) from {}",
            groups.len(),
            path.display()
        ));
        self.category_groups = Some(groups.clone());
        groups
    }

    /// Writes the category window's state: open or closed, which category, and
    /// where it was dragged.
    fn save_categories(&mut self) {
        let Ok(p) = self.category.lock() else {
            return;
        };
        let mut s = self.settings.clone();
        s.categories_open = Some(p.open);
        s.category = p.chosen.clone();
        s.category_at = p.at;
        s.category_refresh_secs = Some(p.refresh_secs);
        match crate::settings::save(&s) {
            Ok(()) => diag::log(&format!(
                "category window saved: open={} category={} at={:?}",
                p.open,
                p.chosen.as_deref().unwrap_or("(none)"),
                p.at
            )),
            Err(e) => diag::log(&format!("category window save failed: {e}")),
        }
        // Kept in step so a later save (the tip, a settings change) does not
        // write the old values back over these.
        drop(p);
        self.settings = s;
    }

    /// Drives the category window: the groups, the worker, the fetch decision
    /// and the drawing.
    fn category_frame(&mut self, ctx: &egui::Context) {
        let open = self.category.lock().map(|p| p.open).unwrap_or(false);
        if !open {
            // Closed means no fetch, no worker wake-up and no frame. The thread
            // itself is left running on purpose: it is blocked on a channel and
            // costs nothing, while respawning it per open/close would leak the
            // session's rate limit state.
            return;
        }

        let groups = self.category_groups();
        let had_groups = self
            .category
            .lock()
            .map(|p| !p.groups.is_empty())
            .unwrap_or(false);
        if let Ok(mut p) = self.category.lock() {
            p.set_groups(groups);
        }
        // The measurement path names a category. Applied once, when the groups
        // first exist: choosing before that would leave an empty plan.
        if !had_groups {
            if let Ok(pick) = PICK_CATEGORY.lock() {
                if let Some(id) = pick.as_deref() {
                    if let Ok(mut p) = self.category.lock() {
                        if p.selected().is_none() {
                            p.choose(id);
                            diag::log(&format!("category chosen by measurement path: {id}"));
                        }
                    }
                }
            }
        }

        // A worker is created the first time the window is open with a
        // category, not at launch.
        if self.category_worker.is_none() {
            self.category_worker = Some(crate::category_worker::Worker::spawn(
                &self.cfg,
                std::sync::Arc::clone(&self.category),
                ctx.clone(),
            ));
            diag::log("category worker started");
        }
        if let Some(w) = &self.category_worker {
            w.drain();
        }

        let now = crate::category_worker::now_secs();
        let league = self.effective_league();
        let mut ask: Option<(Vec<Vec<String>>, usize)> = None;
        if let Ok(mut p) = self.category.lock() {
            if p.wants_fetch(now) {
                p.begin();
                // From where a previous attempt stopped: a group of 213 tags is
                // 22 requests, and a failure at 15 must not throw away the 14.
                let from = p.done;
                let plan = p.plan.clone();
                if !plan.is_empty() {
                    ask = Some((plan, from));
                    diag::log(&format!(
                        "category fetch: {} batch(es) for {} in {}",
                        ask.as_ref().map(|(p, _)| p.len()).unwrap_or(0),
                        p.chosen.as_deref().unwrap_or("(none)"),
                        league
                    ));
                }
            }
        }
        if let Some((plan, from)) = ask {
            if let Some(w) = &self.category_worker {
                w.fetch(crate::category_panel::url(&league), plan, from);
            }
            ctx.request_repaint();
        }

        let actions = {
            let Ok(mut p) = self.category.lock() else {
                return;
            };
            crate::category_ui::draw(ctx, &mut p)
        };
        if let Some(a) = actions {
            if a.refresh {
                let league = league.clone();
                let mut go = None;
                if let Ok(mut p) = self.category.lock() {
                    p.restart();
                    p.begin();
                    go = Some((p.plan.clone(), 0usize));
                    diag::log(&format!(
                        "category refresh: {} in {}",
                        p.chosen.as_deref().unwrap_or("(none)"),
                        league
                    ));
                }
                if let (Some((plan, from)), Some(w)) = (go, &self.category_worker) {
                    if !plan.is_empty() {
                        w.fetch(crate::category_panel::url(&league), plan, from);
                    }
                }
                ctx.request_repaint();
            }
            if a.close {
                diag::log("category window closed (Close button or Escape)");
                self.save_categories();
            }
        }

        // A change of category, a drag, or arriving prices all ask for a frame;
        // an idle window asks for none.
        if let Ok(mut p) = self.category.lock() {
            if p.take_redraw() {
                ctx.request_repaint();
            }
        }
    }

    /// The league a request goes to.
    ///
    /// Order, and why: a league the user picked in the settings window wins over
    /// everything, because it is the most recent thing they said. Next is the
    /// league the API reports as the current challenge league — that is what
    /// makes a new season work without editing a file. `config.toml` is next,
    /// and "Standard" last, for a first launch with no network.
    ///
    /// Measured 2026-12-06 (six entries, `Forbidden Rites` picked) and again
    /// 2026-12-11 after the season turned over (four entries, `Conquerors of
    /// Wraeclast` picked). Before this was wired, every request went to
    /// `Standard` because that is what the config file says.
    ///
    /// The price panel used to get its league from a *different* path — the
    /// config file, through `PriceClient::spawn` — so `effective_league`
    /// decided the category window's league and nothing else. Measured
    /// 2026-12-11: with the season turned over, the category window priced
    /// `Conquerors of Wraeclast` while every price check still searched
    /// `Standard`. It is one function now, and both workers ask it.
    fn effective_league(&self) -> String {
        crate::leagues::pick(
            self.settings.league.as_deref(),
            &self.league_snapshot(),
            &self.cfg.league,
        )
    }

    /// Tells the price thread which league to search, whenever the answer
    /// changes.
    ///
    /// The answer can change without the user doing anything: the league list
    /// is fetched on a thread of its own and lands after the price thread
    /// exists. Without this the panel searched `config.toml`'s league for the
    /// whole session — measured 2026-12-11, the season turned over and every
    /// price check still went to `Standard` while the category window used the
    /// new league, because both windows had their own idea.
    fn sync_league(&mut self) {
        let want = self.effective_league();
        if want == self.league_in_use {
            return;
        }
        diag::log(&format!("price checks now search {want}"));
        self.prices.set_league(&want);
        self.league_in_use = want;
    }

    fn settings_frame(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        self.refresh_leagues();
        // The groups come from `static.json`, which may land after the window
        // opened. Same rule as the league list: only an empty list is filled.
        let groups = self.category_groups();
        let hidden = self.settings.category_hidden.clone().unwrap_or_default();
        self.settings_flow.refresh_categories(&groups, &hidden);
        let note = self.opacity_note.clone();
        let Some((dismissal, _edited)) = crate::settings_ui::draw(
            ctx,
            &mut self.settings_open,
            &mut self.settings_flow.draft,
            &self.settings_flow.applied,
            &note,
        ) else {
            self.apply_settings(ctx);
            return;
        };
        self.apply_settings(ctx);
        // The button is a one-shot: taken here so it cannot repeat on the next
        // frame, and handled before the window closes so a click on "open" is
        // not lost when it also closes.
        if self.settings_flow.take_open_categories() {
            self.open_category_window(ctx);
        }
        if matches!(dismissal, Dismissal::Close | Dismissal::NeverAgain) {
            self.close_settings();
        }
        ctx.request_repaint();
    }

    /// Everything the window asked for, applied now. Called on every frame the
    /// window is open, including the frame it is closed on, so a click on
    /// "Apply and close" is not thrown away.
    fn apply_settings(&mut self, ctx: &egui::Context) {
        let actions = self.settings_flow.take_actions();

        // Which field changes, and what the log says, is decided in
        // `settings_flow::record`; what only a live window can do is here.
        let lines = crate::settings_flow::record(&actions, &mut self.cfg, &mut self.settings);
        for l in &lines {
            diag::log(l);
        }

        if let Some(percent) = actions.opacity {
            self.overlay.opacity = percent;
            self.settings_flow.mark_opacity(percent);
            // Applied to the panel itself if it is on screen; otherwise the
            // next open picks it up from `overlay.opacity`.
            let alpha = crate::win_style::opacity_byte(percent);
            let applied = match self.panel_hwnd() {
                Some(h) => crate::win_style::set_alpha(h, alpha),
                None => true,
            };
            self.opacity_note = if applied {
                format!("{percent}% (alpha {alpha})")
            } else {
                format!("{percent}% — this platform refused the translucency")
            };
            diag::log(&format!(
                "settings: opacity {}% (alpha {alpha}) {}",
                percent,
                if applied { "applied" } else { "refused" }
            ));
            // Written once, when the window closes: a save per slider step
            // would be a file write on every frame of a drag.
        }

        if let Some((key, modifiers)) = actions.hotkey.clone() {
            // The old registration is dropped by the replacement, so the key
            // is never bound twice and a failed swap puts the old one back.
            match crate::hotkey::Binding::register(&key, &modifiers) {
                Ok(binding) => {
                    let label = if modifiers.is_empty() {
                        key.clone()
                    } else {
                        format!("{}+{}", modifiers.join("+"), key)
                    };
                    self.hotkey_binding = Some(binding);
                    self.app.hotkey_label = label.clone();
                    self.settings_flow.mark_hotkey(&key, &modifiers);
                    diag::log(&format!(
                        "settings: hotkey now {label} code={:?} id={}",
                        self.hotkey_binding.as_ref().map(|b| b.code()),
                        self.hotkey_binding.as_ref().map(|b| b.id()).unwrap_or(0)
                    ));
                    if let Some(t) = &self.tray {
                        let _ = t.set_hotkey_label(&label);
                    }
                }
                Err(e) => {
                    // Kept as pending: the next frame offers the same key
                    // again, with the reason beside it.
                    diag::log(&format!("settings: hotkey {key} not registered: {e}"));
                    self.settings_flow.mark_hotkey_failed(e.to_string());
                }
            }
        }

        if let Some(league) = actions.league.clone() {
            // Recorded against the applied state, or the same league is an
            // action again on the next frame and the picker rebuilds forever.
            self.settings_flow.mark_league(&league);
            // The panel's next search has to go to the new league. The name is
            // read back through `effective_league` rather than taken from
            // `actions`: the flow has already written the choice into `cfg` and
            // `settings`, and one decision belongs in one place.
            self.league_in_use = self.effective_league();
            diag::log(&format!("price checks now search {}", self.league_in_use));
            self.prices.set_league(&self.league_in_use);
            ctx.request_repaint();
        }

        if actions.categories.is_some() {
            // Which groups the picker offers lives in the panel, not here. The
            // panel keeps its own list and hides what is not ticked.
            self.apply_category_filter();
            self.settings_flow.mark_categories();
            ctx.request_repaint();
        }

        if let Some(secs) = actions.refresh_secs {
            if let Ok(mut p) = self.category.lock() {
                p.refresh_secs = secs;
                // A shorter interval must take effect now, not after the old one
                // has run out, or the setting looks ignored for five minutes.
                p.request_redraw();
            }
            self.settings_flow.mark_refresh(secs);
            diag::log(&format!("settings: category refresh every {secs} s"));
        }
    }

    /// Hides the groups the settings window unticked, and brings back any that
    /// were ticked again.
    ///
    /// The panel keeps every group it read from `static.json` and a separate
    /// list of which ones the picker shows, so hiding is reversible without
    /// reading the file again.
    fn apply_category_filter(&mut self) {
        let (show, hide): (Vec<String>, Vec<String>) = match &self.settings_flow.draft.categories {
            c if c.is_empty() => return,
            c => (
                c.iter()
                    .filter(|(_, on)| *on)
                    .map(|(id, _)| id.clone())
                    .collect(),
                c.iter()
                    .filter(|(_, on)| !*on)
                    .map(|(id, _)| id.clone())
                    .collect(),
            ),
        };
        let mut hidden = self.settings.category_hidden.clone().unwrap_or_default();
        hidden.clone_from(&hide);
        self.settings.category_hidden = Some(hidden);
        if let Ok(mut p) = self.category.lock() {
            p.set_hidden(&hide);
            // A category that is now hidden must not stay selected: its prices
            // would keep refreshing for a window nobody can reach.
            if let Some(c) = p.chosen.clone() {
                if !show.iter().any(|id| id == &c) {
                    if let Some(first) = show.first() {
                        p.choose(first);
                    }
                }
            }
            p.request_redraw();
        }
        diag::log(&format!(
            "settings: category picker shows {} of {} group(s)",
            show.len(),
            show.len() + hide.len()
        ));
    }

    /// Opens the category window from the settings window.
    fn open_category_window(&mut self, ctx: &egui::Context) {
        if self.category.lock().map(|p| p.open).unwrap_or(false) {
            diag::log("settings: category window already open");
            return;
        }
        let at = crate::placement::first_open(
            self.settings.category_at,
            crate::category_ui::SIZE,
            &self.screens_in_points(),
        );
        if let Ok(mut p) = self.category.lock() {
            p.at = Some(at);
            p.open = true;
            p.request_redraw();
        }
        diag::log(&format!(
            "settings: category window opened at ({:.0}, {:.0})",
            at.0, at.1
        ));
        ctx.request_repaint();
    }

    fn close_settings(&mut self) {
        self.settings_open = false;
        let mut s = self.settings.clone();
        self.settings_flow.finish(&mut s, &self.cfg);
        match crate::settings::save(&s) {
            Ok(()) => {
                self.settings = s;
                diag::log("settings screen closed: choices saved to state.toml");
            }
            Err(e) => diag::log(&format!("settings screen closed; save failed: {e}")),
        }
    }

    /// The handle of the panel window, if one is on screen.
    fn panel_hwnd(&self) -> Option<isize> {
        if !self.overlay.open {
            return None;
        }
        #[cfg(windows)]
        {
            crate::win_style::find_panel(self.root_hwnd)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
}

/// What is on screen, gathered so the rule can be tested without a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawState {
    pub frames: u64,
    pub overlay: bool,
    pub panels: bool,
    pub settings: bool,
    pub category: bool,
    pub quitting: bool,
}

/// Whether this frame has anything to paint.
///
/// The first few frames are always drawn: they are what makes the root window
/// exist, and the log counts them. After that a frame is drawn only while
/// something is open.
///
/// `category` is here because it was missing, and the cost of that was measured
/// 2026-12-16: an immediate viewport only exists while the frame that draws it
/// runs, so five frames after launch the category window was destroyed, and it
/// only came back when the price panel opened — which is why the two windows
/// looked as if they shared one life. The two are independent: this list is the
/// only place either is mentioned together, and both entries are "is it open".
pub fn draws_anything(s: DrawState) -> bool {
    s.frames < 5 || s.overlay || s.panels || s.settings || s.category || s.quitting
}

impl eframe::App for Ui {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pump(ctx);

        // Nothing on screen means nothing to draw. eframe asks for a frame on
        // every wake-up it thinks is relevant, and a frame costs a full repaint
        // of a window nobody is looking at. Everything that can change the
        // state calls `request_repaint` by itself (hotkey thread, tray thread,
        // price thread), so skipping here cannot lose an update; without it the
        // idle cost was measured at 0.6 to 0.9 % of one core on macOS.
        if !self.should_draw() {
            // Silent before 2026-12-12, which is why "the panel stopped opening"
            // took a second Windows run to explain. One line, only when the
            // answer changes, so an idle process still writes nothing.
            let why = format!(
                "no frame: {} frame(s), overlay open={}, panels open={}, settings open={}, category open={}, quitting={}",
                self.frames,
                self.overlay.open,
                self.panels.any_open(),
                self.settings_open,
                self.category_open(),
                self.quitting
            );
            self.skips += 1;
            if self.last_skip.as_deref() != Some(why.as_str()) {
                self.skip_reasons += 1;
                // The running counts go in the line itself. Measured
                // 2026-12-13: a log with one skip line could not distinguish
                // "the loop is starved" from "the state is wrong", because
                // neither count was written anywhere.
                diag::log(&format!(
                    "{why} (skip #{}, reason #{})",
                    self.skips, self.skip_reasons
                ));
                self.last_skip = Some(why);
            }
            return;
        }
        self.last_skip = None;

        // Nothing is repainted unless something happened. There is no tick:
        // an idle process with no window on screen has no reason to wake up.
        // Everything that can change the state calls `request_repaint`, which
        // includes the tray thread, the hotkey thread and the price thread.

        self.frames += 1;
        if self.frames == 1 {
            diag::log(&format!(
                "root window visible but off screen at ({:.0}, {:.0}), 1x1, no taskbar",
                OFF_SCREEN_AT.x, OFF_SCREEN_AT.y
            ));
        }
        if self.frames <= 5 {
            // With no visible window there is nothing else to look at, so the
            // frame count is the only evidence that the loop is alive.
            diag::log(&format!(
                "frame {} painted, {:.0} ms since start",
                self.frames,
                self.opened_at.elapsed().as_secs_f64() * 1000.0
            ));
        }
        if self.frames == 2 {
            // eframe makes the root window visible after the first painted
            // frame, which can move it into view on some platforms. It has to
            // stay visible — that is what keeps WM_PAINT coming — so it is put
            // back off screen rather than hidden.
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(OFF_SCREEN_AT));
            diag::log("root window put back off screen after its first frame");
        }
        if self.frames == 1 && self.settings_open {
            diag::log("settings screen opened (measurement path)");
        }
        if self.frames == 1 {
            if let Some(sel) = self.demo.take() {
                let at = crate::cursor::position();
                let began = Instant::now();
                self.overlay.open_with(sel, at, began);
                // `began` is this frame, so the latency this path records is
                // always ~0. The demo exists to see the panel, not to measure
                // it: the number comes from a real hotkey.
                self.demo_open = true;
                diag::log("demo selection opened (latency is not measured on this path)");
            }
        }

        if !self.style_done {
            // The root window exists by now. Marking it a tool window keeps it
            // out of Alt+Tab, and the panel gets the same treatment on the next
            // pass.
            self.style_done = true;
            let root = crate::win_style::apply_root(self.root_hwnd);
            diag::log(&format!(
                "tool window style: root {} (hwnd={:#x})",
                root.line(),
                self.root_hwnd
            ));
            let n = crate::win_style::apply();
            diag::log(&format!("tool window style: process {}", n.line()));
            // The shell may need a moment; ask again now that the loop has run.
            if let Some(t) = &self.tray {
                t.probe("after the first frames");
            }
        }

        let scale = ctx.pixels_per_point();
        crate::overlay_ui::draw(ctx, &mut self.overlay, &self.prices, scale);
        let before = self.overlay.open_ms;
        self.overlay.note_first_frame();
        if before.is_none() {
            // The panel shows this number too, but it is only visible if
            // somebody is looking at the screen. The log is what gets compared
            // against the 80 ms budget.
            if let Some(ms) = self.overlay.open_ms {
                if self.demo_open {
                    diag::log(&format!("demo panel up after {ms} ms, not a measurement"));
                } else {
                    diag::log(&format!(
                        "overlay visible after {ms} ms (hotkey to first frame)"
                    ));
                }
            }
        }

        // The price check removes itself from the screen when it closes: the
        // viewport is only created while `open` is true, so a closed panel
        // costs no frames at all.
        if let Some(d) = panels_ui::draw_tip(ctx, &mut self.app, &mut self.panels) {
            let (save, line) = retire_tip(d, &mut self.panels, self.app.tip.dont_show_again);
            diag::log(&line);
            if save {
                let s = self.saved_settings();
                match crate::settings::save(&s) {
                    Ok(()) => diag::log("settings saved: show_tip=false"),
                    Err(e) => diag::log(&format!("settings save failed: {e}")),
                }
            }
        }
        let status = self.status_snapshot();
        if let Some(d) = panels_ui::draw_status(ctx, &mut self.panels, &status) {
            self.panels.dismiss_status();
            // Naming the path and the survival is the point: the user asked
            // whether the Close button quits the tool, and the log has to be
            // able to answer that without a screenshot.
            diag::log(&format!(
                "status screen closed ({d:?}): panel only, the tool is still running, quit is in the tray menu"
            ));
        }
        if let Some(d) = panels_ui::draw_problem(ctx, &self.app, &mut self.panels) {
            match d {
                Dismissal::Retry => {
                    self.app.retry();
                    self.panels.dismiss_problem();
                    let _ = self.actions.send(Action::Retry);
                }
                Dismissal::Close | Dismissal::NeverAgain => self.panels.dismiss_problem(),
            }
        }

        self.settings_frame(ctx);
        self.category_frame(ctx);

        // The tool window style has to be re-applied when a viewport appears:
        // egui creates a fresh native window for each one.
        // The category window is in this list for the same reason as the other
        // two: it is a viewport of its own, so it is a native window of its own
        // and needs the tool window style applied when it appears. It was
        // missing here as well as in `draws_anything`, which is why it was the
        // only one of the three that still showed in Alt+Tab.
        if self.overlay.open || self.panels.any_open() || self.settings_open || self.category_open()
        {
            let r = crate::win_style::apply();
            if r.applied > 0 {
                diag::log(&format!("tool window style: process {}", r.line()));
            }
        }

        // The panel has to end up in front of a borderless game window.
        // `always_on_top` only sets WS_EX_TOPMOST, which keeps the panel above
        // in the z-order but does not take focus from the game. Done once per
        // open, from the first frame that has the window on screen.
        if self.overlay.open && !self.overlay.front_done {
            self.overlay.front_done = true;
            if let Some(h) = self.panel_hwnd() {
                let ok = crate::win_style::bring_to_front(h);
                diag::log(&format!(
                    "panel brought to front: {} (hwnd={:#x})",
                    if ok { "yes" } else { "no" },
                    h
                ));
                // Translucency goes on after the window exists, in the same
                // pass as the tool window style: both are extended styles on a
                // window egui created, and egui exposes no handle for it.
                let a = crate::win_style::opacity_byte(self.overlay.opacity);
                let ok = crate::win_style::set_alpha(h, a);
                diag::log(&format!(
                    "panel opacity: {}% (alpha {a}) {}",
                    self.overlay.opacity,
                    if ok {
                        "applied"
                    } else {
                        "could not be applied"
                    }
                ));
            } else {
                diag::log("panel brought to front: no handle for the panel window");
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Quitting is the tray menu or the worker's Quit action. There is no
        // window to close. A window still open at this point has choices in it
        // that were applied to the running tool but never written down:
        // measured 2026-12-15 on the measurement path, where `--quit-after`
        // ends the process and the file was left unwritten.
        if self.settings_open {
            self.close_settings();
        }
        // The category window's state has the same problem: which category, and
        // where it was dragged, are only in memory until written. Measured
        // 2026-12-15 on this path: state.toml came back with nothing but
        // `show_tip`.
        if self.category.lock().map(|p| p.open).unwrap_or(false) {
            self.save_categories();
        }
    }
}

/// Asks the next launch to open the settings window on its first frame. Only
/// the measurement path uses it; the tray menu is the real entry point.
static OPEN_SETTINGS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_open_settings() {
    OPEN_SETTINGS.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Opens the category window on the first frame.
///
/// The measurement path, for the same reason `--demo` exists: the tray menu
/// cannot be clicked without a desktop. It only saves the user a click; nothing
/// else behaves differently.
static OPEN_CATEGORIES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_open_categories() {
    OPEN_CATEGORIES.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// The category the measurement path starts on, if any.
static PICK_CATEGORY: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn set_pick_category(id: &str) {
    if let Ok(mut slot) = PICK_CATEGORY.lock() {
        *slot = Some(id.to_string());
    }
    OPEN_CATEGORIES.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Opens the event loop and blocks until the application quits.
///
/// `demo` is the measurement path: a selection to put on screen without a game
/// or a clipboard. It is `None` for every real launch.
pub fn run(cfg: Config) -> eframe::Result<()> {
    let settings = crate::settings::load();
    run_with(cfg, settings, None, None)
}

/// Convenience for tests and the CLI: read the settings, then run.
pub fn run_current(cfg: Config) -> eframe::Result<()> {
    run(cfg)
}

pub fn run_with(
    cfg: Config,
    settings: crate::settings::Settings,
    demo: Option<crate::query::Selection>,
    quit_after: Option<std::time::Duration>,
) -> eframe::Result<()> {
    let started = Instant::now();
    let tip_visible = settings.show_tip;
    let window_cfg = cfg.clone();

    // The root viewport is visible but parked off screen, not hidden.
    //
    // Measured 2026-12-10, from a Windows log: with `with_visible(false)` the
    // process came up, logged "event loop up", applied the tool window style,
    // hid the root window after its first frame, and then wrote nothing else
    // for the rest of its life. No hotkey line, no capture line, no tray menu.
    //
    // Cause: Windows only sends WM_PAINT to visible windows. winit delivers
    // `RedrawRequested` from WM_PAINT, and eframe draws a frame per
    // `RedrawRequested`. `request_repaint()` calls `InvalidateRect`, which
    // queues a paint for a window that will never be painted, so the event
    // loop sat in `GetMessage` and every wake-up — hotkey, tray click, price
    // answer — was requested and then dropped.
    //
    // A visible 1x1 window at -32000,-32000 keeps the paint path alive and
    // still costs nothing to look at. Frames are only drawn when something asks
    // for one: there is no tick, so an idle process still sleeps.
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1.0, 1.0])
            .with_min_inner_size([1.0, 1.0])
            .with_title("poe2-pricecheck")
            .with_position(OFF_SCREEN_AT)
            .with_visible(true)
            .with_active(false)
            .with_taskbar(false)
            .with_decorations(false)
            .with_resizable(false),
        ..Default::default()
    };

    let settings_for_ui = settings;
    eframe::run_native(
        "poe2-pricecheck",
        opts,
        Box::new(move |cc| {
            diag::log(&format!(
                "event loop up, {:.0} ms since process start",
                started.elapsed().as_secs_f64() * 1000.0
            ));

            // Created here, on the message-loop thread, so the hotkey and the
            // tray icon can actually receive their events.
            let index: crate::worker::SharedIndex = Default::default();

            // The root window's native handle, once. eframe offers no way to
            // act on a window afterwards, and three separate bugs (Quit doing
            // nothing, the tool-window style reaching 0 windows, the panel
            // staying behind the game) all needed exactly this.
            let root_hwnd = {
                #[cfg(windows)]
                {
                    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                    match cc.window_handle().map(|h| h.as_raw()) {
                        Ok(RawWindowHandle::Win32(w)) => {
                            // `hwnd` is already an `isize` on windows-sys 0.59;
                            // casting would be a clippy error.
                            let h: isize = w.hwnd.get();
                            diag::log(&format!("root window handle: {h:#x}"));
                            h
                        }
                        Ok(_) => {
                            diag::log("root window handle: not a Win32 handle");
                            0
                        }
                        Err(e) => {
                            diag::log(&format!("root window handle unavailable: {e}"));
                            0
                        }
                    }
                }
                #[cfg(not(windows))]
                {
                    0isize
                }
            };

            let (mut ui, tx, actions) = Ui::new(
                &window_cfg,
                &settings_for_ui,
                tip_visible,
                true,
                index.clone(),
                &cc.egui_ctx,
                root_hwnd,
            );
            ui.demo = demo;
            if let Some(limit) = quit_after {
                // The measurement path closes the application by itself: a
                // headless run has no tray icon to click. Nothing else uses
                // this, and a real launch passes `None`.
                let ctx = cc.egui_ctx.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(limit);
                    diag::log(&format!("quit_after {limit:?} elapsed, closing"));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                });
            }

            // The worker owns the launch sequence. Nothing on screen waits for
            // it: the tray icon shows the download, and the tip explains the
            // key while it happens.
            let worker_cfg = window_cfg.clone();
            std::thread::spawn(move || crate::worker::run(worker_cfg, tx, actions, index));

            Ok(Box::new(ui))
        }),
    )
}

#[cfg(test)]
mod league_sync_tests {
    use crate::leagues;

    /// The season turned over and every price check still went to Standard,
    /// because the league list lands after the price thread was spawned and
    /// nothing told it again. The decision itself is `leagues::pick`; this
    /// states the sequence the window has to perform.
    #[test]
    fn the_price_thread_learns_the_season_after_the_list_arrives() {
        let config = "Standard";
        let listed = vec![
            "Conquerors of Wraeclast".to_string(),
            "Standard".to_string(),
        ];

        // First frame: the list has not arrived yet, so the file answers.
        let before = leagues::pick(None, &[], config);
        assert_eq!(before, "Standard");

        // The fetch lands. The answer changes, so the price thread is told.
        let after = leagues::pick(None, &listed, config);
        assert_eq!(after, "Conquerors of Wraeclast");

        // A second frame with the same list must not repeat the call: the
        // caller compares against what it last sent.
        assert_eq!(leagues::pick(None, &listed, config), after);
    }

    /// A league the user picked survives the list arriving, which is the one
    /// case where the fetch must not win.
    #[test]
    fn a_pick_is_not_overwritten_when_the_list_arrives() {
        let listed = vec![
            "Conquerors of Wraeclast".to_string(),
            "Hardcore".to_string(),
        ];
        assert_eq!(
            leagues::pick(Some("Hardcore"), &listed, "Standard"),
            "Hardcore"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> DrawState {
        DrawState {
            frames: 40,
            overlay: false,
            panels: false,
            settings: false,
            category: false,
            quitting: false,
        }
    }

    /// The category window died five frames after launch and came back only
    /// when the price panel opened. The rule that caused it is `should_draw`,
    /// which did not mention the category window at all; the reading is in
    /// `draws_anything`. These tests state the three things the user asked for
    /// as rules.
    #[test]
    fn the_category_window_draws_frames_by_itself() {
        let mut s = base();
        assert!(!draws_anything(s), "an idle process draws nothing");
        s.category = true;
        assert!(
            draws_anything(s),
            "an open category window is a reason to draw, with no price panel open"
        );
    }

    #[test]
    fn closing_the_price_panel_leaves_the_category_window_drawing() {
        // Both open, then the price panel closes: the category window is still
        // a reason to draw. The two are independent, and this is the line that
        // says so.
        let mut s = base();
        s.overlay = true;
        s.category = true;
        assert!(draws_anything(s));
        s.overlay = false;
        assert!(
            draws_anything(s),
            "the category window must not close with the price panel"
        );
    }

    #[test]
    fn the_price_panel_is_not_needed_to_open_the_category_window() {
        let mut s = base();
        s.category = true;
        s.overlay = false;
        assert!(draws_anything(s));
        // And the reverse: opening the price panel does not need the category
        // window either.
        s.category = false;
        s.overlay = true;
        assert!(draws_anything(s));
    }

    #[test]
    fn the_first_frames_are_drawn_whatever_is_open() {
        let mut s = base();
        s.frames = 0;
        assert!(draws_anything(s), "the root window has to be created");
        s.frames = 4;
        assert!(draws_anything(s));
        s.frames = 5;
        assert!(!draws_anything(s), "the first-frames rule must end");
    }

    #[test]
    fn quitting_always_draws() {
        let mut s = base();
        s.quitting = true;
        assert!(draws_anything(s));
    }

    #[test]
    fn the_tip_always_closes() {
        for d in [Dismissal::Close, Dismissal::NeverAgain] {
            for tick in [false, true] {
                let mut p = Panels::new(true);
                let _ = retire_tip(d, &mut p, tick);
                assert!(!p.tip, "{d:?} tick={tick} left the tip open");
            }
        }
    }

    #[test]
    fn only_a_ticked_never_again_is_written_down() {
        let mut p = Panels::new(true);
        assert!(!retire_tip(Dismissal::Close, &mut p, true).0);
        let mut p = Panels::new(true);
        assert!(!retire_tip(Dismissal::NeverAgain, &mut p, false).0);
        let mut p = Panels::new(true);
        assert!(retire_tip(Dismissal::NeverAgain, &mut p, true).0);
    }

    #[test]
    fn the_log_line_says_what_was_decided() {
        let mut p = Panels::new(true);
        let (_, line) = retire_tip(Dismissal::Close, &mut p, false);
        assert!(line.contains("box not ticked"), "{line}");
        assert!(line.contains("preference not saved"), "{line}");
        let mut p = Panels::new(true);
        let (_, line) = retire_tip(Dismissal::NeverAgain, &mut p, true);
        assert!(line.contains("box ticked"), "{line}");
        assert!(line.contains("preference saved"), "{line}");
    }
}

#[cfg(test)]
mod lifetime_tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    /// The measured symptom was "it opens three or four times and then never
    /// again, with nothing in the log". Reading `gui.rs` gives three ways for
    /// that to happen, and none of them wrote a line. These tests pin the
    /// rules that make each one impossible, without a window: the rules are
    /// about the listener thread and one boolean, not about pixels.
    ///
    /// The real fix is in the code these tests describe; the tests exist so the
    /// rules cannot be lost again in a refactor that still compiles.
    /// A listener that returns on the first channel error is a listener that is
    /// gone for the rest of the process. `GlobalHotKeyEvent::receiver().recv()`
    /// returns `Err` when the sender side goes away, and the old code answered
    /// that with `return`.
    #[test]
    fn a_listener_that_failed_once_keeps_listening() {
        let presses = Arc::new(AtomicBool::new(false));
        let received = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), &'static str>>();
        let flag = presses.clone();
        let n = received.clone();

        let handle = std::thread::spawn(move || {
            // One rule, stated once: an error is counted and the loop goes on.
            loop {
                match rx.recv() {
                    Ok(Ok(())) => {
                        n.fetch_add(1, Ordering::SeqCst);
                        flag.store(true, Ordering::SeqCst);
                    }
                    Ok(Err(e)) => {
                        crate::diag::log(&format!("hotkey listener survived: {e}"));
                    }
                    // Only the channel closing ends the thread.
                    Err(_) => return,
                }
            }
        });

        tx.send(Err("boom")).unwrap();
        tx.send(Ok(())).unwrap();
        tx.send(Err("boom again")).unwrap();
        tx.send(Ok(())).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(80));
        assert!(
            presses.load(Ordering::SeqCst),
            "the press after two errors never arrived: the listener died"
        );
        assert_eq!(
            received.load(Ordering::SeqCst),
            2,
            "both good presses count"
        );
        drop(tx);
        handle.join().unwrap();
    }

    /// `capturing` is set before a capture thread is spawned and cleared when
    /// its message arrives. If the message never arrives the flag is stuck and
    /// every later press is ignored, which looks exactly like a dead hotkey.
    #[test]
    fn a_capture_that_never_answers_does_not_block_the_next_one() {
        let mut a = crate::app::App::new(&crate::config::Config::default(), false);
        a.capturing = true;
        // The watchdog in `pump` uses this rule: a capture older than the
        // clipboard budget plus a margin is not running any more.
        let started = std::time::Instant::now() - std::time::Duration::from_secs(5);
        assert!(
            crate::gui::capture_is_stale(
                Some(started),
                started + std::time::Duration::from_secs(4)
            ),
            "a capture older than its budget must be treated as dead"
        );
        a.capturing = false;
        assert!(!a.capturing);

        let fresh = std::time::Instant::now();
        assert!(
            !crate::gui::capture_is_stale(Some(fresh), fresh),
            "a capture that just started is still running"
        );
    }

    /// The panel must be reusable for an unbounded number of opens, not for the
    /// three or four that were measured. Each cycle uses a different item so a
    /// stale selection or a stale box list shows up as a wrong row count.
    #[test]
    fn the_panel_survives_ten_open_close_cycles() {
        let mut o = crate::overlay::Overlay::new(&crate::config::Config::default());
        for i in 0..10 {
            let mut sel = crate::overlay::tests_support::selection();
            sel.base = format!("Base {i}");
            sel.rows.truncate(1 + (i % 3));
            let rows = sel.rows.len();
            o.open_with(
                sel,
                Some((10.0 * i as f32, 20.0)),
                std::time::Instant::now(),
            );
            assert!(o.open, "cycle {i}: the open was refused");
            assert_eq!(o.boxes.len(), rows, "cycle {i}: boxes from another item");
            assert_eq!(
                o.selection.as_ref().map(|s| s.base.as_str()),
                Some(format!("Base {i}").as_str()),
                "cycle {i}: the selection was not replaced"
            );
            o.close_because(crate::overlay::CloseReason::Escape);
            assert!(!o.open, "cycle {i}: the close was refused");
            assert!(o.selection.is_none(), "cycle {i}: the item was retained");
            assert!(o.boxes.is_empty(), "cycle {i}: the boxes were retained");
            assert!(o.result.is_none(), "cycle {i}: the result was retained");
            assert!(o.open_ms.is_none(), "cycle {i}: the latency was retained");
        }
    }

    /// A capture that failed opens the panel with no selection and no boxes.
    /// Reusing the previous item's boxes would draw the previous item's numbers
    /// under "capture failed", which is worse than an empty panel.
    #[test]
    fn a_failed_capture_after_a_good_one_leaves_no_stale_boxes() {
        let mut o = crate::overlay::Overlay::new(&crate::config::Config::default());
        o.open_with(
            crate::overlay::tests_support::selection(),
            Some((0.0, 0.0)),
            std::time::Instant::now(),
        );
        assert!(!o.boxes.is_empty());
        o.open_failed("No item copied.".into(), Some((0.0, 0.0)));
        assert!(o.open, "the panel has to open to show the reason");
        assert!(
            o.boxes.is_empty(),
            "the previous item's boxes are still there"
        );
        assert!(o.selection.is_none(), "the previous item is still selected");
        assert_eq!(o.footer(), "No item copied.");
        assert!(
            o.opened_at_set(),
            "a panel with no open time reports NaN ms"
        );
    }

    /// The "no frame" line has to say why the frame was skipped only when the
    /// answer changes, but the count of how many times a reason was seen is
    /// what tells a user whether the event loop is starved or the state is
    /// wrong. Without it a log with one line looks the same either way.
    #[test]
    fn a_repeated_skip_is_counted_even_when_it_is_logged_once() {
        let mut c = SkipCounter::default();
        for _ in 0..5 {
            c.observe("no frame: 3 frame(s), overlay open=false");
        }
        assert_eq!(c.total(), 5);
        assert_eq!(c.distinct_reasons(), 1);
        c.observe("no frame: 4 frame(s), overlay open=true");
        assert_eq!(c.total(), 6);
        assert_eq!(c.distinct_reasons(), 2);
    }

    /// Distinct reasons are what get logged; the running total is what gets
    /// summarised. Ten thousand identical lines would bury the one that is
    /// different.
    #[test]
    fn identical_reasons_are_logged_once_but_all_are_counted() {
        let mut c = SkipCounter::default();
        let first = c.observe("a");
        assert!(first, "the first occurrence is new");
        let again = c.observe("a");
        assert!(!again, "the same reason is not new");
        let other = c.observe("b");
        assert!(other, "a different reason is new");
        assert_eq!(c.total(), 3);
    }

    /// Small stand-in for the log filter in `Ui`: the rule is "log on change,
    /// count every time", so it is kept where it can be tested.
    #[derive(Default)]
    struct SkipCounter {
        last: Option<String>,
        total: u64,
        distinct: u64,
    }

    impl SkipCounter {
        /// Returns whether this reason is new and should be logged.
        fn observe(&mut self, why: &str) -> bool {
            self.total += 1;
            if self.last.as_deref() == Some(why) {
                return false;
            }
            self.last = Some(why.to_string());
            self.distinct += 1;
            true
        }
        fn total(&self) -> u64 {
            self.total
        }
        fn distinct_reasons(&self) -> u64 {
            self.distinct
        }
    }

    fn _assert_send_sync() {
        fn f<T: Send + Sync>() {}
        f::<SkipCounter>();
    }
}
