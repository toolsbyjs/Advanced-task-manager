# Changelog

All notable changes to Advanced TaskManager are listed here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added — Network monitor
- New **Network monitor** page (Monitor), like the Network tab of Resource Monitor: receive and send speed and totals per process and per connection, inbound or outbound direction, host names, resent segments, listening ports, and a log of opened, closed and failed connections. Traffic and host names need administrator rights.
- Per connection: latency, why it failed or ended, adapter, and a details window with a graph. Also totals per remote host, DNS lookups per process, the services inside `svchost.exe`, and the Windows Firewall decision for each listening port with its rule.
- `atm net-traffic` measures the same from the command line, with `--json` for scripts.
- **Watch traffic** button in a process's Network tab.

### Changed
- The program is now **`atm.exe`** (was `advanced_taskmanager.exe`). The engine is a library (`atm_core`) shared by the app and the new console companion.

### Added — command line for administrators
- `atm <command>` runs 33 commands without opening the window: `stats`, `ps`, `top`, `info`, `kill` (`--tree`, `--all`), `suspend`, `resume`, `priority`, `efficiency`, `dump`, `net`, `net-close`, `windows`, `window`, `services`, `service`, `startup`, `health`, `bottlenecks`, `report`, `events`, `crashes`, `locks`, `find-dll`, `memory`, `programs`, `uninstall`, `projects`, `junk`, `disk`, `sysinfo`, `version`, `help`.
- Text tables by default, `--json` for scripts; exit codes 0 done, 1 failed, 2 wrong usage, 3 nothing matched; destructive clean-ups need `--yes`.
- Console companion `atmc.exe`, shipped in the release zip also as `atm.com`, so typing `atm …` in any terminal waits and prints properly while double-clicking `atm.exe` opens the app; `atm.exe` itself also runs commands in scripts and pipes.
- Measuring commands sample passively: the app's rules, profiles and schedules don't run and no settings are written.
- Reference: `docs/CLI.md`.

### Added — Project cleaner (inspired by kondo)
- New **Project cleaner** page (Clean up): finds software projects below chosen folders and reclaims the space of their build output and downloaded dependencies. Recognises Rust, Node.js, Python, .NET, Unity, Unreal Engine, Godot, Maven, Gradle, SBT, CMake, Haskell Stack/Cabal, PHP Composer, Dart/Flutter, Elixir, Swift, Zig, Terraform and Jupyter by their marker files.
- Shows each project's type, reclaimable size, the folders that would go (`target`, `node_modules`, `bin`/`obj`, `__pycache__`, `Library`, `.dart_tool`, …) and when the project last changed; filters by type, "not changed for" (1 week – 1 year) and minimum size; live scan progress with Stop.
- Cleans selected folders to the Recycle Bin or permanently. Only folders listed for a detected project type are touched, each is checked again right before removal, links and junctions are never followed, and Python virtual environments and system folders are not searched.
- Developer check `--projects-test <folder> <out.txt>` lists what a scan finds (deletes nothing); a unit test covers scanning and cleaning.

### Added — power-user utilities
- **Network connections** (like TCPView): every TCP/UDP endpoint with its process, local and remote address and state; new connections flash green and closed ones red; filters for protocol, state, text and local-only traffic; pause; right-click to close an IPv4 TCP connection (Admin view), inspect or end the process, or copy.
- **Windows**: every top-level window with its process, state (normal, minimized, maximized, hidden, **not responding**), size and class; a banner names windows that stopped responding; bring to front, minimize, maximize, restore, close, inspect or end the owner; **🎯 Pick a window** selects whatever window you switch to within 3 seconds.
- **File & DLL finder**: *Who is using this file?* lists the programs and services holding a file or folder open (Windows Restart Manager; drop a file onto the window or paste a path), with inspect / end / services actions; *Which processes loaded a DLL?* searches the modules of every process.
- **Crashes & reliability** (like BlueScreenView and Reliability Monitor): blue screens, unexpected restarts and shutdowns, app crashes (with faulting module and exception code) and hangs for 7/30/90 days, the apps that crash most, Windows' daily stability index and the crash dump files.
- **Memory tools** on the Performance memory view (like RAMMap): trim working sets, flush the modified list and clear the standby cache (the last two in the Admin view), each reporting how much memory became available.
- Developer check `--locks-test <file or folder> <out.txt>` lists the processes using a path.

### Added — application icon
- New application icon in the "Graphite + Aurora" style: a glossy graphite tile with a recessed monitor showing a glowing cyan → teal → violet telemetry line over core bars, and a green status light. Small sizes (16–32 px) use a simplified drawing so it stays readable in the taskbar.
- The icon is built into the `.exe` (Explorer, taskbar, Alt+Tab, shortcuts), used as the window icon and shown in the top bar; the website and README use it too.
- `assets/icon.ico` (16–256 px) and `assets/icon-256.png` / `icon-512.png` are generated by `cargo run --example make_icon`; `build.rs` turns the `.ico` into a Windows resource for the linker (no extra tools or crates).

### Changed — "Graphite + Aurora" design
- New design system: `ui/theme.rs` (tokens: graphite surfaces, cyan/teal telemetry, violet intelligence, green/amber/red status), `ui/charts.rs` (chart engine) and `ui/widgets.rs` (components: glass panels, metric cards, ring gauge, segmented control, filter chips, stacked bars, heatmap, stats, empty states).
- New themes **Aurora** (default) and **Aurora Light**; High contrast kept; the older themes stay available. People on the old default look move to Aurora once; other choices are kept.
- **Typeface** setting: *Modern* loads Inter or Geist and JetBrains Mono when installed, otherwise Segoe UI (+ Semibold) and Cascadia Mono / Consolas from Windows — values use the monospaced face. *Classic* keeps the built-in fonts. No font files are bundled.
- **System overview** (was Dashboard): status metric cards, health gauge with weakest factors, bottlenecks, recent notable events, linked live charts with event markers, clickable top processes, and sections you can reorder by drag and drop (**☰ Arrange**).
- **Performance Observatory**: one time window shared by all charts (1 min – 1 h), synchronized crosshairs, timeline event markers, drag-to-zoom drill-down (double-click or *Back to live*), *Compare* with the previous period (dashed), window average/peak/change, per-core **heatmap**, memory composition and **pressure**, disk **IOPS, latency and queue** charts, GPU engines over the window; clicking a process opens it in the explorer.
- **Process explorer**: quick filter chips (user session, services, elevated, suspended, active now), restyled sticky header, column groups, and a resizable **right-side inspector** (or below the list) with live CPU/memory/disk mini-charts and all detail tabs; wide tables scroll inside it.
- **Health intelligence**: ring gauge, clickable breakdown with weights, evidence chart per factor, score history recomputed from recorded data, anomalies (spikes above average + 2σ with related events), and recommendations ordered by priority with their evidence and a link to the right page.
- **Event timeline**: category chips with counts, event lanes over time, CPU/memory telemetry with the same events as markers; clicking an event opens the process or that moment in Performance.
- My dashboards: widgets can be reordered by drag and drop.
- `--theme` accepts names like `aurora-light` or `high-contrast`.

### Added
- Sampler: per-disk operations per second (`Disk Transfers/sec`) and history of disk queue and latency; disk, adapter, GPU-engine and per-core histories now cover one hour.

### Fixed
- **Uninstaller removed only the list entry instead of the program.** Uninstallers that hand over to a helper (Inno Setup, NSIS, setup bundles copy themselves to Temp, start the copy and exit) were treated as finished at once, so the leftover step offered — and deleted — the still-installed program's entry. The app now follows the uninstaller's child and helper processes, waits until all have finished (showing which are still running, with a *Stop waiting* option), and then checks that the program is really gone.
- If the program is still installed afterwards (cancelled, failed or needing administrator rights) nothing is removed; the app explains why (Windows Installer codes such as cancelled, restart needed, another install running) and offers **Try again**, **Try again as administrator** or **Forced removal**.
- Leftover scans after a normal uninstall never tick the entry or install folder of a program that is still registered.

### Changed
- "Forced uninstall" is now called **Forced removal**; "Remove entry only" moved to **More ⏷ → Remove from the list only (does NOT uninstall)** with a warning when the program's files are still present.
- Uninstallers start in their own folder; a cancelled administrator prompt is reported clearly.
- Developer check `--uninstall-runner-test "<command>" <out.txt> [program]` runs a command through the uninstall runner and reports what it waited for (nothing is removed).

## [0.2.0] — 2026-11-19

### Documentation
- New **Feature reference** (`docs/FEATURES.md`): every page, what it does, what needs the Admin view, command-line names, and what's intentionally not included.
- User guide reorganised into 14 numbered chapters, with a new "Your data and safety nets" chapter and an expanded FAQ (uninstaller safety, restoring leftovers, disk scan speed, junk cleaner, browser sync, SSDs).
- Security and privacy policies cover the Disk space analyzer, Uninstaller, cleaners, backups and secure delete; architecture notes describe the clean-up engine; contributing rules for code that removes data.

### Added
- **Clean up** section: Uninstaller (all programs with search, new/updates/system filters, sizes, export; uninstall, quick uninstall, forced uninstall, remove entry; leftover wizard with Safe/Moderate/Advanced scans of registry, folders, app data, shortcuts and services; registry backup before deletion, files to Recycle Bin; shared items unticked; optional restore point; uninstall history), Windows apps (Store packages), Browser extensions (Chromium browsers and Firefox), Junk files cleaner, Privacy cleaner, Secure delete, Backups & restore points, Windows tools launcher.
- `--leftovers-test <name> <file>` dry run that lists what a leftover scan would find.
- **Disk space analyzer** page: scan a drive or folder; folder tree with percent-of-parent bars, size, space on disk, file and folder counts and newest change; largest-files list with name/path/wildcard search, include and exclude patterns and result limits; file-type breakdown; duplicate finder (name + size, optionally date); zoomable squarified treemap with shading, names, free-space block and colour-blind palette; CSV export of files, folders and types; copy path/info, open, show in Explorer, command prompt here, move to Recycle Bin.
- Fast NTFS scanning in the Admin view (reads the Master File Table directly); multi-threaded folder walk otherwise.
- `--scan <path>` start-up option.
- Full documentation set: README, user guide, developer guide, architecture notes, contributing guide, code of conduct, security and privacy policies, third-party notices, MIT licence.
- Project webpage (`docs/website/index.html`) with an illustrated tour of every feature.

## [0.1.0] — 2026-11-19

### Added — monitoring core
- Background sampler reading every process and thread in one native call (`NtQuerySystemInformation`), plus per-CPU times, memory lists, PDH disk/GPU/thermal counters, network interface tables and TCP/UDP endpoints.
- Dashboard, process explorer (flat and tree), 44 columns, search, sorting, column sets, column ordering, "hold order".
- Process actions: end, end tree, suspend/resume, priority, efficiency mode, CPU affinity, dump files, open location, file properties, copy details.
- Detail tabs: general, performance, threads, modules, memory map, handles, network, security token, history.
- Performance pages for CPU (per core), memory composition, disks, network adapters and GPU engines.
- Process history (starts, exits, lifetimes, peaks) and system information.

### Added — system management
- Services (start/stop/restart, start type, dependencies), startup apps (enable/disable like Task Manager), scheduled tasks, drivers (services, signatures, loaded kernel modules), device inventory with problem codes, power plans/settings/battery report, network adapters (live counters, addresses, DNS, gateways, profiles), Windows configuration (security, behaviour, page files, updates, features, environment), configuration snapshots and change tracking.

### Added — deep observability
- Live ETW tracing with field-by-field decoding (process, image loads, network, DNS, file, power, PowerShell).
- Kernel object and system-wide handle overview, Event Viewer, diagnostics timeline, CSV performance recording, historical graphs (up to one hour, or a saved recording), hardware sensors (thermal zones, clocks, battery wear, NVIDIA GPU via `nvidia-smi` when present), SSD/disk health.

### Added — intelligence and automation
- Health score and HTML report, bottleneck detection, behaviour classification, leak candidates, startup impact analysis, spike correlation, recommendations, change impact analysis.
- Rule engine, alerts, system profiles, per-process profiles, scheduled monitoring, script library with environment variables, JSON export, custom dashboards.

### Added — user experience
- Standard and Admin views with UAC relaunch.
- Six themes, accent colours, zoom, text size, density, rounding, graph style, network units.
- Sidebar favorites, collapsible groups, icons-only mode, hideable pages, start-up page.
- Command palette (Ctrl+K), keyboard shortcuts, status bar.

### Changed
- Renamed from "Deep Task Manager" to **Advanced TaskManager**; settings folder moves automatically from `%APPDATA%\DeepTaskManager` to `%APPDATA%\AdvancedTaskManager`.

[Unreleased]: https://github.com/toolsbyjs/Advanced-task-manager/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/toolsbyjs/Advanced-task-manager/releases/tag/v0.2.0
