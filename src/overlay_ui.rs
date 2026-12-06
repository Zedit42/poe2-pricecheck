//! Drawing the price check panel.
//!
//! All the decisions live in `overlay.rs`; this file only puts them on screen.
//! The overlay is a second egui viewport, created with `show_viewport_immediate`
//! so it is redrawn only while it is open: when the panel closes the viewport is
//! destroyed and no frame is produced for it, which is where the idle CPU
//! target comes from.

use crate::boxes::Pair;
use crate::overlay::{Overlay, OPEN_BUDGET_MS, REPEAT_GUARD};
use crate::prices::Client;
use crate::query::Row;
use eframe::egui;
use std::time::Instant;

/// Where a panel opens when there is no cursor position to anchor to. Only
/// the tip and the failure panel use it; the price check always has one.
pub const PLACEHOLDER_AT: egui::Pos2 = egui::pos2(80.0, 80.0);

/// The frame every panel shares: opaque, one pixel border, no rounding. A
/// translucent overlay over a game is hard to read, and per-pixel alpha is
/// what costs GPU time in the tools this replaces.
pub fn panel_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(egui::Color32::from_rgb(24, 25, 28))
        .stroke(egui::Stroke::new(
            1.0_f32,
            egui::Color32::from_rgb(70, 72, 80),
        ))
        .inner_margin(egui::Margin::same(10.0_f32))
}

/// Draws the panel if it is open.
///
/// The position is no longer "next to the cursor": measured 2026-12-12, the
/// panel opened half off a second monitor that way. `o.at` now holds a position
/// chosen by `placement`, which keeps it on a monitor, and a drag updates it.
pub fn draw(ctx: &egui::Context, o: &mut Overlay, client: &Client, ui_scale: f32) {
    if !o.open {
        return;
    }
    let Some(at) = o.at else {
        return;
    };

    let mut keep_open = true;
    let mut reason = crate::overlay::CloseReason::Other;
    // Kept so the caller can convert window points to the physical pixels the
    // monitor query returns. Off by the scale factor, a "fits on screen" test
    // passes when the panel is actually half off it.
    o.scale = ui_scale.max(0.1);
    let size = egui::vec2(o.size.0 * ui_scale, o.size.1 * ui_scale);
    let builder = egui::ViewportBuilder::default()
        .with_title("poe2-pricecheck")
        .with_inner_size(size)
        .with_position(egui::pos2(at.0, at.1))
        .with_decorations(false)
        .with_transparent(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(true)
        .with_active(true);

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("overlay"),
        builder,
        |ctx, _class| {
            // Panel background: opaque on purpose. A translucent overlay over a
            // game is hard to read, and per-pixel alpha is what costs GPU time
            // in the tools this replaces.
            egui::CentralPanel::default()
                .frame(panel_frame())
                .show(ctx, |ui| {
                    if body(ui, ctx, o, client, ui_scale) {
                        reason = crate::overlay::CloseReason::Button;
                        keep_open = false;
                    }
                });

            let first = ctx.input(|i| i.time) > 0.0;
            if first && o.open_ms.is_none() {
                o.note_first_frame();
            }

            // Where the window is. Written back on close, and used to follow a
            // drag: the window manager moves the window, egui only reports it.
            if let Some(rect) = ctx.input(|i| i.viewport().outer_rect) {
                let p = (rect.min.x, rect.min.y);
                if crate::placement::moved_enough((at.0, at.1), p) {
                    o.moved_to = Some(p);
                }
            }

            // ESC closes. The panel never takes keyboard focus from the game
            // until the user clicks inside it, so ESC only arrives once the
            // panel is focused; the close button is always available.
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                reason = crate::overlay::CloseReason::Escape;
                keep_open = false;
            }
            // The window manager's own close (Alt+F4) takes the same path.
            if ctx.input(|i| i.viewport().close_requested()) {
                reason = crate::overlay::CloseReason::Other;
                keep_open = false;
            }
        },
    );

    if !keep_open {
        o.close_because(reason);
    }
}

/// A strip at the top of the panel that moves the window when dragged.
///
/// The panel has no title bar (`with_decorations(false)`), so without this there
/// is nothing to grab and the remembered position could never be set. A drag is
/// what writes the position into `state.toml` on close.
fn drag_strip(ctx: &egui::Context, ui: &mut egui::Ui) {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 8.0),
        egui::Sense::click_and_drag(),
    );
    let fill = if response.hovered() || response.dragged() {
        egui::Color32::from_rgb(58, 60, 68)
    } else {
        egui::Color32::from_rgb(40, 41, 46)
    };
    ui.painter().rect_filled(rect, 0.0, fill);
    if response.dragged() {
        // The hint is only sent for a window that has focus; the panel takes
        // focus when the user clicks in it, which is exactly when a drag starts.
        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
}

/// Draws the body. Returns whether the Close button was pressed.
fn body(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    o: &mut Overlay,
    client: &Client,
    scale: f32,
) -> bool {
    let mut close = false;
    drag_strip(ctx, ui);
    ui.horizontal(|ui| {
        ui.heading("Price check");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Close").clicked() {
                close = true;
            }
            if let Some(ms) = o.open_ms {
                let text = format!("opened in {ms} ms");
                if ms <= OPEN_BUDGET_MS {
                    ui.weak(text);
                } else {
                    ui.colored_label(egui::Color32::from_rgb(200, 160, 60), text);
                }
            }
        });
    });

    if o.selection.is_none() {
        ui.label(egui::RichText::new(o.footer()).weak());
        return close;
    }

    {
        let sel = o.selection.as_ref().unwrap();
        ui.label(
            egui::RichText::new(format!(
                "{} | {} | {}",
                sel.rarity.map_or("Unknown", |r| r.as_str()),
                sel.name.as_deref().unwrap_or("(no name)"),
                sel.base
            ))
            .strong(),
        );
    }
    ui.add_space(4.0);
    ui.label(egui::RichText::new(o.footer()).weak());
    ui.add_space(2.0);
    ui.label(egui::RichText::new(o.result_line()).weak());
    ui.separator();

    let ratio_presets = o.spec.ratio_presets.clone();
    let mut toggle: Option<(usize, bool)> = None;
    let mut pseudo_toggle: Option<(usize, bool)> = None;
    let mut ratio: Option<(usize, u32)> = None;

    egui::ScrollArea::vertical()
        .max_height(380.0 * scale)
        .show(ui, |ui| {
            let rows: Vec<Row> = o
                .selection
                .as_ref()
                .map(|s| s.rows.clone())
                .unwrap_or_default();
            for (i, row) in rows.iter().enumerate() {
                let Some(pair) = o.boxes.get_mut(i) else {
                    continue;
                };
                if row_line(ui, i, row, pair, &ratio_presets, &mut ratio) {
                    toggle = Some((i, !row.include));
                }
            }

            let pseudo: Vec<(String, bool)> = o
                .selection
                .as_ref()
                .map(|s| {
                    s.pseudo
                        .iter()
                        .map(|p| (p.label.clone(), p.include))
                        .collect()
                })
                .unwrap_or_default();
            if !pseudo.is_empty() {
                ui.add_space(6.0);
                ui.separator();
                ui.label(egui::RichText::new("Derived (pseudo)").strong());
                for (i, (label, include)) in pseudo.iter().enumerate() {
                    let Some(pair) = o.pseudo_boxes.get_mut(i) else {
                        continue;
                    };
                    egui::Grid::new(format!("pseudo{i}"))
                        .num_columns(2)
                        .show(ui, |ui| {
                            let mut inc = *include;
                            if ui.checkbox(&mut inc, "").changed() {
                                pseudo_toggle = Some((i, inc));
                            }
                            ui.horizontal(|ui| {
                                ui.label(label);
                                boxes_row(ui, pair);
                            });
                        });
                }
            }
        });

    if let Some((i, v)) = toggle {
        o.toggle_row(i, v);
    }
    if let Some((i, v)) = pseudo_toggle {
        o.toggle_pseudo(i, v);
    }
    if let Some((i, pct)) = ratio {
        o.apply_ratio(i, pct);
    }
    let _ = client;

    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("Reset").clicked() {
            o.reset();
        }
        if ui.button("Close").clicked() {
            close = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(r) = &o.result {
                ui.weak(format!("{} ms", r.took_ms));
            }
        });
    });
    close
}

/// One mod line: checkbox, label, min/max, ratio buttons.
fn row_line(
    ui: &mut egui::Ui,
    index: usize,
    row: &Row,
    pair: &mut Pair,
    presets: &[u32],
    ratio: &mut Option<(usize, u32)>,
) -> bool {
    let mut toggle = false;
    egui::Grid::new(format!("row{}", row.stat_id))
        .num_columns(2)
        .striped(true)
        .show(ui, |ui| {
            let mut include = row.include;
            // A line with no number cannot be filtered; its box is disabled so
            // the user is not offered a control that would do nothing.
            let enabled = row.n_values > 0;
            ui.add_enabled_ui(enabled, |ui| {
                if ui.checkbox(&mut include, "").changed() {
                    toggle = true;
                }
            });
            ui.vertical(|ui| {
                let mut text = egui::RichText::new(&row.label);
                if !enabled {
                    text = text.weak();
                }
                ui.label(text);
                ui.horizontal(|ui| {
                    boxes_row(ui, pair);
                    for pct in presets {
                        if ui
                            .small_button(format!("{pct}%"))
                            .on_hover_text("set min to this share of the item's value")
                            .clicked()
                        {
                            *ratio = Some((index, *pct));
                        }
                    }
                });
                if row.n_values > 1 {
                    ui.label(
                        egui::RichText::new(format!(
                            "line has {} values - filtering #{}",
                            row.n_values,
                            row.value_index + 1
                        ))
                        .weak()
                        .small(),
                    );
                }
                if !row.band_valid() {
                    ui.colored_label(
                        egui::Color32::from_rgb(200, 160, 60),
                        "min is not below max",
                    );
                }
            });
        });
    toggle
}

/// The two value boxes. They accept text because both ends may be empty.
fn boxes_row(ui: &mut egui::Ui, pair: &mut Pair) {
    ui.add(
        egui::TextEdit::singleline(&mut pair.min)
            .desired_width(58.0)
            .hint_text("min"),
    );
    ui.label("to");
    ui.add(
        egui::TextEdit::singleline(&mut pair.max)
            .desired_width(58.0)
            .hint_text("max"),
    );
}

/// Time a hotkey press is ignored after the previous one, so a held key does
/// not open and close the panel in a loop.
pub fn debounce_last(last: Option<Instant>) -> bool {
    match last {
        Some(t) => t.elapsed() >= REPEAT_GUARD,
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_hotkey_is_ignored_inside_the_guard() {
        assert!(debounce_last(None), "the first press always counts");
        assert!(
            !debounce_last(Some(Instant::now())),
            "a press one millisecond later is the same press"
        );
        let old = Instant::now() - REPEAT_GUARD - std::time::Duration::from_millis(5);
        assert!(debounce_last(Some(old)));
    }
}

#[cfg(test)]
mod headless {
    use super::*;
    use crate::config::Config;
    use crate::overlay::Overlay;
    use crate::parser::ModSource;
    use crate::prices::Client;
    use crate::query::{FilterValue, Row, Selection, Spec};

    fn selection() -> Selection {
        let mut sel = Selection {
            rows: vec![
                Row {
                    stat_id: "explicit.stat_1".into(),
                    category: "explicit".into(),
                    label: "+41(36-40)% to Fire Resistance".into(),
                    source: ModSource::Explicit,
                    value: FilterValue::new(41.0, false),
                    window: None,
                    n_values: 1,
                    value_index: 0,
                    min: Some(29.0),
                    max: Some(53.0),
                    include: true,
                    reduced_swap: false,
                },
                Row {
                    stat_id: "explicit.stat_2".into(),
                    category: "explicit".into(),
                    label: "Adds 9(6-10) to 17(12-17) Physical Damage to Attacks".into(),
                    source: ModSource::Explicit,
                    value: FilterValue::new(13.0, false),
                    window: None,
                    n_values: 2,
                    value_index: 0,
                    min: Some(9.0),
                    max: Some(17.0),
                    include: false,
                    reduced_swap: false,
                },
            ],
            pseudo: Vec::new(),
            base: "Ruby Ring".into(),
            name: None,
            rarity: Some(crate::parser::Rarity::Rare),
            unmatched: vec!["a line the parser could not name".into()],
            no_value: vec!["Iron Grip".into()],
            spec: Spec::default(),
        };
        let _ = &mut sel;
        sel
    }

    /// The drawing code must survive a frame with a real selection: a panic
    /// here is a window that never appears, which no unit test of the state
    /// would catch.
    #[test]
    fn a_frame_with_two_rows_draws_without_panicking() {
        let ctx = egui::Context::default();
        let cfg = Config::default();
        let client = Client::spawn(&cfg, ctx.clone());
        let mut o = Overlay::new(&cfg);
        o.open_with(selection(), Some((100.0, 100.0)), Instant::now());

        let input = egui::RawInput::default();
        let _ = ctx.run(input, |ctx| draw(ctx, &mut o, &client, 1.0));

        assert!(o.open, "a frame without a close request keeps it open");
        assert!(o.open_ms.is_some(), "the first frame records its latency");
    }

    #[test]
    fn a_closed_overlay_draws_nothing_and_costs_nothing() {
        let ctx = egui::Context::default();
        let cfg = Config::default();
        let client = Client::spawn(&cfg, ctx.clone());
        let mut o = Overlay::new(&cfg);

        let input = egui::RawInput::default();
        let _ = ctx.run(input, |ctx| draw(ctx, &mut o, &client, 1.0));
        assert!(!o.open);
        assert!(o.open_ms.is_none(), "no frame, no number to report");
    }

    #[test]
    fn escape_closes_the_panel() {
        let ctx = egui::Context::default();
        let cfg = Config::default();
        let client = Client::spawn(&cfg, ctx.clone());
        let mut o = Overlay::new(&cfg);
        o.open_with(selection(), Some((10.0, 10.0)), Instant::now());

        // First frame so the viewport exists, then an Escape press.
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            draw(ctx, &mut o, &client, 1.0)
        });
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        });
        let _ = ctx.run(input, |ctx| draw(ctx, &mut o, &client, 1.0));
        assert!(!o.open, "Escape must close the panel");
    }
}
