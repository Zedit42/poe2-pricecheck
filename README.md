# poe2-pricecheck

A lightweight price check tool for Path of Exile 2. It does what Awakened PoE
Trade and Exiled Exchange 2 do, without Electron or Chromium.

Rust + egui. One native window, no WebView, no render loop idling in the
background.

## Status

- [x] **Phase 0** - repository, data cache, rate limit parser, empty window
- [x] **Phase 1 (partial)** - clipboard parser, stat id lookup. Real clipboard
      samples are still pending; details below.
- [ ] Phase 2 - global hotkey, clipboard capture and restore
- [ ] Phase 3 - trade API search/fetch plus rate limit governor
- [ ] Phase 4 - overlay window
- [ ] Phase 5 - performance measurement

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

# Phase 1 status and known uncertainty

**What has been measured** (`tests/corpus_locks.rs`, 7 tests):

**89 unique mod lines** taken from live `trade2/fetch` responses (2026-12-06).
Every one of them normalizes and resolves to the correct stat id in stats.json:
**89/89**.

That measurement proves the following: bracket markup is stripped, numbers
become `#` placeholders, both the signed and unsigned variants are tried, and
`(Local)` templates are prioritized by item class.

**What has not been measured:** the format of the clipboard text itself. No real
Ctrl+Alt+C output exists yet. The block structure and the section headings in
`src/parser.rs` (`"Implicit Modifiers:"` and so on) are **expectations**. When
real samples arrive:

1. they go into `tests/corpus/clipboard/`
2. `src/parser.rs` is corrected against that data
3. a "how many mod lines resolved" test is added per clipboard sample

The one measured number is mod line resolution: **89/89**. Clipboard parsing
success has not been measured.

The parser tests use synthetic text and say so at the top of the module. They
exercise the block logic, not the id correctness.

## Known open items

- **`reduced` inversion is missing.** The game's `"10% reduced X"` text is a
  separate template (`"#% reduced X"`) in stats.json; it is not searched as
  `"-#% increased X"`. Measured: 55 templates contain `reduced`, and none of
  them also contains `increased` in the same template. This transformation is
  remaining Phase 1 work.
- **Option stats.** 3655 entries in stats.json carry a choice in the `id` field
  (`explicit.stat_3891355829|1`). The choice value comes from item data, not
  from the clipboard text.
- **Multiline templates.** 105 templates contain `\n`. The parser preserves the
  line break and looks the whole block up as one unit; pairwise combination (two
  separate lines joined) does not exist yet.
- **Pseudo stats.** Computed stats such as total resistance are not implemented.
- **The clipboard line format.** See the uncertainty note above.

---

# Data sources

| file | endpoint | size (measured) |
|---|---|---|
| stats | `/api/trade2/data/stats` | 855 031 B |
| items | `/api/trade2/data/items` | 186 695 B |
| static | `/api/trade2/data/static` | 184 282 B |

Endpoint verification and measurement record: `docs/api-verification.md`.

## Hard rules

- The User-Agent carries the application name and contact information (the shape
  GGG asks for). `config.example.toml` makes it mandatory; the tool refuses to
  run without it.
- Rate limit headers (`X-Rate-Limit-Ip`, `X-Rate-Limit-Ip-State`) are parsed on
  every response and requests are throttled accordingly.
- No polling. Every request originates from an explicit user action.
- A fetch request accepts **at most 10 hashes**. With 11 hashes the request is
  not partially served, it is rejected outright (HTTP 400). `src/fetch.rs` keeps
  that limit as a constant and splits.
- `config.toml` is listed in `.gitignore`. Only `config.example.toml` enters the
  repository. POESESSID, cookies and tokens are never committed.

---

# Tests

```sh
cargo test
```

- 43 unit tests under `src/`: normalization, index, parser, rate limit, cache,
  config, fetch splitting
- 7 corpus tests in `tests/corpus_locks.rs`: measured trade data

# License

MIT
