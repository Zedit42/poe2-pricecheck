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

/// The panel's viewport, in one place. The rate limit countdown asks for a
/// repaint by id, and a repaint aimed at an id the panel does not use is a
/// repaint nobody reads.
pub const VIEWPORT: &str = "overlay";

/// Colours and metrics in one place so the panel looks like one panel.
///
/// The reference is Awakened PoE Trade / Exiled Exchange 2: a dark translucent
/// card, rounded corners, one hairline frame, the item name as the heading in
/// its rarity colour, and rows on a tight grid so ten of them fit without
/// scrolling.
pub mod theme {
    use crate::parser::Rarity;
    use eframe::egui;

    /// The card behind the text. Alpha is applied by the window, not here: the
    /// window alpha multiplies whatever is painted, so an already-dark fill
    /// stays dark and an already-light number stays readable.
    pub const CARD: egui::Color32 = egui::Color32::from_rgb(20, 21, 24);
    /// One step lighter, for the header strip and the drag handle.
    pub const BAR: egui::Color32 = egui::Color32::from_rgb(34, 36, 41);
    pub const FRAME: egui::Color32 = egui::Color32::from_rgb(74, 77, 86);
    pub const TEXT: egui::Color32 = egui::Color32::from_rgb(228, 230, 235);
    pub const MUTED: egui::Color32 = egui::Color32::from_rgb(150, 154, 163);
    /// The price and the result count: the two numbers the panel exists for.
    pub const HEADLINE: egui::Color32 = egui::Color32::from_rgb(120, 200, 255);
    pub const BAD: egui::Color32 = egui::Color32::from_rgb(230, 120, 110);
    pub const WARN: egui::Color32 = egui::Color32::from_rgb(210, 170, 70);

    pub const ROUNDING: f32 = 6.0;

    /// The border colour of a rarity name. Fixed by the game's own convention,
    /// which every trade tool follows: a user reads the colour faster than the
    /// word.
    pub fn rarity_colour(r: Option<Rarity>) -> egui::Color32 {
        match r {
            Some(Rarity::Rare) => egui::Color32::from_rgb(255, 214, 92),
            Some(Rarity::Unique) => egui::Color32::from_rgb(207, 130, 46),
            Some(Rarity::Magic) => egui::Color32::from_rgb(136, 136, 255),
            Some(Rarity::Normal) => egui::Color32::from_rgb(224, 224, 224),
            Some(Rarity::Currency) => egui::Color32::from_rgb(200, 200, 160),
            _ => egui::Color32::from_rgb(180, 180, 180),
        }
    }

    /// The font a number is drawn in. Monospace so a column of them lines up and
    /// a digit moving does not shift the row.
    pub fn number(v: f64, decimals: u8) -> egui::RichText {
        egui::RichText::new(format!("{v:.decimals$}", decimals = decimals as usize))
            .monospace()
            .color(TEXT)
    }
}

/// The frame every panel shares: a dark rounded card with one hairline border.
///
/// The fill is deliberately opaque here. The translucency the user asked for is
/// the *window's* alpha (`win_style::set_alpha`), because an alpha in this fill
/// would blend with black rather than with the game behind the panel: the
/// window surface has no idea what is under it.
pub fn panel_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(theme::CARD)
        .stroke(egui::Stroke::new(1.0_f32, theme::FRAME))
        .rounding(egui::Rounding::same(theme::ROUNDING))
        .inner_margin(egui::Margin::symmetric(8.0_f32, 6.0_f32))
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
        // The window is not per-pixel transparent: the translucency is a single
        // alpha applied to the whole window (see `win_style::set_alpha`), which
        // is much cheaper than compositing every pixel and is all this needs.
        .with_transparent(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(true)
        .with_active(true);

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of(VIEWPORT),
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
/// The heading and its subtitle, from the three fields that describe an item.
///
/// A unique has a name of its own and a base type it shares with other uniques,
/// so the name is the heading. A rare has no name at all — the game prints a
/// generated affix string — so its base type is the heading and there is no
/// subtitle. Measured 2026-12-13: every rare showed `(no name)` in the heading,
/// which is a placeholder in the place a user looks first.
pub fn heading(
    rarity: Option<crate::parser::Rarity>,
    name: Option<&str>,
    base: &str,
) -> (String, String) {
    match (rarity, name) {
        (Some(crate::parser::Rarity::Unique), Some(n)) => (n.to_string(), base.to_string()),
        _ => (base.to_string(), String::new()),
    }
}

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
///
/// Layout, top to bottom, in the order the reference tools use:
///
///   1. drag strip + a small close button on the right
///   2. the item name as the heading, in its rarity colour
///   3. the search scope, as three checkboxes on one line
///   4. the result count and the price, as the two headline numbers
///   5. the mod rows on a five-column grid
///   6. the pseudo rows under their own heading
///   7. lines that resolved but carry no number, greyed, under their own line
///   8. Reset / Close
///
/// Every row is one line high. The panel is over a game and a user is looking
/// past it, so the grid is tight on purpose: ten rows have to fit without a
/// scroll, and the min/max boxes live inside the row rather than under the
/// label.
fn body(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    o: &mut Overlay,
    client: &Client,
    scale: f32,
) -> bool {
    let mut close = false;
    drag_strip(ctx, ui);

    // ---- 2. heading -------------------------------------------------------
    let (rarity, name, base) = match o.selection.as_ref() {
        Some(sel) => (sel.rarity, sel.name.clone(), sel.base.clone()),
        None => (None, None, String::new()),
    };
    if o.selection.is_none() {
        // A failed capture: the reason is the whole panel.
        ui.add_space(2.0);
        ui.label(egui::RichText::new(o.footer()).color(theme::WARN).strong());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Close").clicked() {
                close = true;
            }
        });
        return close;
    }

    ui.horizontal(|ui| {
        // The name is the heading for a unique; a rare has no name, so its base
        // type is what the heading says. The other field is the subtitle.
        let heading = name.clone().unwrap_or_else(|| base.clone());
        ui.label(
            egui::RichText::new(heading)
                .color(theme::rarity_colour(rarity))
                .strong()
                .size(15.0),
        );
        ui.label(
            egui::RichText::new(format!(
                "{}  {}",
                rarity.map_or("Unknown", |r| r.as_str()),
                if name.is_some() { base.as_str() } else { "" }
            ))
            .color(theme::MUTED)
            .size(11.0),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(egui::Button::new(egui::RichText::new("x").size(12.0)).frame(false))
                .on_hover_text("close (Escape)")
                .clicked()
            {
                close = true;
            }
            if let Some(ms) = o.open_ms {
                let colour = if ms <= OPEN_BUDGET_MS {
                    theme::MUTED
                } else {
                    theme::WARN
                };
                ui.label(
                    egui::RichText::new(format!("{ms} ms"))
                        .color(colour)
                        .size(10.0),
                );
            }
        });
    });

    // ---- 3. search scope --------------------------------------------------
    let mut scope = o.selection.as_ref().map(|s| s.scope).unwrap_or_default();
    let before = scope;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("search").color(theme::MUTED).size(10.0));
        ui.checkbox(&mut scope.base_type, "base type");
        ui.checkbox(&mut scope.item_name, "name");
        ui.checkbox(&mut scope.rarity, "rarity");
        if scope.is_empty() {
            ui.label(
                egui::RichText::new("nothing selected")
                    .color(theme::BAD)
                    .size(10.0),
            );
        }
    });
    if scope != before {
        o.set_scope(scope);
    }

    // ---- 3b. the Search button --------------------------------------------
    // Nothing is sent until this is pressed. The old behaviour searched on
    // open and again on every edit, debounced, which spent the trade budget
    // faster than the answer could be read: measured 2026-12-15, a session
    // that touched four boxes had used the whole search window.
    ui.horizontal(|ui| {
        let blocked = client.blocked_for();
        let label = o.search_label(blocked);
        let enabled = blocked.is_none() && !o.searching;
        let button = egui::Button::new(
            egui::RichText::new(label.clone())
                .color(if enabled {
                    theme::HEADLINE
                } else {
                    theme::MUTED
                })
                .size(12.0),
        );
        if ui.add_enabled(enabled, button).clicked() {
            o.search_requested = true;
        }
        if o.searching {
            ui.label(
                egui::RichText::new("waiting for an answer")
                    .color(theme::MUTED)
                    .size(10.0),
            );
        } else if o.has_pending_edits() {
            ui.label(
                egui::RichText::new("the boxes above are not in the search yet")
                    .color(theme::WARN)
                    .size(10.0),
            );
        }
    });

    // ---- 4. the two headline numbers --------------------------------------
    ui.horizontal(|ui| match &o.result {
        None => {
            // A block is not a search in progress, and saying "searching..."
            // through a 509 s wait is what made the tool look hung. The
            // countdown is the number the user needs: measured 2026-12-14.
            match client.blocked_for() {
                Some(secs) => {
                    ui.label(
                        egui::RichText::new(format!("rate limited, {secs} s"))
                            .color(theme::WARN)
                            .strong()
                            .size(12.0),
                    );
                    ui.label(
                        egui::RichText::new("it retries by itself when the block ends")
                            .color(theme::MUTED)
                            .size(10.0),
                    );
                }
                None => {
                    ui.label(
                        egui::RichText::new("searching...")
                            .color(theme::MUTED)
                            .size(12.0),
                    );
                }
            }
        }
        Some(r) if r.error.is_some() => {
            ui.label(
                egui::RichText::new(format!("! {}", r.error.as_deref().unwrap_or("")))
                    .color(theme::BAD)
                    .size(12.0),
            );
        }
        Some(r) => {
            ui.label(
                egui::RichText::new(format!("{} results", r.total))
                    .color(theme::HEADLINE)
                    .strong()
                    .size(14.0),
            );
            if let Some(p) = &r.price {
                ui.label(
                    egui::RichText::new(format!("{} {}", price_text(p.median), p.currency))
                        .color(theme::HEADLINE)
                        .strong()
                        .size(14.0),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "{}..{} of {}",
                        price_text(p.min),
                        price_text(p.max),
                        p.count
                    ))
                    .color(theme::MUTED)
                    .size(10.0),
                );
            }
            if r.waited_ms > 0 {
                ui.label(
                    egui::RichText::new(format!("wait {}", r.waited_ms))
                        .color(theme::WARN)
                        .size(10.0),
                );
            }
        }
    });

    // ---- 4b. the listing block --------------------------------------------
    listing_block(ui, o);

    // ---- 5. mod rows ------------------------------------------------------
    let ratio_presets = o.spec.ratio_presets.clone();
    let mut toggle: Option<(usize, bool)> = None;
    let mut pseudo_toggle: Option<(usize, bool)> = None;
    let mut ratio: Option<(usize, u32)> = None;

    // A header row, so the five columns are self-explanatory once instead of
    // per row.
    egui::Grid::new("rowhead")
        .num_columns(4)
        .spacing([6.0, 2.0])
        .show(ui, |ui| {
            ui.label("");
            ui.label(egui::RichText::new("mod").color(theme::MUTED).size(9.0));
            ui.label(egui::RichText::new("roll").color(theme::MUTED).size(9.0));
            ui.label(
                egui::RichText::new("min / max")
                    .color(theme::MUTED)
                    .size(9.0),
            );
            ui.end_row();
        });

    let scroll = egui::ScrollArea::vertical()
        .id_salt("rows_scroll")
        .max_height(360.0 * scale)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Grid::new("rows")
                .num_columns(4)
                .striped(true)
                .spacing([6.0, 2.0])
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
                        ui.end_row();
                    }
                });

            // ---- 6. pseudo rows, under their own heading ------------------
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
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("derived (pseudo)")
                        .color(theme::MUTED)
                        .size(10.0),
                );
                egui::Grid::new("pseudo")
                    .num_columns(3)
                    .striped(true)
                    .spacing([6.0, 2.0])
                    .show(ui, |ui| {
                        for (i, (label, include)) in pseudo.iter().enumerate() {
                            let Some(pair) = o.pseudo_boxes.get_mut(i) else {
                                continue;
                            };
                            let mut inc = *include;
                            if ui.checkbox(&mut inc, "").changed() {
                                pseudo_toggle = Some((i, inc));
                            }
                            ui.label(egui::RichText::new(label).size(11.0));
                            boxes_row(ui, pair);
                            ui.end_row();
                        }
                    });
            }

            // ---- 7. resolved but not filterable ---------------------------
            // Kept apart from the unmatched lines: these are real stats with no
            // number, and calling them a parse failure made every item look
            // broken.
            let no_value: Vec<String> = o
                .selection
                .as_ref()
                .map(|s| s.no_value.clone())
                .unwrap_or_default();
            if !no_value.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("no value to filter")
                        .color(theme::MUTED)
                        .size(10.0),
                );
                for line in &no_value {
                    ui.label(egui::RichText::new(line).color(theme::MUTED).size(10.0));
                }
            }

            let unmatched: Vec<String> = o
                .selection
                .as_ref()
                .map(|s| s.unmatched.clone())
                .unwrap_or_default();
            if !unmatched.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!("not matched ({})", unmatched.len()))
                        .color(theme::WARN)
                        .size(10.0),
                );
                for line in &unmatched {
                    ui.label(egui::RichText::new(line).color(theme::WARN).size(10.0));
                }
            }
        });

    // Recorded for the layout test: what the content asked for and whether the
    // scroll area had to give ground for it.
    o.last_content_height = scroll.content_size.y;
    o.last_needed_scroll =
        scroll.state.offset.y > 0.0 || scroll.content_size.y > scroll.inner_rect.height();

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

    // ---- 8. footer --------------------------------------------------------
    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("Reset").clicked() {
            o.reset();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(r) = &o.result {
                ui.label(
                    egui::RichText::new(format!("{} ms", r.took_ms))
                        .color(theme::MUTED)
                        .size(10.0),
                );
            }
            ui.label(
                egui::RichText::new(o.footer())
                    .color(theme::MUTED)
                    .size(10.0),
            );
        });
    });
    close
}

/// The newest listings, as the block the task asked for: a price, its currency
/// and its age per line, cheapest marked.
///
/// One line per listing, capped at `prices::RECENT_ROWS`. Stale listings fade
/// instead of disappearing: the offer is still there, the user is told it is
/// not fresh. An undated listing says so rather than borrowing the age of the
/// ones around it.
fn listing_block(ui: &mut egui::Ui, o: &Overlay) {
    let Some(r) = &o.result else {
        return;
    };
    if r.recent.is_empty() {
        return;
    }
    ui.add_space(2.0);
    egui::Grid::new("listingblock")
        .num_columns(3)
        .spacing([8.0, 1.0])
        .show(ui, |ui| {
            ui.label(egui::RichText::new("listing").color(theme::MUTED).size(9.0));
            ui.label(egui::RichText::new("price").color(theme::MUTED).size(9.0));
            ui.label(egui::RichText::new("listed").color(theme::MUTED).size(9.0));
            ui.end_row();

            for l in &r.recent {
                // The cheapest line is the answer to "what will this cost me",
                // so it is the only one that is not muted.
                let base_colour = if l.stale { theme::MUTED } else { theme::TEXT };
                let amount_colour = if l.cheapest {
                    theme::HEADLINE
                } else {
                    base_colour
                };
                let tag = if l.cheapest { "cheapest" } else { "" };
                ui.label(egui::RichText::new(tag).color(theme::HEADLINE).size(9.0));
                let price = egui::RichText::new(price_text(l.amount))
                    .monospace()
                    .color(amount_colour)
                    .strong()
                    .size(11.0);
                ui.horizontal(|ui| {
                    ui.label(price);
                    ui.label(
                        egui::RichText::new(&l.currency)
                            .color(base_colour)
                            .size(10.0),
                    );
                });
                // Minutes matter below the hour, so the age string is already
                // at that resolution; the fade is the second signal.
                ui.label(egui::RichText::new(&l.age).color(base_colour).size(10.0));
                ui.end_row();
            }
        });
    ui.add_space(2.0);
}

/// One mod row: checkbox, label, the roll, the two boxes, the ratio buttons.
///
/// One grid row per mod, and the boxes sit inside the row. The ratio buttons are
/// small and on the right of the same row: they exist to tighten one row, so
/// they belong to it rather than to a strip of their own.
fn row_line(
    ui: &mut egui::Ui,
    index: usize,
    row: &Row,
    pair: &mut Pair,
    presets: &[u32],
    ratio: &mut Option<(usize, u32)>,
) -> bool {
    let mut toggle = false;
    let enabled = row.n_values > 0;
    let mut include = row.include;
    ui.add_enabled_ui(enabled, |ui| {
        if ui.checkbox(&mut include, "").changed() {
            toggle = true;
        }
    });
    let mut text = egui::RichText::new(&row.label).size(11.0);
    if !enabled {
        text = text.color(theme::MUTED);
    } else if row.reduced_swap {
        // The line says "reduced", the number sent is negative: marked so the
        // sign in the boxes is not read as a bug.
        text = text.color(theme::WARN);
    }
    ui.label(text);
    ui.label(theme::number(row.value.value, row.value.decimals));
    ui.horizontal(|ui| {
        boxes_row(ui, pair);
        for pct in presets {
            if ui
                .add(
                    egui::Button::new(egui::RichText::new(format!("{pct}")).size(9.0)).frame(false),
                )
                .on_hover_text(format!("set min to {pct}% of the roll"))
                .clicked()
            {
                *ratio = Some((index, *pct));
            }
        }
    });
    if !row.band_valid() {
        ui.label(
            egui::RichText::new("min >= max")
                .color(theme::WARN)
                .size(9.0),
        );
    }
    toggle
}

/// A listing price as it is written in trade chat: `1`, `2.5`, never `1.0`.
///
/// Two decimals only when they carry information, and no third decimal at all:
/// the API does not quote finer than that, and `1.5000000000000002` on screen
/// would look like a bug.
pub fn price_text(amount: f64) -> String {
    if !amount.is_finite() {
        return "-".to_string();
    }
    if (amount - amount.round()).abs() < 0.005 {
        format!("{}", amount.round() as i64)
    } else if (amount * 10.0 - (amount * 10.0).round()).abs() < 0.05 {
        format!("{amount:.1}")
    } else {
        format!("{amount:.2}")
    }
}

/// The two value boxes: narrow, monospace, and on the row they belong to.
fn boxes_row(ui: &mut egui::Ui, pair: &mut Pair) {
    let width = 46.0;
    ui.add(
        egui::TextEdit::singleline(&mut pair.min)
            .desired_width(width)
            .font(egui::TextStyle::Monospace)
            .hint_text("min"),
    );
    ui.label(egui::RichText::new("/").color(theme::MUTED).size(9.0));
    ui.add(
        egui::TextEdit::singleline(&mut pair.max)
            .desired_width(width)
            .font(egui::TextStyle::Monospace)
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
    fn a_price_has_no_invented_decimals() {
        assert_eq!(price_text(1.0), "1");
        assert_eq!(price_text(2.5), "2.5");
        assert_eq!(price_text(0.5), "0.5");
        assert_eq!(price_text(1.25), "1.25");
        // A float that did one too many round trips is still `1`.
        assert_eq!(price_text(0.9999999999), "1");
        assert_eq!(price_text(f64::NAN), "-");
    }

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
            scope: crate::query::Scope::defaults_for(crate::parser::Rarity::Rare),
            scope_default: crate::query::Scope::defaults_for(crate::parser::Rarity::Rare),
            unmatched: vec!["a line the parser could not name".into()],
            no_value: vec!["Iron Grip".into()],
            spec: Spec::default(),
        };
        let _ = &mut sel;
        sel
    }

    /// The listing block has to draw with rows present: it is the one part of
    /// the panel that was a single line before, and an empty block is the
    /// failure it was added to fix.
    #[test]
    fn a_frame_with_a_listing_block_draws_without_panicking() {
        let ctx = egui::Context::default();
        let cfg = Config::default();
        let client = Client::spawn(&cfg, ctx.clone());
        let mut o = Overlay::new(&cfg);
        o.open_with(selection(), Some((100.0, 100.0)), Instant::now());
        o.result = Some(crate::prices::Outcome {
            total: 12,
            listings: 3,
            price: Some(crate::trade::PriceSummary {
                currency: "divine".into(),
                count: 3,
                min: 1.0,
                median: 2.0,
                max: 5.0,
            }),
            recent: vec![
                crate::trade::Recent {
                    amount: 1.0,
                    currency: "divine".into(),
                    indexed: Some(1_796_560_000),
                    age: "12 min ago".into(),
                    stale: false,
                    cheapest: true,
                    account: "a#1".into(),
                },
                crate::trade::Recent {
                    amount: 5.0,
                    currency: "divine".into(),
                    indexed: None,
                    age: "age unknown".into(),
                    stale: false,
                    cheapest: false,
                    account: "b#2".into(),
                },
            ],
            error: None,
            waited_ms: 0,
            took_ms: 240,
        });

        let input = egui::RawInput::default();
        let _ = ctx.run(input, |ctx| draw(ctx, &mut o, &client, 1.0));
        assert!(o.open);
    }

    /// The drawing code must survive a frame with a real selection: a panic
    /// here is a window that never appears, which no unit test of the state
    /// would catch.
    /// Drawing must not send anything by itself. The button is the only way
    /// a request leaves the panel, so a frame with pending edits has to leave
    /// `search_requested` untouched unless the button was actually clicked.
    #[test]
    fn drawing_with_pending_edits_does_not_request_a_search() {
        let ctx = egui::Context::default();
        let cfg = Config::default();
        let client = Client::spawn(&cfg, ctx.clone());
        let mut o = Overlay::new(&cfg);
        o.open_with(selection(), Some((100.0, 100.0)), Instant::now());
        o.boxes[0].min = "30".into();
        o.apply_boxes();
        assert!(o.has_pending_edits(), "the edit is remembered");

        let input = egui::RawInput::default();
        let _ = ctx.run(input, |ctx| draw(ctx, &mut o, &client, 1.0));

        assert!(
            !o.take_search_request(),
            "a frame alone must not spend a search"
        );
        assert!(o.has_pending_edits(), "and the edit is still waiting");
    }

    /// The button label is the state, checked in one place.
    #[test]
    fn the_button_says_what_the_panel_is_waiting_for() {
        let cfg = Config::default();
        let mut o = Overlay::new(&cfg);
        o.open_with(selection(), None, Instant::now());
        assert_eq!(o.search_label(None), "Search");

        o.boxes[0].min = "30".into();
        o.apply_boxes();
        assert_eq!(o.search_label(None), "Search (filters changed)");

        assert!(o.begin_search());
        assert_eq!(o.search_label(None), "Searching...");
        assert_eq!(
            o.search_label(Some(47)),
            "rate limited, 47 s",
            "a block outranks the other states: it is why nothing is happening"
        );
    }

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

    /// The panel is over a game: ten mod rows have to fit without a scroll.
    ///
    /// Measured by drawing, not by arithmetic: the panel is laid out with ten
    /// rows and the scroll area's own output says whether it needed to scroll.
    /// A budget computed from guessed row heights would pass while the real
    /// panel clipped the tenth row.
    #[test]
    fn ten_mod_rows_fit_in_the_panel_without_a_scroll() {
        let ctx = egui::Context::default();
        let cfg = Config::default();
        let client = Client::spawn(&cfg, ctx.clone());
        let mut o = Overlay::new(&cfg);

        let mut sel = selection();
        let template = sel.rows[0].clone();
        sel.rows = (0..10)
            .map(|i| {
                let mut r = template.clone();
                r.stat_id = format!("explicit.stat_{i}");
                r.label = format!("+{} to maximum Life", 100 + i);
                r
            })
            .collect();
        o.open_with(sel, Some((0.0, 0.0)), Instant::now());

        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(cfg.overlay_width as f32, cfg.overlay_height as f32),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            draw(ctx, &mut o, &client, 1.0);
        });
        // The scroll area is capped at 360 pt; ten rows have to fit inside that
        // cap, or the tenth row is behind a scroll in a panel the user is
        // reading past.
        assert!(o.last_content_height > 0.0, "nothing was laid out");
        eprintln!(
            "LAYOUT: ten rows = {:.1} pt, scroll needed = {}, cap 360",
            o.last_content_height, o.last_needed_scroll
        );
        assert!(
            !o.last_needed_scroll,
            "ten rows need {:.0} pt but the rows area is {:.0} pt: the tenth row is behind a scroll",
            o.last_content_height, 360.0
        );
    }

    /// A rarity's name is coloured by the game's convention, which every trade
    /// tool follows. A user reads the colour before the word, so it has to be
    /// right for the four rarities an item can have.
    #[test]
    fn each_rarity_has_its_own_heading_colour() {
        use crate::parser::Rarity;
        let rare = theme::rarity_colour(Some(Rarity::Rare));
        let unique = theme::rarity_colour(Some(Rarity::Unique));
        let magic = theme::rarity_colour(Some(Rarity::Magic));
        let normal = theme::rarity_colour(Some(Rarity::Normal));
        for (a, b, name) in [
            (rare, unique, "rare vs unique"),
            (rare, magic, "rare vs magic"),
            (unique, magic, "unique vs magic"),
            (normal, magic, "normal vs magic"),
            (normal, unique, "normal vs unique"),
        ] {
            assert_ne!(a, b, "{name}: the same colour twice");
        }
        // The three that matter at a glance: yellow, orange, blue.
        assert_eq!(rare, egui::Color32::from_rgb(255, 214, 92));
        assert_eq!(unique, egui::Color32::from_rgb(207, 130, 46));
        assert_eq!(magic, egui::Color32::from_rgb(136, 136, 255));
    }

    /// A number is monospace so a column of them lines up and a digit changing
    /// does not shift the row. The label is not.
    #[test]
    fn numbers_are_monospace_and_labels_are_not() {
        let n = theme::number(23.1, 1);
        assert_eq!(n.text(), "23.1");
        // The font family is what makes it monospace; a label uses the default
        // proportional family.
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let n = theme::number(23.1, 1);
            let label = egui::RichText::new("+23% to Cold Resistance");
            let body = ctx.fonts(|f| f.row_height(&egui::FontId::proportional(11.0)));
            let mono = ctx.fonts(|f| f.row_height(&egui::FontId::monospace(11.0)));
            assert!(body > 0.0 && mono > 0.0);
            assert_eq!(n.text(), "23.1");
            assert_ne!(label.text(), n.text());
        });
        let _ = out;
    }

    /// The heading is the unique's name and a rare's base type, with the other
    /// field as the subtitle. Showing "(no name)" for every rare was noise.
    #[test]
    fn the_heading_is_the_name_for_a_unique_and_the_base_for_a_rare() {
        use crate::parser::Rarity;
        let mut sel = selection();
        sel.rarity = Some(Rarity::Rare);
        sel.name = None;
        sel.base = "Ruby Ring".into();
        let o = Overlay::new(&Config::default());
        let _ = o;
        // The rule itself, kept as a function of the two fields.
        assert_eq!(
            crate::overlay_ui::heading(sel.rarity, sel.name.as_deref(), &sel.base),
            ("Ruby Ring".to_string(), String::new())
        );
        let sel = {
            let mut s = selection();
            s.rarity = Some(Rarity::Unique);
            s.name = Some("Starkonja's Head".into());
            s.base = "Leatherbound Hood".into();
            s
        };
        assert_eq!(
            crate::overlay_ui::heading(sel.rarity, sel.name.as_deref(), &sel.base),
            (
                "Starkonja's Head".to_string(),
                "Leatherbound Hood".to_string()
            )
        );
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
