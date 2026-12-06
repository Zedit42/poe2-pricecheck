# Backlog

Known work that is not in the current build. Every item says what it is, why
it is not done, and what finally closes it. Nothing here is a guess about the
future: an item exists because it was hit.

## Packaging

### Code signing certificate

**What.** The `.exe` is unsigned. Windows SmartScreen shows "Windows protected
your PC" on first run, and the user has to click *More info* then *Run anyway*.
README documents the path, but a non-technical user is lost at that screen.

**Why not done.** A code signing certificate costs money (an OV certificate is
roughly 100-400 USD per year, and SmartScreen reputation still has to build up
over weeks; an EV certificate helps immediately and costs more). It is a
purchase decision, not an engineering one.

**What closes it.** A certificate bought and its subject name recorded here,
`signtool sign` added to the release workflow, and one download on a clean
Windows machine with no SmartScreen warning.

**Related, and worth knowing.** Antivirus false positives are also reputation
driven. A signed binary is less likely to be quarantined, so signing addresses
both symptoms.

## Query model

### Pseudo stats beyond total resistance

`Selection::build` derives a pseudo row for total elemental resistance. Other
derived totals (total life, total attributes, total energy shield) are not
built, because the corpus of nine items does not exercise them.

**What closes it.** Items that carry the contributing lines (a rare with life on
several pieces is impossible on one item, so this needs a corpus of several
items per slot and a decision about what a "total" means for a price check).

## Parser

### Currency, waystones, flasks, jewels, gems, quivers, shields, wands

The clipboard corpus holds two weapons, four armour pieces, three accessories.
Nothing else. The parser has never seen a stack of currency or a waystone, and
their clipboard layout is different (no modifier tiers, a stack size line, a
description block).

**What closes it.** At least one real clipboard sample per category, added to
`tests/corpus/clipboard/`, and a test that names each new shape.

### Multi-line mod templates

`stats.json` holds 105 templates containing `\n`. No item in the corpus has
one, so pairwise combination lookup is not implemented. It is not a guess that
this will be needed: the templates exist.

**What closes it.** One item with a multi-line mod, then the lookup tries
single lines first, then adjacent pairs.

## Distribution

### Tray icon and first-run screen are not visually verified

Both have state-machine unit tests and both compile, but nobody has seen them
on a Windows desktop. The tray icon in particular cannot be exercised on macOS
in the way it will be used.

**What closes it.** One run on Windows with a screenshot of the tray menu and
the first-run window.
