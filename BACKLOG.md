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

## Overlay

### The window has no WS_EX_TOOLWINDOW / WS_EX_LAYERED bits

**What.** Phase 4 asked for `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW`,
which is what makes an overlay able to be clicked through and to stay out of
the Alt+Tab list. eframe 0.29 exposes `with_always_on_top()` and
`with_taskbar(false)`; it does not expose a way to set an extended window style
or to make a window click-through. The panel is therefore always-on-top and
hidden from the taskbar, but it does appear in Alt+Tab and it takes clicks when
the user does not aim at it.

**Why not done.** Setting the style needs a Win32 call on the window handle,
which eframe does not hand out for a viewport in 0.29. It is a small `unsafe`
block once the handle is reachable, and a follow-up once the panel is in front
of the user.

**What closes it.** The overlay window's `HWND` obtained after its first frame,
`SetWindowLongPtrW(GWL_EXSTYLE, … | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)`, and a
manual check that the panel does not appear in Alt+Tab. Click-through
(`WS_EX_LAYERED` plus `WS_EX_TRANSPARENT`) is a separate decision, not an
obvious improvement: the panel has controls that must be clickable.

### The idle cost is measured only on macOS

**What.** Phase 4 measured idle RAM at 93-103 MB and idle CPU at 0.6-0.9 % on
this Mac (release build, panel closed, main window open). The targets are
under 60 MB and under 0.1 %. Both are missed, and the CPU figure cannot be
compared to the target directly, because `ps` reports a running average rather
than an instantaneous sample.

**Why not done.** Windows is the target platform and this machine is not.
More importantly the gap is structural, not a matter of tuning: egui redraws
the main window four times a second and both windows carry a font atlas.

**What closes it.** A Windows measurement with Task Manager on a release build,
then a decision: stop repainting the main window when nothing changes (the tray
icon would have to be driven by state transitions rather than a tick), and see
whether a Windows eframe process lands under 60 MB at all.

### The open latency is one quarter measured

**What.** `overlay_cost` measures the parse: mean 0.26 ms, worst 0.36 ms over
the nine corpus items. The other three quarters of the 80 ms budget are the
hotkey delivery, the `Ctrl+Alt+C` round trip through the game and the first
frame, and none of them can be measured on macOS.

**Why not done.** They need Windows and a running game.

**What closes it.** The panel already logs `overlay opened in N ms (hotkey to
selection)`; a Windows run of the release build produces the number.

## Query model

### Pseudo stats beyond total resistance

`Selection::build` derives a pseudo row for total elemental resistance. Other
derived totals (total life, total attributes, total energy shield) are not
built, because the corpus of nine items does not exercise them.

**What closes it.** Items that carry the contributing lines (a rare with life on
several pieces is impossible on one item, so this needs a corpus of several
items per slot and a decision about what a "total" means for a price check).

### The midpoint measurement covers one stat id

**What.** `docs/ui-spec.md` §5 says a two-value stat is filtered on the
midpoint. That was measured on `explicit.stat_3032590688` (`Adds # to #
Physical Damage to Attacks`) only: ten live listings, all with a different
lower end, a different upper end and the same midpoint. Every two-value stat in
the corpus is an `Adds X to Y` damage mod, so a second shape could not be
tested.

**Why not done.** There is nothing else to test against. Guessing a second
shape into the corpus would prove nothing.

**What closes it.** One item with a different two-value shape (a duration pair,
a `#-#` range), the same listing-level check, and the result written into §5.

### A phantom rate limit hit can outlive the count that created it

**What.** The governor synthesises hits for requests the server counted but
this process did not send (another program, an earlier run). Their timestamps
are unknown, so they are stamped at `now`, which is the worst case. When the
server's own count drops as its window rolls over, those phantoms stay, so the
governor can keep waiting for room the server has already granted.
`governor::tests::a_phantom_outlives_the_server_count_that_created_it` pins the
behaviour and is written to fail the day it is fixed.

**Measured consequence.** The 58 s total in the twelve request burst on
2026-12-08 is now attributed: two waits of about 9 s each on `5/5@10s` with
`unseen=1` and `unseen=0`. So the phantoms did not cause that burst. A 38.9 s
wait in the same family of runs is still unexplained and would need the same
log at the time it happened.

**Proposal, not applied.** Keep the phantoms but let a *lower* server count
shrink them: when `used` falls by k between two responses, drop the k oldest
phantoms in that window. That is one line of state, it cannot under-count
below the server's own number, and it turns a whole-window wait into the
correct fraction of it. Not applied because it changes throttling behaviour and
needs its own live burst to prove it.

### Why `--all-rows` returns zero is an interpretation, not a measurement

**What.** Six narrow bands ANDed on one crossbow return `total: 0`. The
explanation in the docs is that each band narrows the search, so ANDing all of
them is narrower than any real listing. That reasoning was not tested by
removing rows one at a time.

**Why not done.** It changes no behaviour: the default is pseudo-only, and the
overlay sends what the user ticks.

**What closes it.** A row-by-row measurement on one item, recorded as a table.
Until then the document says "interpretation".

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

## Rate limiting

### Requests made outside the governor are invisible to it

**What.** During measurement, ad hoc `curl` and `python` requests were sent
without going through `Session`. The governor cannot see them, so a later
in-process request can be refused by a block this client caused. Measured
directly: one such block lasted 509 s.

**Why not done.** Not a code defect: a second program on the same IP has the
same effect and cannot be seen either. The governor does honour a `429`
`Retry-After`, which is what recovers from it.

**What closes it.** Nothing in this codebase. Worth knowing before any
measurement session: use the tool, not a second client.

## Verification

### The release asset is verified by hand

**What.** `v0.2.0` was checked after upload: anonymous download, `PE32+
executable (GUI) x86-64`, subsystem 2, 4 398 080 bytes, 20 static imports all
Windows system DLLs, no `VCRUNTIME` / `MSVCP` / `api-ms-win-crt`. That check
was done by hand with a Python PE reader; nothing in the repository does it.

**Why not done.** It is a one-off per release and the CI cannot inspect its own
uploaded asset.

**What closes it.** A `verify-release` job that downloads the published asset
and asserts subsystem, size and import list after upload.
