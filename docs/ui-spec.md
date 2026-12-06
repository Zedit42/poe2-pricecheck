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

**The row shows which value was used**: `36.5 (of 26-47)`. One value per row,
because the API takes one range per stat id.

### Why `mean` and not `lower`

This was measured against the live trade API (2026-12-06), not decided:

```
POST /api/trade2/search/poe2/Standard
{"query":{"stats":[{"type":"and","filters":[
   {"id":"explicit.stat_3032590688","value":{"min":40,"max":40}}]}]}}
```

On `Adds 14(10-15) to 26(18-26) Physical Damage to Attacks`, `min=max=40`
returns only listings whose **(X+Y)/2** is 40. Filtering on the lower end
would have matched items this one does not resemble; filtering on the
midpoint matches how the site itself builds the filter.

The band is therefore built around the midpoint too: `min = 40*(1-w)`,
`max = 40*(1+w)`. The two numbers printed on the item stay visible in the
label, and the `(of 26-47)` suffix names the pair they came from.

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
* Requests pass through the rate limit governor (§`src/ratelimit.rs`). If the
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
value is negated, and the row is labelled `8% reduced (filtered as -8%)` so the
number in the box never looks wrong.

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

## What Phase 3 and Phase 4 must not do

* Phase 3 must build the query from `Selection`, not from the raw `Item`: the
  include flags, the bands and the single-value choice live in one tested
  place.
* Phase 4 must not compute ranges or pseudo totals itself. It draws
  `Selection` rows and writes back edits.
* Neither phase may add a "smart" default that is not in this document. If a
  default turns out wrong, this file changes first, with the measurement that
  forced the change.
