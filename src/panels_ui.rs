//! Drawing the tip and the failure panel.
//!
//! Both are separate viewports that exist only while they are needed. The
//! decisions are in `panels.rs`; this file only puts them on screen.

use crate::app::{App, Stage};
use crate::overlay_ui::{panel_frame, PLACEHOLDER_AT};
use crate::panels::{Panels, Status};
use eframe::egui;

/// What the user asked for in a panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dismissal {
    /// Closed, keep the preference as it is.
    Close,
    /// Closed, and the tip must not come back.
    NeverAgain,
    Retry,
}

/// Draws the first-run tip when it is open. Returns the dismissal, if any.
pub fn draw_tip(ctx: &egui::Context, app: &mut App, panels: &mut Panels) -> Option<Dismissal> {
    if !panels.tip {
        return None;
    }
    let mut answer = Some(Dismissal::Close);
    let mut keep = true;

    let builder = egui::ViewportBuilder::default()
        .with_title("poe2-pricecheck")
        .with_inner_size([360.0, 250.0])
        .with_position(PLACEHOLDER_AT)
        .with_decorations(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        .with_active(true);

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("tip"),
        builder,
        |ctx, _class| {
            egui::CentralPanel::default()
                .frame(panel_frame())
                .show(ctx, |ui| {
                    ui.heading("How to use it");
                    ui.add_space(6.0);
                    ui.label("1. The game must run in borderless windowed mode.");
                    ui.label("2. Hover an item in your inventory or stash.");
                    ui.label(format!(
                        "3. Press {}. A price check opens next to the cursor.",
                        app.hotkey_label
                    ));
                    ui.add_space(10.0);
                    ui.checkbox(&mut app.tip.dont_show_again, "Do not show this again");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Got it").clicked() {
                            answer = Some(if app.tip.dont_show_again {
                                Dismissal::NeverAgain
                            } else {
                                Dismissal::Close
                            });
                            keep = false;
                        }
                    });
                });

            if ctx.input(|i| i.key_pressed(egui::Key::Escape))
                || ctx.input(|i| i.viewport().close_requested())
            {
                keep = false;
            }
        },
    );

    if keep {
        return None;
    }
    Some(answer.unwrap_or(Dismissal::Close))
}

/// Draws the failure panel when it is open.
pub fn draw_problem(ctx: &egui::Context, app: &App, panels: &mut Panels) -> Option<Dismissal> {
    if !panels.problem {
        return None;
    }
    let Stage::Failed(problem) = &app.stage else {
        return None;
    };
    let mut answer = None;
    let mut keep = true;

    let builder = egui::ViewportBuilder::default()
        .with_title("poe2-pricecheck")
        .with_inner_size([420.0, 180.0])
        .with_position(PLACEHOLDER_AT)
        .with_decorations(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        .with_active(true);

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("problem"),
        builder,
        |ctx, _class| {
            egui::CentralPanel::default()
                .frame(panel_frame())
                .show(ctx, |ui| {
                    ui.label(
                        egui::RichText::new(problem.message())
                            .color(egui::Color32::from_rgb(210, 70, 70))
                            .strong(),
                    );
                    if let Some(h) = problem.hint() {
                        ui.add_space(4.0);
                        ui.label(h);
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Retry").clicked() {
                            answer = Some(Dismissal::Retry);
                            keep = false;
                        }
                        if ui.button("Close").clicked() {
                            answer = Some(Dismissal::Close);
                            keep = false;
                        }
                    });
                });

            if ctx.input(|i| i.key_pressed(egui::Key::Escape))
                || ctx.input(|i| i.viewport().close_requested())
            {
                keep = false;
            }
        },
    );

    if keep {
        return None;
    }
    Some(answer.unwrap_or(Dismissal::Close))
}

/// Draws the status screen. It is the only window a ready tool can show, so it
/// is plain text: what the tool is doing, what the hotkey is, where the log is.
pub fn draw_status(ctx: &egui::Context, panels: &mut Panels, status: &Status) -> Option<Dismissal> {
    if !panels.status {
        return None;
    }
    let mut answer = None;

    let builder = egui::ViewportBuilder::default()
        .with_title("poe2-pricecheck status")
        .with_inner_size([440.0, 300.0])
        .with_position(PLACEHOLDER_AT)
        .with_decorations(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        .with_active(true);

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("status"),
        builder,
        |ctx, _class| {
            egui::CentralPanel::default()
                .frame(panel_frame())
                .show(ctx, |ui| {
                    ui.heading(format!("poe2-pricecheck {}", status.version));
                    ui.add_space(6.0);

                    egui::Grid::new("status").num_columns(2).show(ui, |ui| {
                        ui.label("State");
                        ui.label(egui::RichText::new(&status.state).strong());
                        ui.end_row();

                        ui.label("Hotkey");
                        ui.label(format!(
                            "press {} with an item under the cursor",
                            status.hotkey
                        ));
                        ui.end_row();

                        ui.label("Game data");
                        ui.label(&status.data);
                        ui.end_row();

                        ui.label("Last capture");
                        ui.label(status.last_capture.as_deref().unwrap_or("none yet"));
                        ui.end_row();
                    });

                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Log file").strong());
                    ui.label(egui::RichText::new(&status.log_path).monospace().small());
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Close").clicked() {
                            answer = Some(Dismissal::Close);
                        }
                    });
                });

            if ctx.input(|i| i.key_pressed(egui::Key::Escape))
                || ctx.input(|i| i.viewport().close_requested())
            {
                answer = Some(Dismissal::Close);
            }
        },
    );

    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::Problem;

    fn app_with(stage: Stage) -> App {
        let mut a = App::new(&crate::config::Config::default(), true);
        a.stage = stage;
        a
    }

    #[test]
    fn a_closed_panel_draws_nothing() {
        let ctx = egui::Context::default();
        let mut app = app_with(Stage::Ready);
        let mut panels = Panels::new(false);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            assert!(draw_tip(ctx, &mut app, &mut panels).is_none());
            assert!(draw_problem(ctx, &app, &mut panels).is_none());
        });
    }

    #[test]
    fn a_frame_with_the_tip_draws_without_panicking() {
        let ctx = egui::Context::default();
        let mut app = app_with(Stage::Ready);
        let mut panels = Panels::new(true);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let _ = draw_tip(ctx, &mut app, &mut panels);
        });
        assert!(panels.tip, "a frame without a click leaves the tip open");
    }

    #[test]
    fn the_status_screen_draws_and_stays_open_without_a_click() {
        let ctx = egui::Context::default();
        let mut panels = Panels::new(false);
        panels.open_status();
        let status = Status {
            state: "ready".into(),
            hotkey: ".".into(),
            data: "all three files present".into(),
            last_capture: None,
            log_path: "/tmp/pricecheck.log".into(),
            version: "0.4.0".into(),
        };
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            assert!(draw_status(ctx, &mut panels, &status).is_none());
        });
        assert!(panels.status, "a frame without a click leaves it open");
    }

    #[test]
    fn a_closed_status_screen_draws_nothing() {
        let ctx = egui::Context::default();
        let mut panels = Panels::new(false);
        let status = Status {
            state: "ready".into(),
            hotkey: ".".into(),
            data: "-".into(),
            last_capture: None,
            log_path: "-".into(),
            version: "0.4.0".into(),
        };
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            assert!(draw_status(ctx, &mut panels, &status).is_none());
        });
    }

    #[test]
    fn a_frame_with_a_failure_draws_without_panicking() {
        let ctx = egui::Context::default();
        let app = app_with(Stage::Failed(Problem::NoNetwork));
        let mut panels = Panels::new(false);
        panels.on_stage(&Stage::Failed(Problem::NoNetwork));
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let _ = draw_problem(ctx, &app, &mut panels);
        });
        assert!(panels.problem);
    }
}
