//! Drawing the settings window.
//!
//! Only the drawing: what a control means is in `settings_panel.rs`, where it
//! can be tested without a screen. The window is a viewport like the others and
//! produces no frames when it is closed.

use crate::panels_ui::Dismissal;
use crate::settings_panel::{Draft, MODIFIERS};
use eframe::egui;

/// Draws the window when it is open. Returns the dismissal, if any.
///
/// `applied` is the state the application is currently using; the returned
/// [`Draft`] is what the boxes hold now, and the caller compares the two.
pub fn draw(
    ctx: &egui::Context,
    open: &mut bool,
    draft: &mut Draft,
    applied: &Draft,
    opacity_note: &str,
) -> Option<(Dismissal, Draft)> {
    if !*open {
        return None;
    }
    let mut answer: Option<Dismissal> = None;
    let mut keep = true;

    let builder = egui::ViewportBuilder::default()
        .with_title("poe2-pricecheck settings")
        .with_inner_size([420.0, 520.0])
        .with_decorations(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        .with_active(true);

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("settings"),
        builder,
        |ctx, _class| {
            egui::CentralPanel::default()
                .frame(crate::overlay_ui::panel_frame())
                .show(ctx, |ui| {
                    ui.heading("Settings");
                    ui.add_space(8.0);

                    // ---- opacity, with live preview ----------------------
                    ui.label(egui::RichText::new("Panel opacity").strong());
                    let mut percent = draft.opacity;
                    let slider = ui.add(
                        egui::Slider::new(&mut percent, 20..=100)
                            .suffix("%")
                            .clamping(egui::SliderClamping::Always),
                    );
                    if slider.changed() {
                        draft.opacity = percent;
                    }
                    if !opacity_note.is_empty() {
                        ui.label(
                            egui::RichText::new(opacity_note)
                                .color(crate::overlay_ui::theme::MUTED)
                                .size(10.0),
                        );
                    }
                    ui.add_space(10.0);

                    // ---- hotkey ------------------------------------------
                    ui.label(egui::RichText::new("Hotkey").strong());
                    ui.horizontal(|ui| {
                        let mods = draft.modifiers.clone();
                        for name in MODIFIERS {
                            let mut on = mods.iter().any(|m| m == name);
                            if ui.checkbox(&mut on, name).changed() {
                                draft.toggle_modifier(name, on);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("key");
                        ui.add(
                            egui::TextEdit::singleline(&mut draft.hotkey)
                                .desired_width(70.0)
                                .hint_text("."),
                        );
                        ui.label(
                            egui::RichText::new(format!("registers {}", draft.hotkey_label()))
                                .color(crate::overlay_ui::theme::MUTED)
                                .size(10.0),
                        );
                    });
                    // A key the game cannot bind is named here, not silently
                    // ignored: the box would otherwise look accepted.
                    if let Err(e) = draft.hotkey_is_valid() {
                        ui.label(
                            egui::RichText::new(e)
                                .color(crate::overlay_ui::theme::BAD)
                                .size(10.0),
                        );
                    }
                    ui.add_space(10.0);

                    // ---- league ------------------------------------------
                    ui.label(egui::RichText::new("League").strong());
                    if draft.leagues.is_empty() {
                        ui.label(
                            egui::RichText::new("the league list has not arrived yet")
                                .color(crate::overlay_ui::theme::MUTED)
                                .size(10.0),
                        );
                        // The current value is still shown, so a failed fetch
                        // does not look like an empty setting.
                        ui.label(
                            egui::RichText::new(&draft.league)
                                .color(crate::overlay_ui::theme::HEADLINE),
                        );
                    } else {
                        egui::ComboBox::from_id_salt("league")
                            .selected_text(draft.league.clone())
                            .show_ui(ui, |ui| {
                                for l in &draft.leagues {
                                    ui.selectable_value(&mut draft.league, l.clone(), l);
                                }
                            });
                    }
                    ui.add_space(10.0);

                    // ---- categories --------------------------------------
                    ui.label(egui::RichText::new("Categories").strong());
                    if draft.categories.is_empty() {
                        ui.label(
                            egui::RichText::new("the group list has not arrived yet (static.json)")
                                .color(crate::overlay_ui::theme::MUTED)
                                .size(10.0),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new(
                                "which groups the category window offers. A hidden group \
                                 costs nothing: it is never requested.",
                            )
                            .color(crate::overlay_ui::theme::MUTED)
                            .size(10.0),
                        );
                        // A grid of ticks, not a list: fourteen rows of a name
                        // and a box is two columns of dead space in a 420 wide
                        // window.
                        egui::Grid::new("categories")
                            .num_columns(4)
                            .spacing([10.0, 2.0])
                            .show(ui, |ui| {
                                for (i, (id, on)) in draft.categories.iter_mut().enumerate() {
                                    ui.checkbox(on, id.as_str());
                                    if (i + 1) % 4 == 0 {
                                        ui.end_row();
                                    }
                                }
                            });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("refresh every").size(10.0));
                            let mut secs = draft.refresh_secs;
                            let slider = ui.add(
                                egui::Slider::new(
                                    &mut secs,
                                    crate::category_panel::MIN_REFRESH_SECS..=1800,
                                )
                                .suffix(" s")
                                .clamping(egui::SliderClamping::Always),
                            );
                            if slider.changed() {
                                draft.refresh_secs = secs;
                            }
                        });
                        if ui.button("Open the category window").clicked() {
                            draft.open_categories = true;
                        }
                        if let Err(e) = crate::config::check_category_refresh(draft.refresh_secs) {
                            ui.label(
                                egui::RichText::new(e.to_string())
                                    .color(crate::overlay_ui::theme::BAD)
                                    .size(10.0),
                            );
                        }
                    }
                    ui.add_space(12.0);

                    ui.separator();
                    ui.horizontal(|ui| {
                        let changed = draft != applied;
                        if ui
                            .add_enabled(changed, egui::Button::new("Apply and close"))
                            .clicked()
                        {
                            answer = Some(Dismissal::Close);
                            keep = false;
                        }
                        if ui.button("Close").clicked() {
                            answer = Some(Dismissal::Close);
                            keep = false;
                        }
                        if changed {
                            ui.label(
                                egui::RichText::new("unsaved")
                                    .color(crate::overlay_ui::theme::WARN)
                                    .size(10.0),
                            );
                        }
                    });
                });

            if ctx.input(|i| i.key_pressed(egui::Key::Escape))
                || ctx.input(|i| i.viewport().close_requested())
            {
                answer = Some(Dismissal::Close);
                keep = false;
            }
        },
    );

    if keep {
        return None;
    }
    Some((answer.unwrap_or(Dismissal::Close), draft.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::settings::Settings;

    fn draft() -> Draft {
        Draft::from(
            &Config::default(),
            &Settings::default(),
            &["Runes of Aldur".into(), "Standard".into()],
        )
    }

    #[test]
    fn a_closed_window_draws_nothing() {
        let ctx = egui::Context::default();
        let mut open = false;
        let mut d = draft();
        let applied = d.clone();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            assert!(draw(ctx, &mut open, &mut d, &applied, "").is_none());
        });
    }

    #[test]
    fn a_frame_with_the_window_draws_without_panicking() {
        let ctx = egui::Context::default();
        let mut open = true;
        let mut d = draft();
        let applied = d.clone();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            assert!(
                draw(ctx, &mut open, &mut d, &applied, "80%").is_none(),
                "a frame without a click leaves it open"
            );
        });
        assert!(open);
    }

    /// The window must draw even when the league list never arrived, which is
    /// the state a failed fetch leaves it in.
    #[test]
    fn an_empty_league_list_still_draws() {
        let ctx = egui::Context::default();
        let mut open = true;
        let mut d = draft();
        d.leagues.clear();
        let applied = d.clone();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let _ = draw(ctx, &mut open, &mut d, &applied, "");
        });
    }

    /// A key that cannot be bound must draw with an error, not panic.
    #[test]
    fn an_unbindable_key_still_draws() {
        let ctx = egui::Context::default();
        let mut open = true;
        let mut d = draft();
        d.hotkey = "not a key".into();
        let applied = d.clone();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let _ = draw(ctx, &mut open, &mut d, &applied, "");
        });
    }
}

#[cfg(test)]
mod category_frame_tests {
    use super::*;
    use crate::config::Config;
    use crate::settings::Settings;

    fn draft() -> Draft {
        let mut d = Draft::from(&Config::default(), &Settings::default(), &[]);
        d.refresh_categories(
            &["Breach", "Ritual"]
                .iter()
                .map(|id| crate::category::Group {
                    id: id.to_string(),
                    label: id.to_string(),
                    tags: vec![format!("{id}-tag")],
                })
                .collect::<Vec<_>>(),
            &[],
        );
        d
    }

    fn frame(d: &mut Draft, open: &mut bool) -> Option<(Dismissal, Draft)> {
        let ctx = egui::Context::default();
        let applied = d.clone();
        let mut out = None;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            out = draw(ctx, open, d, &applied, "");
        });
        out
    }

    /// The window has to draw with the category grid, the interval slider and
    /// the button on it. A panic here is a window the user can never open.
    #[test]
    fn a_frame_with_the_category_section_draws() {
        let mut d = draft();
        let mut open = true;
        assert!(frame(&mut d, &mut open).is_none());
        assert!(open);
    }

    /// The groups arrive on a thread of their own. An empty list must draw the
    /// "not arrived yet" line rather than an empty grid.
    #[test]
    fn a_frame_without_groups_draws() {
        let mut d = Draft::from(&Config::default(), &Settings::default(), &[]);
        let mut open = true;
        assert!(frame(&mut d, &mut open).is_none());
    }

    /// Fourteen groups in a four column grid: the row break must not panic on
    /// the last partial row.
    #[test]
    fn fourteen_groups_draw() {
        let mut d = Draft::from(&Config::default(), &Settings::default(), &[]);
        d.refresh_categories(
            &(0..14)
                .map(|i| crate::category::Group {
                    id: format!("g{i}"),
                    label: format!("Group {i}"),
                    tags: vec![format!("t{i}")],
                })
                .collect::<Vec<_>>(),
            &[],
        );
        let mut open = true;
        assert!(frame(&mut d, &mut open).is_none());
        assert_eq!(d.visible_categories().len(), 14);
    }
}
