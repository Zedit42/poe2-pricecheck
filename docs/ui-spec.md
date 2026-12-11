# UI specification: stat selection and value ranges

This document is the contract for Phase 3 (query builder) and Phase 4
(overlay). Both phases implement this; neither invents its own model.
The model itself lives in `src/query.rs` and is covered by unit tests and by
a corpus measurement (`tests/query_corpus.rs`), so the overlay is a view over
tested data, not a place where logic is decided.

Terminology used below:

* **mod row**: one line of the item as printed by the in-game advanced copy
  (`144% increased Physical Damage`).
* **filter row**: one numeric range sent to the trade API for one stat id.
  A mod row can produce zero, one or two filter rows.
* **pseudo row**: a derived stat (total resistance, total life). It has no
  line on the item; it is computed from the mod rows.
* **scope**: which identity fields the request carries — base type, item name,
  rarity. Section 1a.

---

## 1a. Search scope (the default), and why it changed

Measured 2026-12-13. The panel opened on a **pseudo-only** selection. On a real
item that returned `total: 0`, every time: six narrow bands ANDed together are
narrower than any real listing, and a pseudo band is as narrow as a mod band.

The default is now the widest search the item supports, and narrowing is the
user's work:

```
rare / magic / normal :  base type + rarity, no stat filter at all
unique                :  name + rarity, no stat filter at all
```

A unique's base type is shared with every other unique on that base, so the
name is what identifies it. A rare has no name — the game prints a generated
affix string — so its base type is what identifies it.

The three fields are checkboxes at the top of the panel, on one line under the
heading, and they are editable per item. What makes the default safe is not a
guess about how wide it is: it is that the **live result count sits directly
below them**, so a user who narrows too far sees the number fall to zero and can
undo it. The tool no longer decides that for them.

| scope | sent as | typical count |
|---|---|---|
| base type + rarity | `type`, `type_filters.rarity` | hundreds |
| name + rarity | `name`, `type_filters.rarity` | one to a few |
| rarity only | `type_filters.rarity` | thousands |
| nothing | refused before a request is made | — |

`Reset` restores the scope as well as the bands: it is one control that changes
the count by thousands, so leaving it out of Reset would make Reset a lie.

---

## 1. Include checkbox

Every mod row carries its own `include` flag.

* Default: **off** (`include_by_default = false` in config). See §1a: the panel
  opens on the item's identity, not on a set of bands.
* Clicking the checkbox changes the default band (§3) only; it never changes
  the min or max the user typed.
* A row whose stat id is unmatched cannot be included; its checkbox is drawn
  disabled and the row shows why (see §9).
* Including a row does not deselect any other row. There is no "only one" mode.

Rationale: a price check is a narrowing search. Starting with everything
included produces noisy results, so the tool starts narrow and the user widens.

## 2. Min and max boxes

Each filter row has two independently editable boxes.

| min | max | meaning sent to the API |
|---|---|---|
| filled | filled | `{"min": min, "max": max}` |
| filled | empty | `{"min": min}` (open above) |
| empty | filled | `{"max": max}` (open below) |
| empty | empty | no value filter; the stat is still required to be present |

Both boxes accept a decimal. The box rejects input that is not a number and
keeps the previous value; it never silently clamps.

An inverted pair (min > max) is accepted while typing and flagged red. While
flagged, the row is excluded from the query and a count of excluded rows is
shown in the footer. It is not auto-swapped: the user may be mid-edit.

## 3. Default band

Used until the user edits min or max on that row:

```
min = value * (1 - w)
max = value * (1 + w)
```

`w` is `query.range_width` in config, default `0.3`.

**`value` is the filter value, not always the printed number.** When a match
required the `reduced` -> `increased` swap (§7), the printed `8% reduced` is
searched as `-8% increased`, so the band is `-10.4 ... -5.6`, not `5.6 ... 10.4`.

**Rounding.** The step is taken from the printed value, not from a global
constant:

| printed | step | `w = 0.3` band |
|---|---|---|
| `144` | 1 | `100 ... 187` |
| `29` | 1 | `20 ... 37` |
| `23.1` | 0.1 | `16.1 ... 30.0` |
| `0.5` (seconds) | 0.1 | `0.3 ... 0.6` |

Rounding is half-up to the step, then two guards are applied:

1. `min <= value <= max` must hold. If rounding pushed `min` above `value`
   (small values, large step), `min` is lowered by one step.
2. `min < max` must hold. If the band collapsed to a single step, `max` is
   raised by one step.

The result is always printed with the same number of decimals as the step, so
a whole-number stat never shows `99.99999`.

**Negative values.** A band is allowed to go negative only when the value
itself is negative. A positive value is floored at 0 on the `min` side: `+2 to
X` with `w = 0.3` gives `1 ... 3`, never `-0.6`.

**Reversed tier windows.** The advanced format sometimes prints the roll
followed by a window whose ends are swapped: `8(10-8)% reduced Charm Charges
used`. The printed roll (`8`) is what the band is built from. The window is
displayed as `10-8` verbatim, marked `reversed`, and normalised to `8-10` only
when a range is actually needed (Phase 5 statistics). It never affects the
band.

## 4. Ratio buttons

Beside every filter row: `60% 80% 90% 100%` (from `query.ratio_presets`).

Pressing one sets **min only** to `value * ratio`, rounded with the row's step,
clamped so it does not exceed `max`. `max` is left exactly as it was. A button
whose result equals the current min is drawn pressed.

Why min only: the ratio buttons exist to tighten the search ("show me items
rolled at least 90% of mine"). Touching max as well would silently change a
value the user set.

## 5. Mods with two values

`Adds 26(19-29) to 47(33-49) Physical Damage` has two numbers. The trade API
accepts one range per stat id, so the two numbers cannot both be filtered on
the same filter.

`query.single_value_mode` decides:

| mode | rows | note |
|---|---|---|
| `mean` | 1, built from the midpoint `(X+Y)/2` | default, measured |
| `lower` | 1, built from the first value | |
| `higher` | 1, built from the last value | |
| `both` | 2, one per value | only valid where the site exposes two filters |

**The row shows which value was used**: the `value` column carries the
midpoint and the line is suffixed with how it was derived, as the CLI prints
it today:

```
[ ] explicit   25.5   47.5   36.5   Adds 26(19-29) to 47(33-49) Physical Damage (midpoint of 2 values)
```

One value per row, because the API takes one range per stat id.

### Why `mean` and not `lower`

This was measured against the live trade API, twice, and the second measurement
is the one that stands.

**First measurement (2026-12-06).** A search with `min=max=18` on
`explicit.stat_3032590688` (`Adds # to # Physical Damage to Attacks`) was
compared against one item's printed pair. It was concluded that the filter
compares the midpoint.

**Second measurement (2026-12-07), on the result set itself.** The first pass
read the answer off too few items and, worse, off an item whose own roll was
not visible in the query. The check now fetches the listings the search
returned and reads their printed pairs:

```
filter:  {"id":"explicit.stat_3032590688","value":{"min":18,"max":18}}
result :  36 total, first 10 listings fetched
          14 to 22   mid 18.0
          13 to 23   mid 18.0
          10 to 26   mid 18.0
          13 to 23   mid 18.0
          12 to 24   mid 18.0
          15 to 21   mid 18.0
          12 to 24   mid 18.0
          13 to 23   mid 18.0
          15 to 21   mid 18.0
          15 to 21   mid 18.0

  lower end : min 10, max 15   (all different)
  upper end : min 21, max 26   (all different)
  midpoint  : 18.0 for all ten
```

Ten of ten listings have a **different** lower end and a **different** upper
end, and an identical midpoint. The filter compares the midpoint. `lower` would
have matched a set this item does not resemble; `higher` likewise.

The band is therefore built around the midpoint: `min = 18*(1-w)`,
`max = 18*(1+w)` with `w` from config. The line as printed stays in the `line`
column, unedited, so the midpoint can always be traced back to the pair it came
from (`26 ... 47` above).

**Limits of the measurement.** One stat id, one league, one page of results
(10 of 36). Every stat with two values in the corpus is an `Adds X to Y` damage
mod, and the measurement covers one of them. A second two-value shape has not
been found to test.

`lower`, `higher` and `both` remain in the configuration because the site
could change, and because a user comparing two items may want the high end.
They are not the default.

## 6. Live result count and debounce

* The overlay opens as soon as the hotkey fires, with the mod list already
  filled in. No network request is made to draw it. This is what makes the
  overlay feel instant; the measured target is 80 ms from keypress to visible
  window (Phase 5).
* The count is refreshed after `query.debounce_ms` (default `400`) of no
  further edits. Every keystroke restarts the timer; a request is never sent
  per keystroke.
* Requests pass through the rate limit governor (`src/governor.rs`, driven
  from `src/session.rs`). If the
  governor says wait, the count shows the previous value with a `waiting Ns`
  label instead of blocking.
* A search yields a query id; the count comes from the search response
  (`total`), not from a fetch. Fetch happens only when the result table is
  opened by the user.
* Stale responses are discarded by sequence number: only the newest request's
  response may update the count.

## 7. `reduced` handling

`10% reduced X` is stored in stats.json as `#% increased X`. The index already
performs this swap (`Hit::reduced_swap`). The UI consequence is §3: the filter
value is negated, so the `value` column and both band ends are negative while
the `line` column keeps the game's wording:

```
[ ] explicit  -46  -25  -35   35% reduced Attribute Requirements
```

The printed line is never rewritten; only the numbers that go to the API are
negated. A band around a negative value is ordered so that both ends stay
negative (§3, *Negative values*).

## 8. Pseudo stats

Pseudo rows are listed in their own group under the mod rows, with the same
include checkbox and the same min/max boxes.

They are computed from the item's own mods, never read from the clipboard:

| pseudo | computed from |
|---|---|
| total Fire / Cold / Lightning Resistance | sum of `+#% to X Resistance` mods |
| total Elemental Resistance | sum of the three above |
| total Life | sum of `+# to maximum Life` |
| total Attributes | sum of `+# to Strength/Dexterity/Intelligence` |

Rules:

* A pseudo row appears only when at least one contributing mod exists.
* If the contributing mods are excluded (§1), the pseudo row is still shown but
  its own include flag is independent: a user may search "total resist >= 60"
  without pinning each resistance roll.
* Default include: **off** (`query.pseudo_include_by_default = false`).
  It was on, and measured 2026-12-13 that made the panel open on `total: 0`: a
  pseudo band narrows as hard as a mod band. It is one click away, and the count
  in the panel shows what the click costs.
* Pseudo stat ids are `pseudo.pseudo_*` and come from stats.json (36 entries,
  measured), never hard-coded.
* The contributing lines are listed under the pseudo row so the number is
  auditable (`from: +34 cold, +44 fire`).

Not computed yet, because the corpus cannot prove them: `total maximum Energy
Shield`, `increased Movement Speed`, mod counts (`# Prefix Modifiers`).

## 9. Unmatched rows

A row whose line did not resolve to a stat id is shown with:

* the line as printed,
* a grey `no stat id` label,
* a disabled checkbox.

It is never included in the query. The footer shows `N of M lines matched`, so
a bad parse is visible instead of silently narrowing the search.

## 9a. Lines that resolve but carry no number

A line whose stat id was found but which prints no number (an allocation, a
keystone, a rune that grants a benefit rather than a value) is **not**
unmatched. Measured 2026-12-12 on a live item:

```
Idols socketed in this item gain the benefits of their Bonded modifiers (rune)
```

resolved to `rune.stat_726496846` and was reported as unmatched, because the
count treated "no stat id" and "no number" as one bucket. Every item then
looked like it had a parser gap.

The model has three buckets now, and every mod line is in exactly one:

| bucket | meaning | shown as |
|---|---|---|
| `rows` | resolved, has a number | a filter row with min/max |
| `no_value` | resolved, no number | a grey line, no controls |
| `unmatched` | no stat id | a grey line, disabled checkbox, `no stat id` |

`matched_and_total()` counts `rows + no_value` as matched.

## 9b. Where the panel appears

This replaces the earlier "just below and to the right of the cursor" rule.

Measured 2026-12-12: the panel opened next to the cursor and landed half off a
second monitor. The rule was wrong for the way the tool is used — the same
corner of the same screen all evening — and a panel that moves with the mouse
has to be found again on every press.

The rule now, in order:

1. The position the user last dragged the panel to, if it still fits on a
   monitor.
2. Otherwise a default in the middle of the primary monitor's work area.
3. The panel is always fully on one monitor. A remembered position from a
   display that is gone, or one that no longer fits after a resolution change,
   is pulled back to the nearest monitor that can hold it.
4. The position is saved to `state.toml` (`panel_x`, `panel_y`) when the panel
   closes, and only if the window was actually dragged more than 4 points.
5. A position that no monitor can hold is not written down at all.

Dragging uses `ViewportCommand::StartDrag`, because the panel has no title bar:
without it there is nothing to grab.

Two things this does **not** do yet: it does not remember the position per
monitor layout, and it cannot tell that a monitor was rearranged until the next
open. Both are BACKLOG items.

## 10. The panel

Reference: Awakened PoE Trade and Exiled Exchange 2. What is borrowed is the
shape, not the code: a dark card, one line per mod, the item's name as the
heading, the two numbers a price check is for drawn larger than the rest.

```
┌───────────────────────────────────────────────────────┐
│ ═══════════ drag ═══════════                     8 ms │  drag strip, latency
│ Starkonja's Head            Unique  Leatherbound Hood │  heading, rarity colour
│ search  ☑ base type  ☐ name  ☑ rarity                 │  §1a
│ 412 results      1.2 divine      0.8..9 of 10         │  headline numbers
│ listing            price         listed               │  §10b, six rows max
│ cheapest           1 divine      12 min ago           │  cheapest, not faded
│                    2 divine      3 d ago              │  older, faded
│                    5 divine      age unknown          │  not guessed at
│ ☐  mod                    roll   min / max   60 80 90 │  column header once
│ ☑ +144 to maximum Life     144   [100][/][187]   …    │  one line per mod
│ ☐ 23% increased Cold Res    23   [ 16][/][ 30]   …    │
│ …                                                     │
│ derived (pseudo)                                      │  §8, own heading
│ ☑ total Elemental Res      126   [ 88][/][164]        │
│ no value to filter                                    │  §9a, grey
│ Iron Grip                                             │
│ not matched (1)                                       │  §9, warning colour
│ a line the parser could not name                      │
│ [Reset]                        scope: base type + …   │
└───────────────────────────────────────────────────────┘
```

### 10b. The listing block

The single summary line (`12 results - 2 divine`) answers "what is this worth".
It does not answer "what is on the market right now", and those are different
questions when the newest offer is ten minutes old and the median is three days
old.

So under the headline numbers the panel shows the newest few listings, one line
each, capped at `prices::RECENT_ROWS` (six):

| column | what | why |
|---|---|---|
| price | the amount, as trade chat writes it (`1`, `2.5`) | `1.0` and `1.5000000000000002` both look like bugs |
| currency | the listing's own currency, never converted | there is no exchange rate in the process, and inventing one would be a number the user cannot check |
| listed | `12 min ago`, `3 h ago`, `2 d ago` | minutes below the hour: the difference between ten and fifty minutes is the difference between a live offer and a sold one |

Rules that follow from the user's own phrasing ("3 days old and 10 minutes old
are not the same thing"):

1. **Cheapest first**, marked once. The top line is the answer to "what will
   this cost me".
2. **Undated listings last** among equal prices, and their age says
   `age unknown`. The API does not always send `listing.indexed`; a missing
   field is reported as missing, never borrowed from a neighbour.
3. **Older than seven days fades** to the muted colour. The offer is still
   real and still shown; it is just not fresh.
4. **The block is absent, not empty**, when there is nothing priced to show.

Measured: `listing.indexed` is UTC ISO 8601; `age::parse_utc` is tested against
real API strings, including fractional seconds and `+03:00` offsets, and
`age::ago` is tested at the minute/hour/day boundaries.

Rules that are fixed by measurement or by the reference tools:

| rule | why |
|---|---|
| one grid row per mod, min/max inside it | ten rows have to fit: measured 262 pt for ten, in a 360 pt area |
| numbers monospace, labels not | a digit changing must not shift the row |
| heading in the rarity's colour | the game's own convention; a user reads colour before word |
| rare: base type as heading, no `(no name)` | measured 2026-12-13: every rare showed a placeholder in the most-read spot |
| `no_value` and `unmatched` on separate lines | they are different failures; §9a |
| scope checkboxes above the count | the count is what the checkboxes change |
| opacity is a window alpha, not a fill alpha | an alpha in the fill blends with black, not with the game |

### 10a. Opacity

`overlay.opacity` (default 80) is applied with `WS_EX_LAYERED` +
`SetLayeredWindowAttributes`, once per open, in the same pass that sets the tool
window style. It is a single alpha for the whole window, not per-pixel
transparency: per-pixel alpha costs a composited surface per frame and the
reference tools do not pay it either.

Below `MIN_OPACITY` (20) the percentage is clamped rather than obeyed: a panel
at 0 is a tool that looks broken. A config above 100 is rejected at startup.

Measured cost of the layered path, and therefore whether the default ships: see
Phase 5. The setting exists so a bad measurement is a config change, not a
release.

## 10b. Reset

One button, `Reset`, returns every row to its default band and default include
flag, and clears any ratio button state. It does not clear the item or close
the overlay. Implementation is `Selection::reset(&Spec)` over the parsed
`Item`; the overrides (edited min/max, include flags) are a separate layer, so
reset is a drop of that layer rather than a recomputation per row.

---

## 12. Settings window

Opened from the tray menu (`Settings`). A viewport like the others: it exists
only while it is open and produces no frames when it is closed.

| control | behaviour |
|---|---|
| opacity slider, 20–100 | applied on every step: it is the live preview |
| hotkey: modifiers and key | registered when the key is one the game can bind |
| league | a combo box filled from `/data/leagues`; the next search uses it |
| categories: 14 tick boxes | which groups the category window offers |
| refresh interval, 30–1800 s | the exchange fetch interval, shared with `config.toml` |
| "Open the category window" | opens it now; the tray menu still does too |

Rules, each of which is a way the window could lie about what it did:

* A key the game cannot bind is named in red under the box and **not**
  registered. The previous key stays live, so a half-typed value never
  unregisters a working one.
* A key that fails to register stays pending: the same request comes back on
  the next frame with the reason beside it. Recording it as applied would leave
  the box showing a key that does nothing.
* Only fields that differ from `config.toml` are written to `state.toml`.
  Writing an unedited value would pin it and make a later edit of the config
  file silently ineffective.
* Nothing is written while the slider moves. A save per step is a file write
  per frame of a drag; the file is written once, when the window closes, and
  once more if the tool is quit with the window open.
* The league list is fetched once per launch on a thread of its own. The window
  opens instantly with an empty list and fills in when the answer lands; a
  league already picked is not replaced by the arrival.
* The category list works the same way: `static.json` may land after the window
  opened, and an already-filled list is never refilled, so a tick the user just
  made is not undone underneath the cursor.
* Unticking a category hides it from the picker; it does not delete it. The
  group list is read once and hiding has to be reversible without reading the
  file again. A hidden category that was chosen moves to the first group still
  visible, so its prices cannot keep refreshing for a window nobody can reach.
* The refresh interval is the same number the config loader checks. A value the
  loader would reject is named in red here rather than written and refused at
  the next launch.
* An empty hidden list is written as `[]`, not left out. "The user hid nothing"
  and "the user never chose" are different: only the second shows a group that a
  later `static.json` adds.

## Config keys (all optional, defaults shown)

```toml
[overlay]
opacity = 80                # §11, per-window alpha

[query]
range_width = 0.3            # band half-width, §3
ratio_presets = [60, 80, 90, 100]   # §4
include_by_default = false   # §1
pseudo_include_by_default = false   # §8
scope_base_type = (from rarity)     # §1a
scope_item_name = (from rarity)     # §1a
scope_rarity = (from rarity)        # §1a
single_value_mode = "mean"   # "mean" | "lower" | "higher" | "both", §5
debounce_ms = 400            # §6
```

Config errors (`range_width <= 0`, empty `ratio_presets`, unknown
`single_value_mode`, `debounce_ms` outside `50..=5000`) fail at startup with a
message naming the key, not silently.

## What is measured, and what is not

Measured, with the command that produced it:

| claim | measurement |
|---|---|
| 62 mod lines become filter rows | `tests/query_corpus.rs`, run over `tests/corpus/clipboard/` |
| 58 mod filter rows, 4 lines resolved without a number | nine corpus items through `poe2-pricecheck query` |
| 24 pseudo rows | same run |
| every band is ascending | `tests/query_corpus.rs::every_band_is_ascending` |
| the midpoint is what the API compares | §5, ten listings fetched from a live search |
| `+0.3 metres ...` needs a mid-sentence singular | `index::tests::a_plural_in_the_middle_of_a_rune_line_still_resolves`, live item 2026-12-12 |
| a new `stats.json` drops the built index | `worker::season_tests::a_downloaded_stats_file_drops_the_old_index` — measured 2026-12-14: before this, the TTL downloaded the file and skipped the rebuild, so a new season kept answering from the old stat list until the process was restarted by hand |
| `items.json` and `static.json` leave the index alone | `worker::season_tests::a_downloaded_items_file_keeps_the_index` |
| the league list covers the new season with no edit | `leagues::tests::the_challenge_league_is_chosen_not_standard`, `a_seasonless_list_falls_back_to_standard`; live 2026-12-06: 6 entries, `current()` picked `Forbidden Rites`. live 2026-12-11 after the turn-over: 4 entries, `current()` picked `Conquerors of Wraeclast` |
| a stale `config.toml` league does not outlive the season | `leagues::tests::a_new_season_beats_a_stale_config_default`; the price panel gets its league from `leagues::pick` through `sync_league`, and `main.rs` uses the same function (`league_now`) |
| a league the user picked survives the list arriving | `leagues::tests::a_picked_league_beats_the_season`, `gui::league_sync_tests::a_pick_is_not_overwritten_when_the_list_arrives` |
| hiding a category is reversible and moves the choice | `category_panel::hidden_tests::*` (5 tests) |
| the hidden list survives a file round trip, whole or not at all | `settings::category_hidden_tests::*` (4 tests) |
| the settings window draws with 14 groups and no panic | `settings_ui::category_frame_tests::*` (3 tests) |
| the listing block is cheapest-first and dated | `trade::tests::the_listing_block_is_cheapest_first_and_dated`, `recent_is_capped_at_six`, `a_week_old_listing_is_marked_stale` |
| timestamps parse from the API's own shapes | `age::tests::known_timestamps_land_where_they_should`, `fractional_seconds_and_offsets_are_accepted`, `nonsense_is_none_not_a_guess` |
| a price has no invented decimals | `overlay_ui::tests::a_price_has_no_invented_decimals` |
| the listing block draws without panicking | `overlay_ui::headless::a_frame_with_a_listing_block_draws_without_panicking` |
| the panel opens fully on one monitor | `placement::tests`, eight cases including the two-monitor layout that produced the bug |
| `reduced` is negated, the line is not | `rare-crossbows-pandemonium-core.txt` → `-35` from `35% reduced` |
| reversed tier window does not affect the band | `reversed_window_is_detected_and_normalised` |
| the default selection is sendable | `session::tests::the_default_selection_is_sendable` (identity only, no stat filter) |
| a rare searches by base type, a unique by name | `query::scope_tests::*`, eight tests |
| the scope survives Reset | `query::scope_tests::reset_restores_the_scope_the_panel_opened_with` |
| ten mod rows fit without a scroll | `overlay_ui::headless::ten_mod_rows_fit_in_the_panel_without_a_scroll` (measured: 262 pt of 360) |
| the panel survives ten open/close cycles | `gui::lifetime_tests::the_panel_survives_ten_open_close_cycles` |
| a failed capture leaves no stale boxes | `gui::lifetime_tests::a_failed_capture_after_a_good_one_leaves_no_stale_boxes` |
| opacity clamps instead of disappearing | `win_style::alpha_tests` , five tests |
| a failed hotkey change is offered again | `settings_flow::tests::a_failed_hotkey_is_offered_again` |
| an applied opacity is not asked for twice | `settings_flow::tests::an_applied_opacity_is_not_asked_for_twice` |
| a new league reaches the search URL | `settings_flow::tests::a_new_league_reaches_the_search_path` |
| a late league list does not replace a choice | `settings_flow::tests::a_late_league_list_does_not_replace_a_choice` |
| an untouched settings window pins nothing | `settings_flow::tests::closing_an_untouched_window_pins_nothing` |
| the current leagues come from `/data/leagues` | `leagues::tests`, eight tests over a captured response |
| the settings window draws, empty list and bad key included | `settings_ui::tests`, four headless frames |

**Not measured, and not to be described as if it were:**

* **The ratio buttons have not been pressed by a person.** They exist in the
  panel and `Overlay::apply_ratio` moves min while leaving max alone (unit
  test), but no human has clicked one and judged whether the result looks
  right. Whether 60/80/90/100 is the right set of presets is a product
  judgement, not a measurement.
* **The listing block has not been seen on screen.** It is drawn in a headless
  frame and its ordering is unit-tested, but no screenshot of it over a game
  exists, and the six-row cap has not been checked against a real panel height.
* **Debounce timing is untested end to end.** `prices::coalesce` is tested for
  the coalescing rule (ten posts inside the quiet period become one search),
  but the window that produces those posts has not been driven by a hand on a
  real keyboard.
* ~~**Returning 0 results when every mod row is ticked is an interpretation.**~~
  **Superseded 2026-12-13.** The default is no longer pseudo-only: the panel now
  opens on the item's identity and no stat filter at all (§1a). The old reading
  above was the reason for a default that measured 0 results on real items.
* **Pseudo rules other than the six wired here** are listed below as not
  computed. `stats.json` holds 36 pseudo ids; six are used.

### Not measured

* The settings window's **category section** has never been clicked. The grid
  draws in a headless frame with 14 groups, the hidden list round-trips, and
  unticking a group is proved to move the panel's choice (`category_panel::
  hidden_tests`), but no person has ticked a box in a real window.
* **`--all-rows` returning zero is still a judgement, not a measurement.** The
  six filter rows of a real item ANDed together match nothing on the live trade
  site either, but the filters were never tried one at a time to confirm which
  combination empties it. It is recorded as an interpretation.
* **The category picker's request cost has not been watched.** 8 batches for
  Ritual (76 tags) and 22 for Runes (213) are arithmetic from the measured
  `want` cap of 10, and the log shows Ritual's 8 going out, but Runes was never
  priced end to end.
* No control has been clicked by a person. Every path is exercised by calling
  the function the click would call.

## What Phase 4 measured

Phase 4 is the panel. What can be measured without Windows and a running game
was measured; the rest is listed as open.

| claim | how |
|---|---|
| a closed panel draws no frame | `overlay_ui::headless::a_closed_overlay_draws_nothing_and_costs_nothing` |
| an open panel draws two rows without panicking | `overlay_ui::headless::a_frame_with_two_rows_draws_without_panicking` |
| Escape closes the panel | `overlay_ui::headless::escape_closes_the_panel` |
| an empty box means an open end | `boxes::tests::an_empty_box_is_an_open_end_not_an_error` |
| a rejected box leaves the band alone | `boxes::tests::an_invalid_box_leaves_the_band_alone` |
| a hotkey listener survives a channel error | `gui::lifetime_tests::a_listener_that_failed_once_keeps_listening` |
| a capture that never answers is released | `gui::lifetime_tests::a_capture_that_never_answers_does_not_block_the_next_one` |
| edits coalesce into one search | `prices::tests::only_the_last_selection_of_a_burst_is_searched` |
| the parse fits the 80 ms budget | `tests/overlay_cost.rs` (ignored): mean 0.26 ms, worst 0.36 ms |
| a held hotkey does not toggle twice | `overlay_ui::tests::a_held_hotkey_is_ignored_inside_the_guard` |

**Not measured, and open:**

* **The hotkey-to-panel latency.** Only the parse quarter is measured. The
  panel logs `overlay opened in N ms (hotkey to selection)` on Windows.
* **Idle RAM and idle CPU.** Measured on macOS only: 93-103 MB and 0.6-0.9 %
  with the panel closed. Both miss the targets in `README.md`
  (under 60 MB, under 0.1 %). See `BACKLOG.md`.
* **Click-through and Alt+Tab exclusion.** `WS_EX_LAYERED` and
  `WS_EX_TOOLWINDOW` are not set; `BACKLOG.md` says why and what closes it.
* **A click outside the panel.** The panel closes on Escape and on its own
  Close button. A click that lands on the game behind an unfocused viewport is
  not delivered to the viewport at all, so "close on outside click" is not
  implemented; the toggle key does the same job with one keypress.

## What Phase 3 and Phase 4 must not do

* Phase 3 must build the query from `Selection`, not from the raw `Item`: the
  include flags, the bands and the single-value choice live in one tested
  place.
* Phase 4 must not compute ranges or pseudo totals itself. It draws
  `Selection` rows and writes back edits.
* Neither phase may add a "smart" default that is not in this document. If a
  default turns out wrong, this file changes first, with the measurement that
  forced the change.
