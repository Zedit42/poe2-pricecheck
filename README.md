# poe2-pricecheck

A lightweight price check tool for Path of Exile 2. Hover an item, press a key,
see what it is worth. No Electron, no Chromium, no overlay running in the
background.

## Download and run

1. Go to [Releases](https://github.com/Zedit42/poe2-pricecheck/releases/latest)
   and download `poe2-pricecheck.exe`.
2. Double-click it. Windows will warn about an unknown publisher, see below.
3. Start Path of Exile 2 in **borderless windowed** mode, hover an item and
   press `.`.

That is the whole setup. The first launch downloads the game data (about
1.2 MB) and shows a progress bar; later launches start instantly.

### What the file says about itself

The executable carries a Windows version block (product name, description,
company, version, original filename), an application manifest
(`requestedExecutionLevel=asInvoker`, per-monitor DPI aware) and an icon. It is
built with the static C runtime and stripped: no redistributable, no debug
symbols, no packer. Measured 2026-12-15 the published file had **no resource
directory at all** — it could not name its own product — which is one of the
cheapest things a false positive feeds on. `scripts/pe_resource.py` reads the
shipped file and fails the build when the block is missing.

### Windows SmartScreen

The executable is not signed with a code signing certificate, so the first run
shows "Windows protected your PC". This is expected for a small open source
tool. To run it:

1. Click **More info**.
2. Click **Run anyway**.

### If your antivirus removes it

This happens to unsigned tools, and this one has the three traits scanners
watch for: a global hotkey, the clipboard, and a synthetic keypress. It does
nothing else; see [What it does not do](#what-it-does-not-do). The executable
carries a version block, a product name and an application manifest so a
scanner has something to read besides the code, but that is not the same as
being signed.

Adding an exception, in Windows Security:

1. **Windows Security** → **Virus & threat protection**.
2. Under **Virus & threat protection settings**, click **Manage settings**.
3. Scroll to **Exclusions** → **Add or remove exclusions** → **Add an
   exclusion** → **File**, and pick `poe2-pricecheck.exe`.
4. If the file was already removed from a folder, restore it from
   **Protection history** first: the same page lists what was blocked.

For a third-party product the menu differs but the shape is the same: an
allow-list entry for the file, not for the folder.

Better than an exception, if you want to check the file yourself: the release
page lists the SHA256 of the exact file, and the release notes link a
[VirusTotal](https://www.virustotal.com/) lookup for that hash. A report only
exists if someone has already uploaded that file; an empty page means nobody
has, not that the file is clean. To compare the hash locally:

```powershell
Get-FileHash .\poe2-pricecheck.exe -Algorithm SHA256
```

Code signing is the real fix and is in `BACKLOG.md`: it needs a certificate
that costs money every year, which this project does not have. Until then the
version block, the manifest and the hash are what can be done for free.

If a scanner flags it anyway, please report the false positive to Microsoft
([submission form](https://www.microsoft.com/en-us/wdsi/filesubmission)) and
open an issue here with the product name and the detection name.

### Borderless windowed

The game must run in borderless windowed mode, not exclusive fullscreen. The
tool needs to send a copy shortcut to the game and read the clipboard back; in
exclusive fullscreen the game owns the screen and this does not work.

## What it does not do

- It does not read the game's memory.
- It does not sniff network packets.
- It does not inject DLLs or install a keyboard hook.

The only data source is the game's own copy feature, the same one Ctrl+Alt+C
uses. One key press produces exactly one game action. There is no macro chain,
no repeated input and no second shortcut.

The clipboard is restored after each price check. If the clipboard did not hold
text (an image, for example) it is left untouched rather than rewritten.

## Configuration

The first launch writes `config.toml` into the settings folder listed under
*Files and the log* below. Nothing is asked; the defaults are usable.

Two things worth changing:

- **The hotkey.** A bare `.` also fires while typing in the game's chat box. To
  stop that, set `modifiers` in `config.toml`:

  ```toml
  [hotkey]
  key = "."
  modifiers = ["ctrl"]
  ```

- **The league.** `[league] name = "Standard"` by default.

Trade API requests carry an application name and the project address in the
User-Agent header, which is what GGG asks for.

## Files and the log

Two folders, kept apart on purpose: what you configure, and what can be thrown
away.

| what | Windows | macOS |
|---|---|---|
| `config.toml`, `state.toml`, `pricecheck.log` | `%APPDATA%\poe2pricecheck\poe2-pricecheck\config\` | `~/Library/Application Support/dev.poe2pricecheck.poe2-pricecheck/` |
| downloaded game data | `%LOCALAPPDATA%\poe2pricecheck\poe2-pricecheck\cache\data\` | `~/Library/Caches/dev.poe2pricecheck.poe2-pricecheck/` |

On Linux both live under `~/.config/` and `~/.cache/`.

The log's own path is written as the first line of the log every launch, so
when in doubt, open the file and read it there:

```
[1796562877] log file: C:\Users\you\AppData\Roaming\poe2pricecheck\poe2-pricecheck\config\pricecheck.log
```

Things worth looking for in it:

```
log file: C:\Users\...\pricecheck.log      where you are reading
root window handle: 0x...                   the native window, once per launch
single instance: guard acquired on port ... / second launch exits here
tray icon created (hwnd=0x...)              the icon exists
tray icon in tray (...)  /  NOT IN TRAY     the shell really has it
tray menu listener started                  the menu thread is alive
hotkey registered: . mods=[] code=Period id=46
hotkey pressed (id=46), frame requested     the press arrived
frame N painted, X ms since start           the loop drew a frame
tool window style: root applied to 1 of 1 window(s) (0 hidden)
tool window style: process applied to N of M window(s) (K hidden)
overlay visible after X ms (hotkey to first frame)
panel brought to front: yes (hwnd=0x...)    the panel is over the game
unmatched mod line: ...                     a line that resolved to no stat id
data download started / finished
tray quit clicked / shutting down (tray quit)
wait search window-full 5/5@10s ...         a rate limit wait and its reason
settings: category picker shows 12 of 14 group(s)
category window opened at (x, y)            from the settings window
category fetch: N batch(es) for X in <league>
category window closed (Close button or Escape)
data: stats replaced, dropping the built index   a new season's data
```

Use `Show status` in the tray menu for the same information without the file:
what the tool is doing, the hotkey, the data state, the last capture and the
log path.

`NOT IN TRAY` is the interesting one. The icon library reports success even
when Windows refuses the icon, so this line comes from asking the shell
directly.

Safe to delete: `state.toml` (the tip comes back, the panel moves to the middle
of the screen, every category is shown) and the data folder (it downloads
again). `config.toml` is yours; the application never rewrites it.

`state.toml` is what the settings window writes:

```toml
[ui]
show_tip = true
panel_x = 640               # where you dragged the panel
panel_y = 300
opacity = 70                # only when it differs from config.toml
league = "Conquerors of Wraeclast"  # only when you picked one
category_hidden = ["Vaal"]  # groups the picker does not offer
category_refresh_secs = 300
```

## Status

- [x] **Phase 0**: repository, data cache, rate limit parser, empty window
- [x] **Phase 1**: clipboard parser, stat id lookup. Measured on nine real
      clipboard samples: 62 of 62 mod lines resolve.
- [x] **Phase 2**: global hotkey, clipboard capture and restore
- [x] **Packaging**: single executable, static C runtime, tray icon, first-run
      screen, published releases
- [x] **Phase 3**: trade API search and fetch, two rate limit governors. The
      command line performs a full search and prints prices; the overlay that
      would call it is Phase 4.
- [x] **Phase 4**: overlay window — a modeless panel at a remembered spot,
      include boxes, editable min/max, ratio buttons, pseudo group, live count
      with debounce, reset, Escape to close, translucent (%80 default, from the
      settings window)
- [x] **Category window**: prices for the mechanic you are running, from the
      exchange endpoint. One window, a picker of the 14 groups in `static.json`,
      never fetched while closed
- [x] **Settings window**: opacity with live preview, hotkey, league, which
      categories the picker offers, the refresh interval
- [ ] **Phase 5**: performance measurement against Exiled Exchange 2
- [ ] Click-through (`WS_EX_TRANSPARENT`) — deliberately not wanted: the panel
      has check boxes and text fields

**What works today.** The tool sits in the tray and shows no window. Press the
hotkey over an item: a panel opens at the spot you last left it with every mod
line, its value band and a live result count. Tick or untick a line, edit the
minimum or maximum, press a ratio button; the count follows, debounced, through
the rate limit governor. The tray menu also opens the settings window and the
category window. `search` on the command line does the same thing and prints the
price summary.

**Where things are.** The log is the first thing to look at when something does
not appear; it names its own path on the first line. See
[Files and the log](#files-and-the-log).

**What has been measured, and where.** Every number in `docs/` comes from a
request that was actually sent. The two that constrain the query model:

- a request without a base type returns `total: 0`, so `type` is always sent;
- a stat with two numbers (`Adds X to Y Damage`) is filtered on the midpoint,
  measured on ten live listings.

Both are recorded with the request that produced them in
`docs/api-verification.md`.

## Query model and UI contract

`docs/ui-spec.md` is the contract for Phase 3 (query builder) and Phase 4
(overlay). Its implementation is `src/query.rs`: include flags, default value
bands, ratio buttons, two-value lines, pseudo rows and reset all live there, so
the overlay is a view over tested data rather than a place where a range is
decided. Measured on the corpus (`tests/query_corpus.rs`): 62 mod lines become
**58 filter rows**, 4 lines are reported as not filterable (constant mods with
no number), and all 58 bands are ascending. The same nine items also produce
**24 pseudo rows** (total resistance, total life, total attributes).

`docs/ui-spec.md` ends with a section listing what was measured and what was
not. The ratio buttons, the debounce timing and the reason `--all-rows` returns
nothing are all unmeasured; the document says so rather than implying
otherwise.

---

# Development

Everything below is for building from source. Users do not need any of it.

## Building on Windows

Two dependencies, both installed once:

1. **Rust**: `winget install Rustlang.Rustup`, then reopen the terminal.
2. **Visual Studio Build Tools** with the **Desktop development with C++**
   workload. Rustup installs the compiler but not the linker:

   ```
   winget install Microsoft.VisualStudio.2022.BuildTools
   ```

   The installer that opens must be given the "Desktop development with C++"
   workload by hand. The command alone does not select it, and without it the
   build fails with `linker link.exe not found`.

Check the setup, then build:

```powershell
rustup default stable-msvc
where.exe link
git clone https://github.com/Zedit42/poe2-pricecheck
cd poe2-pricecheck
cargo build --release
```

The result is `target\release\poe2-pricecheck.exe`. It is built with
`+crt-static` (see `.cargo/config.toml`), so it needs no Visual C++
redistributable: the only dependencies left are Windows system DLLs.

## Development subcommands

Double-clicking the executable starts the application. From a terminal the same
file also accepts commands, which attach to the console they were started from:

```
poe2-pricecheck data --status     cache status
poe2-pricecheck data --refresh    download and cache the three data files
poe2-pricecheck data --check      parse and validate the cache
poe2-pricecheck parse <file>      parse clipboard text and show every mod line
poe2-pricecheck query <file>      show the filter rows for a parsed item
poe2-pricecheck capture           capture mode: hotkey, copy, parse, print
poe2-pricecheck capture --once    one capture, no hotkey
poe2-pricecheck search <file>     search the trade API and print prices
poe2-pricecheck search --all-rows tick every mod row before searching
```

`search` uses the same defaults as the overlay will: mod rows off, pseudo rows
on. Ticking every row (`--all-rows`) ANDs all the bands together and usually
returns nothing, which is why it is not the default.

## Tests

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The clipboard corpus lives in `tests/corpus/clipboard/`: real Ctrl+Alt+C output
from the game, one file per item. `tests/clipboard_corpus.rs` checks that every
mod line in it resolves to a stat id, and `tests/query_corpus.rs` checks that
every one of them becomes a valid filter row.

## Releases

`.github/workflows/release.yml` publishes the executable two ways:

- pushing a tag such as `v0.1.0` creates that release;
- every push to `main` refreshes the rolling `latest` prerelease.

The `.exe` is attached directly, not zipped, and downloading it needs no GitHub
account.

## The dead-public gate

`scripts/dead_public.py` lists public items that nothing outside their own tests
uses. It exists because `leagues::current` was written, unit tested and unwired
for two rounds: every trade request went to `Standard` and the challenge league
was ignored, while the module's eight tests passed. A module test calls the
function it tests — that is what a test is — so it cannot see this.

```
$ scripts/dead_public.py --selftest     # prove the matcher can see a dead item
$ scripts/dead_public.py                # report; fails on anything new
$ scripts/dead_public.py --write        # rewrite the baseline
```

The baseline is `scripts/dead_public.baseline`, sorted into kept-on-purpose and
known-dead, each with a reason. CI runs the self-test first, then the scan, in
both the build and the release job: a published binary is what a user downloads,
so the gate runs where the publishing decision is made.
