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

**What was done instead, 2026-12-15.** Measured on the published 0.11.0 asset:
the PE resource directory was empty (`rva=0x0 size=0`), so the file carried no
version block, no product name, no icon and no manifest — a scanner had nothing
to read but the code. It now carries all four, generated from
`CARGO_PKG_VERSION` in `build.rs`, and `scripts/pe_resource.py` reads the
shipped file in both CI jobs and fails when the block is missing. The release
note names the SHA256 and links a VirusTotal lookup for that hash, and the
README has the exception steps. **None of this replaces a signature**, and the
VirusTotal score was not measured before and after: no key was available, and
an upload of this file to a public scanner was not something to do on the
user's behalf without asking. What is measurable is the file's own content, and
that is what the gate checks.

## Data

### The base-type map was a hand-written sample of 13 entries

**What.** `item_class` answers "is this base type armour, weapon or something
else", which decides whether `(Local)` stat templates are tried. It read
`tests/corpus/base-class.json`, 13 base types copied by hand from a sample of
`trade2/data/items`.

**Measured 2026-12-15.** `items.json` lists **3130** base types. With the
embedded list, **3117** of them were classified `Other`, so `(Local)` templates
were never attempted for any of them. A new season's `Trapper Hood` is one of
those: present in the downloaded file, absent from the list.

**Done.** The map is now built from the cached `items.json` on every launch
(`item_class::parse_items`, `worker::load_base_classes`), and the embedded list
is only the answer before the first download finishes. The file is already
refreshed by the TTL, so a new season's base types arrive by themselves.
`items.json` was measured at 3130 entries with 1100 armour, 339 weapon and 65
accessory; `Trapper Hood` now classifies as armour with `uses_local = true`.

**Still open.** Whether the *stat* side keeps up: a base type the file knows is
only useful if its mods also resolve. That is the same question as an unmatched
line and is tracked there.

## Overlay

### The category section of the settings window has never been clicked

**What.** Fourteen tick boxes, a refresh slider and an "open the category
window" button. The grid draws in a headless frame, the hidden list round-trips
through `state.toml`, unticking a group is proved to move the panel's choice
(`category_panel::hidden_tests`), and the measurement path shows the count line
in the log (`settings: category picker shows 12 of 14 group(s)`). No person has
ticked one of those boxes.

**Why not done.** It needs a Windows run with a person in front of it.

**What closes it.** A screenshot with a group unticked, and the picker in the
category window without it.

### The settings window is connected but has never been clicked

**What.** Tray → `Settings` opens a window with an opacity slider, a hotkey
picker and a league combo box; every change is applied as it happens and the
file is written when the window closes.

**Measured.** `settings_flow` (nine tests) covers the sequence: a failed hotkey
change stays pending instead of being recorded as done, an applied opacity is
not sent twice, a new league reaches the search URL, a late league list does not
replace a choice, and closing an untouched window pins nothing. `settings_ui`
draws four headless frames, including an empty league list and a key that cannot
bind.

**Not measured.** Nobody has clicked a control. Whether the slider is usable,
whether the combo box opens on a real window, and whether the opacity change is
visible while dragging are open until a Windows run says so. The path exists for
that run: `poe2-pricecheck gui --settings`, which opens the window on the first
frame and logs `settings screen opened (measurement path)`.

**What closes it.** One Windows run with the window open, dragging the slider
and changing the key, and a log showing `settings: opacity N% ... applied`.

### Changing the league mid-session

**What.** The settings window changes the league, and the price thread reads it
per request, so the next search uses the new one. `settings_flow::record` is
tested, and `prices::league_from_path` reads the name back out of the URL.

**Not measured.** No live search has been made after a league change. The
league is the one part of the request that is not covered by the trade API
governor: a wrong league answers 404, and the panel would show an empty result
rather than an error.

**What closes it.** A league change followed by a price check, with the search
line in the log naming the new league.

### What the first Windows runs of the no-window build showed, and what fixed it

Measured 2026-12-11 on Windows, from logs, before this round of fixes:

| symptom | cause | fix, and how it is verified |
|---|---|---|
| No window, no tray icon, no hotkey. Only way out was Task Manager | The root window was created with `with_visible(false)`. Windows sends `WM_PAINT` only to visible windows, so eframe never drew a frame and every wake-up (hotkey, tray click, price answer) was queued and dropped | Root window is now visible, 1x1, at -32000,-32000. **Verified**: the log shows `frame 1..5 painted` and the hotkey press that follows it |
| `tool window style applied to 0 window(s)` on every launch | The enumeration skipped invisible windows, and the root window is hidden at that point | The handle from `CreationContext` is used for the root (`apply_root`), and the enumeration no longer skips hidden windows. **Verified** on the next Windows run |
| Tray `Quit` did nothing | **Not diagnosed.** `ViewportCommand::Close` is not a dead end: measured on macOS the loop ends one frame later. So either the menu click never reached the flag, or the flag was never read by a frame | Both routes are now taken (the command and a native `WM_CLOSE`) and both hops are logged: `tray quit clicked`, `shutting down (tray quit)`, `posted WM_CLOSE ... yes/no`. **Which hop failed will be visible in the next Windows log** |
| Several copies stayed alive | `TcpListener::bind` on Windows succeeds unless the first socket used `SO_EXCLUSIVEADDRUSE`, which Rust does not set | Named mutex (`CreateMutexW` + `ERROR_ALREADY_EXISTS`) on Windows; the socket is kept as a second line. **Unverified until the next Windows run** |
| The first-run screen could be dismissed and never found again | There was no other screen | Tray → `Show status` opens a panel with the state, hotkey, data, last capture and log path. **Unverified until the next Windows run** |

**Still open from that list.** The panel was never seen on Windows, so
"the panel comes to the front over a borderless game" is unmeasured. The code
posts `SetWindowPos(HWND_TOPMOST)` plus `SetForegroundWindow` on the first frame
of an open, and logs whether the call succeeded.

### Click-through is not wanted; tool window style is in

**Done.** `src/win_style.rs` adds `WS_EX_TOOLWINDOW` after the window exists,
found by process id, because eframe 0.29 does not hand out a viewport's native
handle. Off Windows it is a no-op that returns 0, and the caller logs the count
so a silent zero is visible. Whether it actually keeps the panel out of Alt+Tab
is **unverified**: macOS cannot answer that, and the first Windows run reported
`tool window style applied to 0 window(s)` because no visible top-level window
existed at that point in the demo path.

**Not done on purpose: click-through (`WS_EX_LAYERED` + `WS_EX_TRANSPARENT`).**
The panel has checkboxes, text fields and buttons. A click-through panel cannot
be used, so this is not an improvement to schedule; it would be a separate mode
at most.

**What closes the tool window question.** A Windows run with the panel open, then
Alt+Tab and a look at the taskbar. The log now prints
`tool window style: root applied to N of M window(s)` and names the hidden
count, so a zero is explainable.

### Translucency: shipped, and the cost is still unmeasured

**Shipped.** The panel is translucent: `WS_EX_LAYERED` plus
`SetLayeredWindowAttributes` from `win_style::set_alpha`, at 80 % by default,
adjustable from the settings window and from `config.toml`. The log names the
call and its result, so a refusal on Windows is visible rather than guessed:
`panel opacity: 80% (alpha 204) applied`.

**Still unmeasured.** The GPU and CPU cost of the translucent panel against an
opaque one. Nothing here contradicts the reason this project exists only if the
number turns out small; that is an assumption until it is measured. If it is
expensive, the default goes back to opaque and the setting stays.

The paragraph below is the original note, kept because the reasoning still
applies to the measurement.

The panel was opaque on purpose until this round. A translucent panel needs
`WS_EX_LAYERED` (per-pixel alpha), which has a GPU cost, and this project exists
to be lighter than the tools that pay it. Requested design: dark translucent
background at 80 % opacity, rounded corners, adjustable from `config.toml`.

**Why not now.** The cost is not measured on any platform. The plan is to
measure CPU and GPU with the panel open in both modes on Windows and only then
decide whether the default stays opaque. If it is expensive the setting stays,
the default does not.

### The idle cost is not measured on the target platform

**Decision (this commit).** macOS numbers are not Phase 5 numbers. EE2 is a
Windows application, the comparison happens on Windows, and `ps` and `top`
disagree on this Mac by a factor of three for the same process (≈97 MB RSS
versus 34 MB RSIZE). Reconciling that would be work spent on the wrong
platform. Every idle figure in this repository is now labelled with the
platform it came from, and no target is claimed met.

**What changed anyway.** The main window is gone. It was redrawing four times a
second while idle and was measured at 93-103 MB with it open; that redraw was
the specific waste this project exists to avoid. Only the tray icon persists
now, and panels exist only while they have something to say.

**What closes it.** Task Manager and `Get-Process` on Windows, on a release
build, with the app idle and with the panel open. One tool for both this app and
EE2, or the comparison is meaningless.

### The open latency is one quarter measured

**What.** `overlay_cost` measures the parse: mean 0.26 ms, worst 0.36 ms over
the nine corpus items. The rest of the 80 ms budget is hotkey delivery, the
`Ctrl+Alt+C` round trip through the game, and the first frame.

**Also measured, and not part of the target.** Cold start to event loop up on
this Mac: 69, 73, 79, 76, 75 ms over five release runs (mean 74.4). That is the
500 ms cold start budget with room to spare, but it is a macOS number.

**What the demo path does not measure.** `gui --demo` opens the panel with
`began = now` inside the same frame, so its latency is always 0 ms. The log now
says `demo panel up after 0 ms, not a measurement` rather than presenting it as
a result. A real number comes only from a real hotkey.

**What closes it.** One Windows run with the game open. The log line is
`overlay visible after N ms (hotkey to first frame)`.

### Fixed: a downloaded stats file did not rebuild the index

**What.** The season question, answered by reading the code rather than
assuming. The launch sequence checked freshness, downloaded whatever the TTL had
expired, and then built the index only `if index.is_none()`. Nothing ever set
the slot back to `None`. So the first launch built the index, and every later
run that downloaded a new `stats.json` kept answering from the old one.

**Why that matters.** A new season changes the stat list. The download happened,
the TTL looked like it worked, and the panel silently kept matching against last
season's templates until the process was restarted by hand. The user's symptom
would have been "the new mods never match", which reads like a parser bug.

**What fixed it.** `worker::forget_index_after_download` drops the index when
`stats` was among the downloaded files, and leaves it alone for `items` and
`static` (they do not feed it, and a rebuild is 855 KB of JSON).
`worker::season_tests` holds both halves.

**What is still not measured.** That a real season change produces a different
`stats.json` with new stat ids. The mechanism is tested; the event has not
happened in front of this build.

### The category picker's request cost is arithmetic for the large groups

**What.** 14 groups, each priced through the exchange endpoint in batches of 10
`want` tags (measured cap). Ritual is 8 batches and was watched going out:
`category fetch: 8 batch(es) for Ritual in Forbidden Rites`, 76 tags, 0 refusals.
Runes is 213 tags, 22 batches, and has never been priced end to end.

**Why not done.** It is the same code path with a larger list, so the expected
result is "22 requests, the governor waits, prices arrive". That expectation is
not a measurement, and a window that looks frozen for a minute on Runes would be
a real complaint.

**What closes it.** One run with Runes chosen, the log showing all 22 batches and
the wall clock time.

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

### Fixed: a phantom rate limit hit outliving the count that created it

**Was.** The governor synthesises hits for requests the server counted but this
process did not send. Their timestamps are unknown, so they were stamped at
`now`, the worst case. When the server's count dropped as its window rolled
over, those phantoms stayed, so the governor kept waiting for room the server
had already granted.

**Fix (this commit).** `observe` remembers the previous report per window and,
when `used` falls by k, drops the k oldest synthetic hits in that window. It
never drops one of our own hits and never goes below the server's number.

**Measured after the fix.** Twelve searches: 12 ok, 0 refusals, 0 transport
errors, 22 s elapsed with 19.3 s waiting, four waits attributed and every one
of them a full `5/5@10s` window:

```
wait search window-full 5/5@10s free_in=8.9s unseen=1
wait search window-full 5/5@10s free_in=9.0s unseen=0
wait search window-full 5/5@10s free_in=9.0s unseen=1
wait search window-full 5/5@10s free_in=9.0s unseen=0
```

**Still open.** A 38.9 s wait in an earlier run of the same test is not
explained. That run predates the wait log, so there is no record of which rule
fired. The same burst now takes 22 s, so it has not reproduced. Treat 38.9 s as
unexplained until it happens again with the log in place.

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

## Diagnostics

### The application could be invisible on Windows, and the log could not say why

**What was wrong.** Two independent faults, both found only from a Windows log
on 2026-12-10:

1. **Nothing logged on success.** Tray install, hotkey registration, frame
   count, download progress and the log file's own path were silent. Only
   failures were written. "There is no tray line" was therefore
   indistinguishable from "the tray was never installed" — which is exactly how
   it was reported, twice.

2. **The hidden root window froze the event loop.** `with_visible(false)` meant
   Windows never sent `WM_PAINT`, winit therefore never delivered
   `RedrawRequested`, and eframe never drew a frame. Every wake-up (hotkey,
   tray click, price answer) called `request_repaint()`, which only queues a
   paint for a window that will never be painted. The process ran forever with
   no window, no tray icon and no hotkey.

**Done.** Both are fixed: commit 54f62b9 adds success logging for every step
above, and f8c9760 keeps the root window visible but parked at (-32000,
-32000), 1x1, out of the taskbar. The tray now reports
`tray icon in tray` or `NOT IN TRAY` from `Shell_NotifyIconGetRect`, because
`tray-icon` 0.24 discards the result of `Shell_NotifyIconW(NIM_ADD)` and
returns `Ok` even when the shell refuses the icon. "Ok" is not "in the tray".

**Open.** Whether the off-screen window fixes it on Windows is **not
verified**; the next Windows log is the measurement. Idle cost of a visible
1x1 window is likewise unmeasured and belongs to the Phase 5 table.

### state.toml said `show_tip = false` and nobody knows how it got there

**What.** The test machine's `state.toml` had `show_tip = false`, so the
first-run screen never appeared. The user reports never having ticked the box.

**What is ruled out.** Both commits that can write the file
(`3833d7d` and `a513656`) only write it when the box is ticked; checked by
walking every revision that mentions `show_tip: false`. Neither writes it
unconditionally.

**What is still possible.** The box was ticked at some point, the file was
edited by hand, or a build between those two commits wrote it — the latter two
cannot be told apart from here.

**What closes it.** A `show_tip` log line on every launch (done, 54f62b9) and a
fresh profile: delete `state.toml`, launch, dismiss the tip with *Got it* and
no tick, then check that the file says `true` or does not exist.

### Every capture still loses one line

**What.** Windows runs of v0.2.0 line-based output show `7/8 matched` and
`6/7 matched`: one mod line per item is not resolved to a stat id, and the log
does not say which.

**Done.** `Selection.unmatched` already carries the text of each unresolved
line. Only the count is logged.

**What closes it.** Log the text of each unmatched line, then compare against
the corpus. No line should be unexplained; `docs/api-verification.md` lists the
shapes that are known to be hard.

### Open: the panel's placement mistakes are worth catching twice

**What.** `placement::open_at` clamps a remembered position onto a monitor. What
it does not do: keep a position per monitor layout, or detect that the layout
changed while the panel was closed. A user who rearranges displays between
launches gets the default, which is at least visible.

**Not urgent.** The visible failure is gone (the panel is always fully on
screen). This is about the position being the *right* one, not an on-screen one.

### Open: `refs/tags/latest` used to point at the first rolling build

**What.** Measured 2026-12-12: the rolling prerelease page showed commit
`183727a` and a build time from the previous day, while the asset beside it was
from fourteen hours later. `action-gh-release` updates the release object and
its asset but does **not** move a tag that already exists, so the tag stayed on
the first rolling build forever.

**Fixed.** The workflow now force-moves `refs/tags/latest` to `${{ github.sha }}`
before publishing. Nothing verifies it on the next run; if the force push starts
failing the release page will silently go stale again.

### Decided against: `WS_EX_TRANSPARENT`

**What.** Click-through would let clicks pass to the game under the panel.

**Why not.** The panel is full of checkboxes, text boxes and buttons. A
click-through panel cannot be used at all. Recorded here so it stops being
proposed: the panel has to take clicks, and the game does not need them while a
price check is open.

### Open: Phase 5 comparison numbers

Everything below is unmeasured on Windows and cannot be measured from here:

* idle RAM (Task Manager default column; `PrivateMemorySize64` in scripts)
* idle CPU
* hotkey to first frame, `overlay visible after N ms (hotkey to first frame)`
* cold start to tray icon

Measured so far, on macOS, and **not** Phase 5 numbers:

* parse + selection over the nine corpus items: mean 0.26 ms, worst 0.36 ms
* index build once per launch: 34 ms
* cold start with `--demo`, five release runs: 69/73/79/76/75 ms

### Backlog: features, all off by default

Every one of these is a module that does nothing while it is off: no thread, no
download, no window. The single hotkey becomes context-sensitive — a waystone
gives map warnings, an item gives a price check, a currency gives an exchange
rate.

* **Dangerous map mods.** Copy a waystone, show reflect / no leech / no regen /
  extra damage in colour. No network, the current parser is enough. Highest
  value of the list.
* **Roll quality.** Each mod's position inside its tier range as a percentage,
  colour-coded bar. The data is already there.
* **Stash search regex.** Build a regex from the ticked mods and copy it. Fully
  local.
* **Item comparison.** The equipped item beside the captured one.
* **Currency exchange rates.** The trade site's exchange endpoint.
* **Price history.** poe.ninja PoE2 economy, cached daily.
* **Trade whisper helper.** Clicking a listing copies the purchase message to
  the clipboard. It never types into the game.
* **Vendor value.** "Is this worth picking up", from a local table.

**Refused by rule, not by effort.** Anything that sends a key or text into the
game: hideout macros, auto-reply, automatic responses. One key, one action.

## Two windows, one life (fixed 0.10.0)

`should_draw` listed the overlay, the panels and the settings window, and not the
category window. Measured 2026-12-16: an immediate viewport only exists while the
frame that draws it runs — egui drops the child viewport with "it was never used
this pass" and eframe destroys the native window — so five frames after launch
the category window was gone, and it came back only when the price panel opened.
That is exactly why the two looked as if they shared one life.

Fixed: `draws_anything` now takes the category window as one more reason, the
tool window style is applied when it appears (it was the only one of the three
still showing in Alt+Tab), and the tests state the user's three rules directly.

## The category window shook while dragged (fixed 0.10.0)

The drag strip followed `outer_rect.min + drag_delta`. `drag_delta` is the travel
since the drag *started*, not since the last frame, so every frame added the
whole distance again: the window overshot and snapped back.

Fixed: the same code the price panel uses. A drag sends
`ViewportCommand::StartDrag` and lets the window manager move the window; the
position is read once, when the drag ends. `with_active(true)` had to be added
too, because `egui-winit` checks `window.has_focus()` before calling
`drag_window()` and quietly does nothing without it.

Measured after the fix, macOS, `gui --categories --category Breach --quit-after
45`: the window priced four batches with **no price panel open at any point**.
