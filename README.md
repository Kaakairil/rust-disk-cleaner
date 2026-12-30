# cleaner → Rust disk-cache cleaner (Windows)

A whitelist-only cache cleaner for Windows, written in Rust while working
through [Microsoft's RustTraining](https://github.com/microsoft/RustTraining)
learning path (Python book: ownership/borrowing, enums & match, traits,
modules, error handling, threads, `unsafe`).

Cleans only known-safe cache locations, never app installs, registries or
user data. Default is a **dry run** — it reports what is reclaimable without
deleting anything.

## What it cleans

| Category | Locations |
| --- | --- |
| User caches | `%TEMP%`, CrashDumps, Explorer/thumbnail cache, INetCache |
| Browser caches | Chrome, Edge, Firefox |
| Dev caches | npm, yarn, pnpm, pip, NuGet, cargo, gradle, maven, go, dart |
| System (admin) | Windows Temp, Prefetch, FontCache, Minidump, Windows.old |
| Windows Update | `SoftwareDistribution\Download` (+ stops `wuauserv`/`BITS` so pending downloads stay cleared) |

It also lists **relocate-to-other-drive candidates** (toolchain, app dirs) and
hints (hibernate file, WinSxS) — never auto-deletes those.

## Getting the binary

**Option A — build from source (needs Rust):**
```bash
git clone https://github.com/Kaakairil/rust-disk-cleaner.git
cd rust-disk-cleaner
cargo build --release
# binary: target/release/cleaner.exe
```

**Option B — run with cargo (no manual target path):**
```bash
cargo run --          # dry-run
cargo run -- --clean  # delete
```

## Usage

```
cleaner                dry-run: list reclaimable caches, delete nothing
cleaner --clean        delete whitelisted caches (stops Windows Update/BITS)
cleaner --menu         interactive: ask before hibernate-off + WinSxS, then clean
```

Run `cleaner --clean` or `--menu` **from an elevated (Administrator) terminal**
to also clear system caches and Windows Update downloads.

### What `--menu` asks
- **Hibernate file** (`powercfg /h off`) — reclaims ~3–8 GiB; disables
  hibernate / Fast Startup (re-enable with `powercfg /h on`).
- **WinSxS compact** (`dism /online /cleanup-image /startcomponentcleanup`) —
  frees several GiB, slow (10–40 min), makes older component versions
  permanently uninstallable.

Decline either and it still runs the safe cache clean.

## How it handles locked files
Deletes per-file so one in-use file doesn't abort a directory, then runs a
retry pass after a pause for apps that release handles. Anything still locked
is reported so you can close the app and re-run.

## Notes
- std-only, no external dependencies; one small binary.
- Windows 11 / GNU+MinGW target (see `.cargo/config.toml` which is
  machine-specific and not committed — set your own linker there if needed).
