//! Drawing the category window.
//!
//! Only the drawing: what a click means is in `category_panel.rs`, where it can
//! be tested without a screen. One viewport, created only while the window is
//! open, so a closed window costs no frames at all.
//!
//! The refresh interval is read here because it is shown next to the status:
//! a user who wonders why the numbers have not moved needs to see both.

use crate::category_panel::{Panel, Status};
use eframe::egui;

/// The window's size, in points. Shared with `gui.rs` so the placement maths and
/// the drawn window cannot disagree.
pub const SIZE: (f32, f32) = (300.0, 380.0);

/// What the drawing asks the application to do.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Actions {
    /// Fetch the chosen category now, from the top.
    pub refresh: bool,
    /// Close the window. Not the tool: that is the tray menu.
    pub close: bool,
}

/// Draws the window when it is open. Returns what the user asked for.
///
/// `groups` are the ones read from `static.json`; the caller hands them in so
/// this function does not need the file system.
pub fn draw(ctx: &egui::Context, panel: &mut Panel) -> Option<Actions> {
    if !panel.open {
        return None;
    }
    let mut actions = Actions::default();
    let at = panel.at.unwrap_or((
        crate::overlay_ui::PLACEHOLDER_AT.x + 40.0,
        crate::overlay_ui::PLACEHOLDER_AT.y + 40.0,
    ));

    let builder = egui::ViewportBuilder::default()
        .with_title("poe2-pricecheck categories")
        .with_inner_size([SIZE.0, SIZE.1])
        .with_position([at.0, at.1])
        .with_decorations(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        // `ViewportCommand::StartDrag` is a no-op on a window without focus:
        // `egui-winit` checks `window.has_focus()` before calling
        // `drag_window()`. The price panel has this flag and the category
        // window did not, so switching the drag to the same code without it
        // would have made the window not move at all.
        .with_active(true);

    let open_flag = panel.open;
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("categories"),
        builder,
        |ctx, _class| {
            egui::CentralPanel::default()
                .frame(crate::overlay_ui::panel_frame())
                .show(ctx, |ui| {
                    // ---- the drag handle, and the close button -----------
                    let bar = ui.allocate_response(
                        egui::vec2(ui.available_width(), 18.0),
                        egui::Sense::click_and_drag(),
                    );
                    ui.painter().rect_filled(
                        bar.rect,
                        egui::Rounding::same(crate::overlay_ui::theme::ROUNDING),
                        crate::overlay_ui::theme::BAR,
                    );
                    // The window manager moves the window, and egui only
                    // reports where it ended up. This is the same drag the
                    // price panel uses, and it is not a preference:
                    // `Response::drag_delta` is the delta since the drag
                    // *started*, not since the last frame, so
                    // `rect.min + drag_delta()` adds the whole travel again on
                    // every frame and the window overshoots and snaps back.
                    // Measured 2026-12-16 on a Windows drag: the window shook,
                    // and the cause was that one line.
                    if bar.drag_started() {
                        panel.drag_frames = 0;
                        panel.drag_writes = 0;
                    }
                    let outer = ctx
                        .input(|i| i.viewport().outer_rect)
                        .map(|r| (r.min.x, r.min.y));
                    match panel.drag_step(bar.dragged(), bar.drag_stopped(), outer) {
                        crate::category_panel::Drag::Move => {
                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                        crate::category_panel::Drag::Finish => {
                            crate::diag::log(&panel.drag_report());
                        }
                        crate::category_panel::Drag::None => {}
                    }

                    ui.horizontal(|ui| {
                        let mut chosen = panel.chosen.clone();
                        egui::ComboBox::from_id_salt("category")
                            .selected_text(
                                panel
                                    .selected()
                                    .map(|g| g.label.clone())
                                    .unwrap_or_else(|| "choose a category".to_string()),
                            )
                            .show_ui(ui, |ui| {
                                for g in panel
                                    .groups
                                    .iter()
                                    .filter(|g| panel.is_visible(&g.id))
                                    .cloned()
                                    .collect::<Vec<_>>()
                                {
                                    // Requests in the label: Runes is 22 of
                                    // them, and finding that out by waiting is
                                    // worse than reading it.
                                    let text = format!("{} ({} requests)", g.label, g.requests());
                                    if ui
                                        .selectable_value(&mut chosen, Some(g.id.clone()), text)
                                        .clicked()
                                    {
                                        // Applied below, once the combo is
                                        // closed: changing it mid-draw would
                                        // rebuild the list being drawn.
                                    }
                                }
                            });
                        if let Some(id) = chosen {
                            panel.choose(&id);
                        }
                        if ui.small_button("Refresh").clicked() {
                            actions.refresh = true;
                        }
                        if ui.small_button("x").clicked() {
                            actions.close = true;
                        }
                    });

                    ui.add_space(4.0);
                    let status = panel.status.label();
                    let colour = match &panel.status {
                        Status::Failed(_) => crate::overlay_ui::theme::BAD,
                        Status::Ready { .. } => crate::overlay_ui::theme::MUTED,
                        _ => crate::overlay_ui::theme::TEXT,
                    };
                    ui.label(
                        egui::RichText::new(format!(
                            "{status} · refresh every {}",
                            span_text(panel.refresh_secs)
                        ))
                        .color(colour)
                        .size(10.0),
                    );

                    ui.add_space(4.0);
                    if panel.chosen.is_none() {
                        ui.label(
                            egui::RichText::new("Pick the mechanic you are running.")
                                .color(crate::overlay_ui::theme::MUTED),
                        );
                    }
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        if panel.quotes.is_empty()
                            && panel.chosen.is_some()
                            && !matches!(panel.status, Status::Working { .. })
                        {
                            ui.label(
                                egui::RichText::new("nothing priced")
                                    .color(crate::overlay_ui::theme::MUTED),
                            );
                        }
                        for q in &panel.quotes {
                            ui.horizontal(|ui| {
                                // The name, not the tag: the tag is
                                // `breach-splinter`, which nobody reads.
                                ui.label(
                                    egui::RichText::new(pretty(&q.tag))
                                        .color(crate::overlay_ui::theme::TEXT),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} {}",
                                                crate::overlay_ui::price_text(q.amount),
                                                short_currency(&q.currency)
                                            ))
                                            .monospace()
                                            .color(crate::overlay_ui::theme::HEADLINE),
                                        );
                                        ui.label(
                                            egui::RichText::new(&q.age)
                                                .size(9.0)
                                                .color(crate::overlay_ui::theme::MUTED),
                                        );
                                    },
                                );
                            });
                        }
                    });
                });

            // ESC closes the window, the same as the x: the panel is not the
            // tool, and a window that cannot be dismissed from the keyboard is
            // the wrong shape for something that sits over a game.
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                actions.close = true;
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                actions.close = true;
            }
        },
    );

    // Writing the flag back means a viewport that the window manager closed
    // (alt+F4, a lost session) also leaves the panel closed rather than
    // reopening on the next frame.
    if actions.close && open_flag {
        panel.close();
    }
    Some(actions)
}

/// `breach-splinter` -> `Breach Splinter`.
///
/// The exchange endpoint answers in tags, which is what a query needs and not
/// what a person reads. Title-casing the hyphens is exact for every tag in
/// `static.json` that was measured (`breach-splinter`, `lavish-wombgift`,
/// `neural-catalyst`), so no lookup table is carried.
pub fn pretty(tag: &str) -> String {
    tag.split('-')
        .map(|word| {
            let mut c = word.chars();
            match c.next() {
                Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `exalted` -> `ex`, `divine` -> `div`: the number matters more than the word.
pub fn short_currency(c: &str) -> &str {
    match c {
        "exalted" => "ex",
        "divine" => "div",
        "chaos" => "chaos",
        "alch" => "alch",
        other => other,
    }
}

/// `300` -> `5 min`, `45` -> `45 s`. Whole units only: a refresh interval is
/// not a precise quantity.
pub fn span_text(secs: u64) -> String {
    if secs >= 3600 && secs.is_multiple_of(3600) {
        format!("{} h", secs / 3600)
    } else if secs >= 60 {
        format!("{} min", secs / 60)
    } else {
        format!("{secs} s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::category::Group;
    use crate::exchange::Quote;

    fn panel_with_prices() -> Panel {
        let mut p = Panel::default();
        p.set_groups(vec![Group {
            id: "Breach".into(),
            label: "Breach".into(),
            tags: vec!["breach-splinter".into(), "breachstone".into()],
        }]);
        p.open();
        p.choose("Breach");
        p.begin();
        p.batch_done(
            0,
            vec![Quote {
                tag: "breach-splinter".into(),
                amount: 1.0,
                currency: "exalted".into(),
                offers: 4,
                newest: None,
                age: "12 min ago".into(),
            }],
            1000,
        );
        p
    }

    #[test]
    fn a_closed_window_draws_nothing() {
        let ctx = egui::Context::default();
        let mut p = panel_with_prices();
        p.close();
        assert!(draw(&ctx, &mut p).is_none());
    }

    #[test]
    fn the_window_draws_without_panicking() {
        let ctx = egui::Context::default();
        let mut p = panel_with_prices();
        let _ = ctx.run(Default::default(), |ctx| {
            let _ = draw(ctx, &mut p);
        });
    }

    #[test]
    fn a_tag_becomes_a_readable_name() {
        assert_eq!(pretty("breach-splinter"), "Breach Splinter");
        assert_eq!(pretty("lavish-wombgift"), "Lavish Wombgift");
        assert_eq!(pretty("breachstone"), "Breachstone");
        assert_eq!(pretty(""), "");
    }

    #[test]
    fn currencies_are_shortened_only_where_it_helps() {
        assert_eq!(short_currency("exalted"), "ex");
        assert_eq!(short_currency("divine"), "div");
        // Anything unknown is shown as it is rather than guessed at.
        assert_eq!(short_currency("verisium"), "verisium");
    }

    #[test]
    fn an_interval_is_written_in_whole_units() {
        assert_eq!(span_text(300), "5 min");
        assert_eq!(span_text(45), "45 s");
        assert_eq!(span_text(3600), "1 h");
        assert_eq!(span_text(90), "1 min");
    }
}
