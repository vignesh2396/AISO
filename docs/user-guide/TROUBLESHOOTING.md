# Troubleshooting

## Build

**`cargo` or `rustc` not found**
The Rust toolchain is not on PATH. Install with rustup and open a new shell, or
call `%USERPROFILE%\.cargo\bin\cargo.exe` directly.

**`link.exe` not found / `LINK : fatal error`**
Install the Visual Studio C++ Build Tools (MSVC workload). Rust on Windows
needs the MSVC linker.

**`autocfg ... output path is not a writable directory`**
The project folder carries a Windows `ReadOnly` attribute (common in folders
copied from a backup or cloud sync). Clear it and rebuild:

```powershell
attrib -r "<project folder>"
Remove-Item target -Recurse -Force
cargo test
```

**`LNK1104: cannot open file ...`**
Usually a transient lock from antivirus or a sync client on the output binary.
Retry the build. If it persists, exclude the project's `target` folder from
real-time scanning.

## Runtime

**No thermal / battery / disk numbers (`n/a`)**
Expected on desktops, VMs and restricted hardware. AISO records a metric as
missing rather than inventing a value. Check `aiso info` for what this machine
reports.

**The database is corrupt**
Move it aside and restart:

```powershell
Move-Item "$env:LOCALAPPDATA\AISO\aiso.db" "$env:LOCALAPPDATA\AISO\aiso.db.broken"
cargo run -p aiso -- sample
```

The old file is kept for inspection.

**A config change did nothing**
Invalid configuration files are ignored with a warning (they are not
overwritten). Run with the file and read stderr:

```powershell
cargo run -p aiso -- report --config .\aiso.toml
```

**`autonomous_safe is disabled in this build`**
By design. Autonomous execution requires separate authorization and
validation; see the safety controller document.

**The dashboard shows a blank window**
Check that WebView2 is installed and that `npm run dev` is running on port
1420, or build the frontend first (`npm run build`).

**PowerShell refuses to run the measurement script**
Run it with an explicit policy for that invocation:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\collect-hardware-report.ps1
```

## Getting more detail

Set `RUST_LOG`:

```powershell
$env:RUST_LOG = "info"
cargo run -p aiso -- watch --duration 10
```
