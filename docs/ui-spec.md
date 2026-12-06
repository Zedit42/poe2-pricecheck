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

---

## 1. Include checkbox

Every mod row carries its own `include` flag.

* Default: **off** (`include_by_default = false` in config).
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
* Default include: **on** (`query.pseudo_include_by_default = true`). Unlike a
  mod row, a pseudo filter narrows rather than excludes, and it is the single
  most useful filter on a rare item.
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

## 10. Reset

One button, `Reset`, returns every row to its default band and default include
flag, and clears any ratio button state. It does not clear the item or close
the overlay. Implementation is `Selection::reset(&Spec)` over the parsed
`Item`; the overrides (edited min/max, include flags) are a separate layer, so
reset is a drop of that layer rather than a recomputation per row.

---

## Config keys (all optional, defaults shown)

```toml
[query]
range_width = 0.3            # band half-width, §3
ratio_presets = [60, 80, 90, 100]   # §4
include_by_default = false   # §1
pseudo_include_by_default = true    # §8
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
| the panel opens fully on one monitor | `placement::tests`, eight cases including the two-monitor layout that produced the bug |
| `reduced` is negated, the line is not | `rare-crossbows-pandemonium-core.txt` → `-35` from `35% reduced` |
| reversed tier window does not affect the band | `reversed_window_is_detected_and_normalised` |
| default selection is sendable | `tests/session.rs` (a pseudo-only selection) |

**Not measured, and not to be described as if it were:**

* **The ratio buttons have not been pressed by a person.** They exist in the
  panel and `Overlay::apply_ratio` moves min while leaving max alone (unit
  test), but no human has clicked one and judged whether the result looks
  right. Whether 60/80/90/100 is the right set of presets is a product
  judgement, not a measurement.
* **Debounce timing is untested end to end.** `prices::coalesce` is tested for
  the coalescing rule (ten posts inside the quiet period become one search),
  but the window that produces those posts has not been driven by a hand on a
  real keyboard.
* **Returning 0 results when every mod row is ticked is an interpretation.**
  Measured: six narrow bands ANDed on one crossbow give `total: 0`. The
  explanation (each band is a narrowing condition, so ANDing all of them is
  narrower than any real listing) was **not** proven by removing rows one at a
  time. It is a reading of how the query is built, and it is why the default is
  pseudo-only.
* **Pseudo rules other than the six wired here** are listed below as not
  computed. `stats.json` holds 36 pseudo ids; six are used.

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
