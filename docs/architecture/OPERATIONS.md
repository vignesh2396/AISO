# Operations: Install, Lifecycle, Recovery

## Current state

AISO runs in the foreground as a normal user process. Nothing is installed as
a Windows service, scheduled task or startup entry, and no driver is used.
That is deliberate: automatic persistence requires explicit user action.

## Install (from source)

```powershell
git clone <repo>
cd <repo>
cargo build --release -p aiso
# optional desktop UI
cd apps/desktop
npm install
npm run tauri dev
```

## Installer packaging (produced, not yet verified)

The desktop app is a Tauri 2 bundle. `npm run tauri build` produces a per-user
NSIS installer (no elevation):

```
apps/desktop/src-tauri/target/release/bundle/nsis/AISO_0.1.0_x64-setup.exe
```

It installs the dashboard under `%LOCALAPPDATA%` with a Start Menu entry and an
uninstaller. The CLI (`cargo build --release -p aiso`) is a separate developer
tool and is not part of the installer.

A release installer must additionally:

- be code-signed (not configured yet),
- be verified by a clean install/uninstall on a Windows 11 VM,
- never enable a service or startup task silently,
- keep user data in `%LOCALAPPDATA%\AISO` so upgrades and uninstalls do not
  touch it (uninstall leaves data; `delete-data --yes` removes it).

**Status: installer produced; signing and clean-machine verification pending.**

## Uninstall

```powershell
# 1. stop any running instance (foreground process)
# 2. remove the program files (or run the future uninstaller)
# 3. remove local data explicitly:
cargo run -p aiso -- delete-data --yes
# or delete %LOCALAPPDATA%\AISO (database, logs)
```

Uninstalling the program never silently deletes the user's telemetry history;
data removal is an explicit step (`delete-data` or deleting the folder).

## Service lifecycle (future, opt-in)

A background service is a later, separately authorized deliverable. If added:

- installation and start must be an explicit user action with consent UI,
- it runs as the logged-in user (no LocalSystem),
- start / stop / restart are standard Windows service controls,
- uninstall stops and removes it,
- no kernel driver, ever.

The foreground `watch` command is the only long-running mode today.

## Database migration

- Versioned migrations in `database/migrations`, applied in order at startup.
- `schema_migrations` records applied versions; migrations are append-only.
- Upgrading an existing database is covered by a test that starts from
  migration 1 and reaches the current schema.
- Back up `%LOCALAPPDATA%\AISO\aiso.db` before manual intervention.

## Crash recovery

- SQLite WAL mode: committed data survives; uncommitted transactions are
  rolled back on reopen (tested).
- `PRAGMA integrity_check` is exposed by the store.
- If the database is corrupt: move it aside (`aiso.db` -> `aiso.db.broken`),
  AISO recreates an empty one and the old file remains for inspection.

## Configuration recovery

- `--config <file>` loads TOML; unknown keys are rejected on purpose.
- A missing file uses defaults silently.
- A corrupt file falls back to defaults with a warning and is **left
  untouched** so the user can fix it (tested).

## Logs

Structured logs go to stderr. Log-to-file with rotation is planned; nothing
writes logs into the repository.
