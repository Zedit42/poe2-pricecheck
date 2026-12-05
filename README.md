# poe2-pricecheck

A lightweight price check tool for Path of Exile 2. It does what Awakened PoE
Trade and Exiled Exchange 2 do, without Electron or Chromium.

Rust + egui. One native window, no WebView, no render loop idling in the
background.

## Status

- [x] **Phase 0** - repository, data cache, rate limit parser, empty window
- [x] **Phase 1** - clipboard parser, stat id lookup. Measured on nine real
      clipboard samples: 62 of 62 mod lines resolve. Details below.
- [x] **Phase 2** - global hotkey, clipboard capture and restore, capture mode.
- [ ] Phase 3 - trade API search/fetch plus rate limit governor
- [ ] Phase 4 - overlay window
- [ ] Phase 5 - performance measurement

## Query model and UI contract

`docs/ui-spec.md` is the contract for Phase 3 (query builder) and Phase 4
(overlay). Its implementation is `src/query.rs`: include flags, default value
bands, ratio buttons, two-value lines, pseudo rows and reset all live there, so
the overlay is a view over tested data rather than a place where a range is
decided. Measured on the corpus (`tests/query_corpus.rs`): 62 mod lines become
**58 filter rows**, 4 lines are reported as not filterable (constant mods with
no number), and all 58 bands are ascending.

## Constraints

This tool does not read game memory, does not sniff packets and does not inject
DLLs. The only data source is the game's own copy feature: Ctrl+Alt+C is sent,
the clipboard is read, and the previous clipboard contents are written back.

One key press produces one game action. There is no macro chain.

---

# Building on Windows (primary path)

This section targets Windows 10/11. Follow it in order and check the output of
each step. The commands are for PowerShell.

## 1. Rust toolchain

```powershell
winget install Rustlang.Rustup
```

After installation, **close and reopen the terminal** so PATH is refreshed.
Check:

```powershell
rustc --version
cargo --version
```

Expected: both print a version (`rustc 1.7x` or newer). If `cargo` is not found,
`%USERPROFILE%\.cargo\bin` is not on PATH; reopening the terminal usually fixes
that.

The default toolchain must be MSVC:

```powershell
rustup show
```

You should see `stable-x86_64-pc-windows-msvc`. If not:

```powershell
rustup default stable-msvc
```

## 2. MSVC linker (mandatory)

Rust needs Visual Studio Build Tools for `link.exe`. Rustup alone does not
provide it. **Skipping this step fails the build with `linker 'link.exe' not
found`.**

```powershell
winget install Microsoft.VisualStudio.2022.BuildTools
```

In the **Visual Studio Installer** window that opens, select the "Desktop
development with C++" workload and install it. That workload brings in:

- MSVC v143 compiler and linker
- Windows 10/11 SDK
- C++ CMake tools

The download is about 7 GB. This workload alone is enough; the full Visual
Studio is not required.

After installation, reopen the terminal and check:

```powershell
where.exe link
```

It must print a path (`...\MSVC\14.4x.x\bin\Hostx64\x64\link.exe`). If it does
not, build from the "x64 Native Tools Command Prompt for VS 2022".

## 3. Clone and build

```powershell
git clone https://github.com/Zedit42/poe2-pricecheck
cd poe2-pricecheck
cargo build --release
```

Expected final line:

```
Finished `release` profile [optimized] target(s)
```

The first build downloads dependencies (egui/eframe) and takes a few minutes.
Later builds finish in seconds.

`Cargo.lock` is committed; dependency versions are pinned.

## 4. Download the data files

```powershell
.\target\release\poe2-pricecheck.exe data --refresh
```

Expected output (sizes measured 2026-12-06):

```
downloading: stats ... done (835 KB)
downloading: items ... done (182 KB)
downloading: static ... done (180 KB)
```

Then verify:

```powershell
.\target\release\poe2-pricecheck.exe data --status
.\target\release\poe2-pricecheck.exe data --check
```

`data --check` must print "valid json" for all three files and end with
`3 valid, 0 broken`.

Cache location on Windows:

```
%LOCALAPPDATA%\poe2pricecheck\poe2-pricecheck\cache\data\
```

## 5. Open the empty window (artifact proof)

```powershell
.\target\release\poe2-pricecheck.exe gui
```

A 420x300 window opens showing "poe2-pricecheck" and the version number. ESC or
the "Close" button closes it.

If the window does not open, send the console output as-is; the error message
will be there.

## 6. Try the clipboard parser (Phase 1)

```powershell
.\target\release\poe2-pricecheck.exe parse item.txt
```

or straight from the clipboard:

```powershell
Get-Clipboard | .\target\release\poe2-pricecheck.exe parse -
```

It prints the stat id every mod line resolved to; a line that does not resolve
shows up as `UNMATCHED`.

---

# GitHub Actions (re-enabled)

`.github/workflows/build.yml` runs on `windows-latest`: fmt + clippy + test +
release build, then publishes the `.exe` as an artifact.

It sat parked for one round because a billing lock on the GitHub account
rejected every job before it started:

```
The job was not started because your account is locked due to a billing issue.
```

The workflow file stayed in the repository throughout, so no code change is
needed to bring it back.

---

# Type checking on macOS

The real build happens on Windows. On macOS only a syntax and type check can
run:

```sh
rustup target add x86_64-pc-windows-msvc
cargo check --target x86_64-pc-windows-msvc --no-default-features
```

`--no-default-features` disables TLS. Reason: the TLS stack (`ring`) contains C
code that will not compile for an MSVC target from macOS. The type check covers
all code outside TLS; TLS itself is untouched.

---

# Commands

| command | what it does |
|---|---|
| `data --refresh` | downloads the three data files into the cache |
| `data --status` | cache status (size, freshness) |
| `data --check` | parses and validates the cache |
| `stats --count` | stats.json counting report |
| `parse <file>` / `parse -` | parses clipboard text |
| `gui` | opens the empty window |

---

# Phase 1 status

## Clipboard format (measured)

Nine real advanced-format Ctrl+Alt+C samples were collected on 2026-12-07 and
live in `tests/corpus/clipboard/`:

```
rare-crossbows-pandemonium-core.txt    unique-helmets-starkonjas-head.txt
rare-amulets-agony-pendant.txt         unique-body-armours-irongrasp.txt
rare-rings-armageddon-hold.txt         rare-rings-golem-twirl.txt
rare-boots-vortex-march.txt            rare-gloves-vengeance-grip.txt
rare-belts-golem-bond.txt
```

The structure below is what those files actually contain, not an expectation:

| element | measured shape |
|---|---|
| mod header | `{ Prefix Modifier "Cruel" (Tier: 3) - Damage, Physical, Attack }` on the line **above** the mod |
| headers seen | Implicit, Prefix, Suffix, Unique, Desecrated Prefix, Desecrated Suffix, Corruption Enhancement, Enhancement |
| section headings | none. There is no `Implicit Modifiers:` line, unlike PoE1 |
| rolled value | printed as `144(135-154)%`, range in parentheses after the real roll |
| rune mods | no brace header; the marker is a `(rune)` suffix on the line |
| unscalable mods | `Iron Grip - Unscalable Value`, name instead of a number |
| flavour text | unique items only, plain lines with no header |
| status flags | `Corrupted`, `Twice Corrupted` as single trailing lines |
| information | `Key: value` lines with `(augmented)` markers |

## Measured result

`tests/clipboard_corpus.rs` (10 tests) parses all nine samples:

```
62 of 62 mod lines resolve to a stats.json id
9 headers read: 8 rare, 1 unique; 5 armour, 1 weapon, 3 accessory
```

Per-sample:

| sample | class | mods | resolved |
|---|---|---|---|
| rare-crossbows-pandemonium-core | weapon | 7 | 7 |
| unique-helmets-starkonjas-head | armour | 5 | 5 |
| rare-amulets-agony-pendant | accessory | 8 | 8 |
| unique-body-armours-irongrasp | armour | 5 | 5 |
| rare-rings-armageddon-hold | accessory | 8 | 8 |
| rare-boots-vortex-march | armour | 7 | 7 |
| rare-rings-golem-twirl | accessory | 7 | 7 |
| rare-gloves-vengeance-grip | armour | 6 | 6 |
| rare-belts-golem-bond | accessory | 9 | 9 |

## Three lookup passes, and how often each is needed

| pass | what it fixes | corpus lines that need it |
|---|---|---|
| plain | nothing | 60 of 62 |
| `reduced` <-> `increased` swap | `35% reduced Attribute Requirements` is stored as `#% increased Attribute Requirements` | 1 |
| final-word singular | `Has 2 Charm Slots` is stored as `Has # Charm Slot` | 1 |
| `(Local)` table | armour/weapon base defence mods | 1 (`153% increased Evasion Rating` on a helmet) |

`tests/clipboard_corpus.rs::fallback_passes_are_named` pins the last three to
their exact corpus lines, so dropping a pass fails loudly.

## Local versus global

The `(Local)` table is consulted only for armour and weapon base types, taken
from the base type name via `tests/corpus/base-class.json`. Measured
discriminator, `same_text_different_class_gives_different_ids`:

```
Starkonja's Head (helmet):  153% increased Evasion Rating
  -> #% increased Evasion Rating (Local)   explicit.stat_124859000
Golem Bond (belt):          20% increased Evasion Rating
  -> #% increased Evasion Rating           explicit.stat_2106365538
```

Accessories never enter the `(Local)` table; asserted for every accessory sample.

## What is still not measured

- Currency, waystone, flask, jewel, gem, quiver, shield, wand, normal and magic
  rarity. None of them appear in the nine samples, so no assumption is made
  about them.
- Mod texts that span several lines in the clipboard. stats.json has 105 such
  templates; the corpus contains no item that prints one, so the two-line
  combination lookup is **not implemented**.
- Pseudo stats (total resistance, total life). Not computed.
- Option stats whose value is a choice rather than a number. Read from the
  `|` separator in the stat id, but not yet produced by the parser.

## Earlier measurement (still valid)

`tests/corpus_locks.rs` (7 tests) runs the same lookup on **89 unique mod lines
extracted from live `trade2/fetch` responses** (2026-12-06). All 89 resolve:
**89/89**. That measurement covers bracket markup and the signed/unsigned
template variants on real trade data, independent of any clipboard sample.

---

# Phase 2: hotkey, capture, restore

```
poe2-pricecheck capture           hotkey -> Ctrl+Alt+C -> clipboard -> parse
poe2-pricecheck capture --once    same, without registering a hotkey
poe2-pricecheck query <file>      the filter rows for a parsed item
```

`capture` prints one line per press: item, mod count, filter row count, the
measured capture latency and what happened to the clipboard.

## What it does, in order

1. Reads the current clipboard text.
2. Sends `Ctrl+Alt+C` once (`SendInput`): Ctrl down, Alt down, C down/up, Alt
   up, Ctrl up. One chord, no repeat.
3. Polls the clipboard every 5 ms for up to 400 ms until the text changes.
4. Writes the previous text back, unless the clipboard changed again after the
   read (then the newer content wins).

A timeout is an error, not a fallback: the tool never prices the user's old
clipboard.

## What it does not do

No game memory read, no packet capture, no DLL injection, no keyboard hook, no
retry of the key press, no second shortcut. The clipboard is the whole channel.

## Clipboard restore limits

* **Text** is restored.
* **Anything that is not text** (an image, copied files) is **left alone**. The
  overlay reports `left as is (not text)`. Re-serialising unknown clipboard
  formats risks destroying the user's data, which is worse than leaving the item
  text behind.
* If the clipboard changed again after the read, nothing is restored.

## Known limitation: bare `.`

A bare `.` also fires while typing in the game's chat box. This is left in place
for this phase by decision. The fix is configuration, not code:

```toml
[hotkey]
key = "."
modifiers = ["ctrl"]
```

`modifiers` accepts `ctrl`, `alt`, `shift`, `super`, in any combination, and is
validated at startup (an unknown modifier fails with a message naming it).

## Measured

* `src/capture.rs`: 5 tests, including a real clipboard round trip (previous
  text restored) and a timeout that must not return stale text.
* `src/hotkey.rs`: 6 tests for key and modifier parsing, including the error
  message for an unknown key.
* `src/keyboard.rs`: 1 test; the Windows path cannot be asserted in a unit test
  because it types into whatever window has focus. It is exercised by
  `capture` on the target machine.

**Not measured: the end-to-end latency from keypress to visible overlay.** The
overlay is Phase 4. `capture` prints the capture half of it (shortcut to
clipboard text); the target of 80 ms from hotkey to visible window is measured
in Phase 5, on Windows, against Exiled Exchange 2.
