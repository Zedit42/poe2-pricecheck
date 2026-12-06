//! The window.
//!
//! A double-click launch ends up here with no arguments. The window is a view
//! over `App` (see `src/app.rs`): it never decides what to download, when to
//! register the hotkey or what a failure means. It draws the state and sends
//! user actions back to the worker on a channel.
//!
//! Numbers that matter for Phase 5 are recorded here and nowhere else:
//! `first_frame_ms` (cold start) and the capture latency reported per item.

use crate::app::{App, Stage};
use crate::config::Config;
use crate::diag::{self, Problem};
use crate::overlay::Overlay;
use crate::prices::Client as PriceClient;
use crate::tray::{Shared as TraySignals, Tray};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

/// Messages from the worker thread to the window.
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
    /// The one-line summary kept in the window's "Recent" list.
    pub summary: String,
}

/// What the window asks the worker to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Retry,
    Quit,
}

pub struct Ui {
    pub app: App,
    rx: Receiver<Msg>,
    actions: Sender<Action>,
    tray: Option<Tray>,
    signals: TraySignals,
    /// Set when the tray asked for a quit; the worker stops on it too.
    pub quit_requested: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Held so the registration lives as long as the window. The manager's
    /// window is created on this thread, so the hotkey only fires while this
    /// thread runs its message loop: the window's own loop, which is why the
    /// registration happens here and not on the worker.
    ///
    /// Never read after construction on purpose: the field exists for its
    /// `Drop`, which unregisters the hotkey when the window closes.
    _hotkey: Option<crate::hotkey::Binding>,
    hotkey_error: Option<String>,
    cfg: Config,
    index: crate::worker::SharedIndex,
    tx: Sender<Msg>,
    overlay: Overlay,
    prices: PriceClient,
    /// Last hotkey press, so a held key does not open and close in a loop.
    last_press: Option<Instant>,
    /// Set by the hotkey listener thread, cleared by the frame that consumes
    /// it. A flag rather than a poll: waiting 250 ms for the next frame would
    /// spend a quarter of the 80 ms open budget before any work started.
    pressed: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Ui {
    /// Must be called on the thread that will run the window's message loop,
    /// otherwise the global hotkey and the tray icon never receive events.
    pub fn new(
        cfg: &Config,
        tip_visible: bool,
        tray_visible: bool,
        index: crate::worker::SharedIndex,
        ctx: &egui::Context,
    ) -> (Ui, Sender<Msg>, Receiver<Action>) {
        let (tx, rx) = channel();
        let (action_tx, action_rx) = channel();
        let signals = crate::tray::new_signals();

        let tray = if tray_visible {
            match Tray::install(signals.clone(), &cfg.hotkey_label()) {
                Ok(t) => Some(t),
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
                Ok(b) => (Some(b), None),
                Err(e) => {
                    diag::log(&format!("hotkey registration failed: {e}"));
                    (None, Some(e.to_string()))
                }
            };

        let quit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

        // The only place a trade request is ever sent from. It is created here,
        // with the window's context, so an answer repaints the panel instead of
        // waiting for the next unrelated frame.
        let prices = PriceClient::spawn(cfg, ctx.clone());

        // One thread blocks on the hotkey channel and asks for a frame. This
        // is what makes the open budget reachable: the window is asleep
        // between presses instead of waking every 250 ms to look.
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
                                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                                ctx.request_repaint();
                            }
                        }
                        Err(_) => return,
                    }
                }
            });
        }

        (
            Ui {
                app: App::new(cfg, tip_visible),
                rx,
                actions: action_tx,
                tray,
                signals,
                quit_requested: quit,
                _hotkey: hotkey,
                hotkey_error,
                cfg: cfg.clone(),
                index,
                tx: tx.clone(),
                overlay: Overlay::new(cfg),
                prices,
                last_press: None,
                pressed: pressed.clone(),
            },
            tx,
            action_rx,
        )
    }

    /// Takes the flag the listener thread set. Taking it clears it, so one
    /// press opens one panel.
    fn hotkey_pressed(&self) -> bool {
        self.pressed
            .swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    /// Applies every message that arrived since the last frame.
    fn pump(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Stage(s) => self.app.stage = s,
                Msg::Captured(line) => {
                    self.app.capturing = false;
                    self.app.push_capture(line);
                }
                Msg::Item(cap) => {
                    self.app.capturing = false;
                    let Captured {
                        selection,
                        at,
                        began,
                        error,
                        summary,
                    } = *cap;
                    self.app.push_capture(summary);
                    self.overlay.capture_error = error;
                    match selection {
                        Some(sel) => self.overlay.open_with(sel, at, began),
                        None => {
                            // Nothing was captured: the panel opens anyway and
                            // says why, which is better than a hotkey that
                            // silently does nothing.
                            self.overlay.selection = None;
                            self.overlay.open = true;
                            self.overlay.at = at;
                        }
                    }
                }
                Msg::Failed(p, detail) => {
                    diag::log_origin(p, &detail);
                    self.app.fail(p);
                }
            }
        }

        // Tray clicks arrive on another thread as flags.
        if crate::tray::Signals::take(&self.signals.quit) {
            self.quit_requested
                .store(true, std::sync::atomic::Ordering::SeqCst);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if crate::tray::Signals::take(&self.signals.open) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }

        // A hotkey that could not be registered is a user-facing problem, not
        // a log line: the whole tool is one key.
        if let Some(e) = self.hotkey_error.take() {
            self.app.fail(Problem::HotkeyUnavailable);
            diag::log(&format!("hotkey unavailable: {e}"));
        }

        // A second press closes the panel instead of capturing again: the
        // same key toggles, which is what every tool of this kind does.
        let pressed = self.hotkey_pressed();
        let first = crate::overlay_ui::debounce_last(self.last_press);
        if pressed && first && self.app.stage == Stage::Ready && self.overlay.open {
            self.last_press = Some(Instant::now());
            self.overlay.close();
        } else if pressed && first && self.app.stage == Stage::Ready && !self.app.capturing {
            self.last_press = Some(Instant::now());
            self.app.capturing = true;
            let began = Instant::now();
            let at = crate::cursor::position();
            let cfg = self.cfg.clone();
            let index = self.index.clone();
            let tx = self.tx.clone();
            std::thread::spawn(move || match crate::worker::capture_item(&cfg, &index) {
                Ok(sel) => {
                    let (matched, total) = sel.matched_and_total();
                    let summary = format!(
                        "{} | {} | {} rows | {}/{} matched | {} ms",
                        sel.rarity.map_or("Unknown", |r| r.as_str()),
                        sel.name.as_deref().unwrap_or("(no name)"),
                        sel.rows.len(),
                        matched,
                        total,
                        began.elapsed().as_millis()
                    );
                    diag::log(&format!(
                        "overlay opened in {} ms (hotkey to selection)",
                        began.elapsed().as_millis()
                    ));
                    let _ = tx.send(Msg::Item(Box::new(Captured {
                        selection: Some(sel),
                        at,
                        began,
                        error: None,
                        summary,
                    })));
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
                }
            });
        }

        // Edits need a new count; the price thread does the coalescing.
        self.overlay.apply_boxes();
        self.overlay.poll(&self.prices);
        if self.overlay.take_dirty() {
            self.overlay.ask(&self.prices);
        }

        // Keep the icon in step with the state.
        if let Some(tray) = &mut self.tray {
            let want = self.app.tray_state();
            if tray.state() != want {
                let _ = tray.set_state(want);
            }
        }
    }
}

impl eframe::App for Ui {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pump(ctx);

        // Idle cost: the main window sleeps until something happens. The
        // hotkey listener thread calls `request_repaint` on a press, a price
        // answer repaints too, and the 250 ms tick is kept only as a safety net
        // for the tray icon's state. Without the tick the window would be a
        // true zero-CPU idle, but a missed tray transition is worse than a
        // wake-up four times a second.
        ctx.request_repaint_after(std::time::Duration::from_millis(250));

        // The panel draws itself in its own viewport and does not depend on
        // this window's frame, so it is drawn first: the 80 ms budget is
        // measured from the press to the panel's first frame.
        let scale = ctx.pixels_per_point();
        crate::overlay_ui::draw(ctx, &mut self.overlay, &self.prices, scale);
        self.overlay.note_first_frame();

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(6.0);
            ui.heading("poe2-pricecheck");
            ui.label(egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).weak());
            ui.add_space(8.0);

            match &self.app.stage {
                Stage::Starting => {
                    ui.label("Starting...");
                }
                Stage::Downloading { done, of } => {
                    ui.label(diag_message_like("Downloading game data."));
                    let frac = *done as f32 / *of as f32;
                    ui.add(egui::ProgressBar::new(frac).text(format!("{done} of {of}")));
                    ui.weak("This happens once. Later launches start instantly.");
                }
                Stage::Ready => {
                    ui.label(
                        egui::RichText::new(format!(
                            "Ready. Press {} with an item under the cursor.",
                            self.app.hotkey_label
                        ))
                        .strong(),
                    );
                }
                Stage::Failed(p) => {
                    ui.label(
                        egui::RichText::new(p.message())
                            .color(egui::Color32::from_rgb(210, 70, 70)),
                    );
                    if let Some(h) = p.hint() {
                        ui.weak(h);
                    }
                    ui.add_space(6.0);
                    if ui.button("Retry").clicked() {
                        self.app.retry();
                        let _ = self.actions.send(Action::Retry);
                    }
                }
            }

            if self.app.tip.visible {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label("How to use it");
                ui.label("1. The game must run in borderless windowed mode.");
                ui.label("2. Hover an item in your inventory or stash.");
                ui.label(format!(
                    "3. Press {}. A price check opens next to the cursor.",
                    self.app.hotkey_label
                ));
                ui.checkbox(&mut self.app.tip.dont_show_again, "Do not show this again");
                if ui.button("Got it").clicked() {
                    let save = self.app.tip.dismiss();
                    if save {
                        let s = crate::settings::Settings { show_tip: false };
                        if let Err(e) = crate::settings::save(&s) {
                            diag::log(&format!("settings save failed: {e}"));
                        }
                    }
                }
            }

            if !self.app.recent.is_empty() {
                ui.add_space(10.0);
                ui.separator();
                ui.label("Recent");
                for line in &self.app.recent {
                    ui.monospace(line);
                }
            }

            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("Quit").clicked() {
                        self.quit_requested
                            .store(true, std::sync::atomic::Ordering::SeqCst);
                        let _ = self.actions.send(Action::Quit);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    ui.weak("Closing the window keeps the tool running in the tray.");
                });
            });
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // A window close is not a quit: the hotkey must keep working, which is
        // what the user expects from a price check tool. The tray Quit or the
        // Quit button end the process.
    }
}

fn diag_message_like(s: &str) -> egui::RichText {
    egui::RichText::new(s)
}

/// Opens the window and blocks until it closes.
pub fn run(cfg: Config, tip_visible: bool) -> eframe::Result<()> {
    let started = Instant::now();
    let window_cfg = cfg.clone();

    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([cfg.overlay_width as f32, 420.0])
            .with_min_inner_size([380.0, 320.0])
            .with_title("poe2-pricecheck"),
        ..Default::default()
    };

    eframe::run_native(
        "poe2-pricecheck",
        opts,
        Box::new(move |cc| {
            // Nothing here is a measurement yet; Phase 5 turns this into the
            // cold start number.
            diag::log(&format!(
                "window open, {:.0} ms since process start",
                started.elapsed().as_secs_f64() * 1000.0
            ));
            let _ = &cc;

            // Created here, on the message-loop thread, so the hotkey and the
            // tray icon can actually receive their events.
            let index: crate::worker::SharedIndex = Default::default();
            let (ui, tx, actions) =
                Ui::new(&window_cfg, tip_visible, true, index.clone(), &cc.egui_ctx);

            // The worker owns the launch sequence. The window is already on
            // screen while the data downloads: that is where the "feels fast"
            // part comes from, the network never blocks the first paint.
            let worker_cfg = window_cfg.clone();
            std::thread::spawn(move || crate::worker::run(worker_cfg, tx, actions, index));

            Ok(Box::new(ui))
        }),
    )
}
