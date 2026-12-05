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
use crate::tray::{Shared as TraySignals, Tray};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

/// Messages from the worker thread to the window.
pub enum Msg {
    Stage(Stage),
    Captured(String),
    Failed(Problem, String),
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
    hotkey: Option<crate::hotkey::Binding>,
    hotkey_error: Option<String>,
    cfg: Config,
    index: crate::worker::SharedIndex,
    tx: Sender<Msg>,
}

impl Ui {
    /// Must be called on the thread that will run the window's message loop,
    /// otherwise the global hotkey and the tray icon never receive events.
    pub fn new(
        cfg: &Config,
        tip_visible: bool,
        tray_visible: bool,
        index: crate::worker::SharedIndex,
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

        (
            Ui {
                app: App::new(cfg, tip_visible),
                rx,
                actions: action_tx,
                tray,
                signals,
                quit_requested: quit,
                hotkey,
                hotkey_error,
                cfg: cfg.clone(),
                index,
                tx: tx.clone(),
            },
            tx,
            action_rx,
        )
    }

    /// Drains pending hotkey events. Returns true when the key was pressed.
    fn hotkey_pressed(&self) -> bool {
        if self.hotkey.is_none() {
            return false;
        }
        let rx = global_hotkey::GlobalHotKeyEvent::receiver();
        let mut pressed = false;
        while let Ok(e) = rx.try_recv() {
            if e.state() == global_hotkey::HotKeyState::Pressed {
                pressed = true;
            }
        }
        pressed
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

        if self.hotkey_pressed() && self.app.stage == Stage::Ready && !self.app.capturing {
            self.app.capturing = true;
            let cfg = self.cfg.clone();
            let index = self.index.clone();
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let line = match crate::worker::capture_once(&cfg, &index) {
                    Ok(summary) => summary,
                    Err(e) => format!("capture failed: {e}"),
                };
                let _ = tx.send(Msg::Captured(line));
            });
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

        // Idle cost target (<0.1% CPU) is met by waking up four times a second
        // instead of continuously. egui only repaints on input otherwise.
        ctx.request_repaint_after(std::time::Duration::from_millis(250));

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
            let (ui, tx, actions) = Ui::new(&window_cfg, tip_visible, true, index.clone());

            // The worker owns the launch sequence. The window is already on
            // screen while the data downloads: that is where the "feels fast"
            // part comes from, the network never blocks the first paint.
            let worker_cfg = window_cfg.clone();
            std::thread::spawn(move || crate::worker::run(worker_cfg, tx, actions, index));

            Ok(Box::new(ui))
        }),
    )
}
