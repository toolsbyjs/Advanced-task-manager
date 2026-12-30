# Feature reference

Every page in Advanced TaskManager, what it does, and whether it needs the Admin view.
🛡 = needs the Admin view · ◐ = works in the Standard view, more in the Admin view · — = works fully in the Standard view.

Open any page from the sidebar, with **Ctrl+K** (type its name) or at start-up with `--page <name>`.

## Overview

| Page | `--page` | What it does | Admin |
|---|---|---|---|
| System overview | `dashboard` | Status metric cards for CPU, memory, disk, network and GPU; health gauge with the weakest factors; bottlenecks; recent notable events; linked 2-minute charts with event markers (click a moment to open it in Performance); clickable top processes; system summary and drives. Sections can be hidden (⚙ Customize) and reordered by drag and drop (☰ Arrange). | — |
| My dashboards | `custom` | Build any number of dashboards from 15 widgets in 1–4 columns; reorder widgets by drag and drop. | — |

## Monitor

| Page | `--page` | What it does | Admin |
|---|---|---|---|
| Process explorer | `processes` | Flat or tree grid; search; quick filters (user session, services, elevated, suspended, active now); 44 columns (17 in Standard view); 7 column groups; column ordering; hold order; heat colours; actions (end, end tree, priority, efficiency mode, suspend/resume, affinity, dump, location, properties, copy); a resizable inspector on the right (or below) with live CPU/memory/disk mini-charts and tabs General, Performance, Network, History, and in Admin view Threads, Modules, Memory map, Handles, Security. | ◐ |
| Performance Observatory | `performance` | Large charts sharing one 1 min – 1 h window with synced crosshairs, timeline event markers, drag-to-zoom and comparison with the previous period. CPU (per-core heatmap and graphs, kernel/DPC/interrupt time, clocks, context switches, system calls, run queue), memory composition, pressure and pools, each physical disk (active time, throughput, IOPS, latency, queue), each network adapter, GPU engines and memory. | — |
| Process history | `history` | Every start and exit seen, with lifetime, peak CPU and peak memory. | — |
| Network monitor | `netmonitor` | Per process and per connection: direction (inbound/outbound), receive and send speed, totals, latency, resent segments, host name, service and state; details window with graph; totals per remote host; DNS lookups per process; graph for all or one process; listening ports with the Windows Firewall decision and rule; log of opened, closed and failed connections with reasons; services inside svchost; filters, sorting, pause, copy as a table. | ◐ (traffic, latency, DNS, failures) |
| Network connections | `connections` | Every TCP/UDP endpoint with process, addresses and state; new/closed highlighting; filters; pause; close a TCP connection (Admin), inspect, end, copy. | ◐ (close) |
| Windows | `windows` | Every top-level window: process, state incl. *not responding*, size, class; bring to front, minimize, maximize, restore, close, end owner; pick a window by switching to it. | — |
| System information | `sysinfo` | Computer, Windows, firmware/board, processor, memory modules, graphics, disks, monitors, sound. | — |

## Manage

| Page | `--page` | What it does | Admin |
|---|---|---|---|
| Disk space analyzer | `diskspace` | Scan a drive or folder; folder tree with % of parent; largest files with wildcard/include/exclude filters; file types; duplicates; zoomable treemap; CSV export; open, copy path, command prompt, Recycle Bin. Fast NTFS file-table scan in Admin view. | ◐ |
| Services | `services` | All services; start, stop, restart, start type, dependencies. | ◐ (control) |
| Startup apps | `startup` | Run keys, startup folders, logon tasks, auto-start services; enable/disable. | ◐ (all users) |
| Scheduled tasks | `tasks` | All tasks with triggers, actions, account, last/next run; run, end, enable, disable. | ◐ (enable/disable) |
| Drivers | `drivers` | Driver services, signed device drivers (unsigned highlighted), loaded kernel modules. | ◐ (addresses) |
| Devices | `devices` | Every device with class, maker, driver and problem description. | — |
| Power | `power` | Power plans, active plan settings, battery, sleep states, battery report. | — |
| Network adapters | `adapters` | Live traffic, drivers, addresses, DNS, gateways, profiles; enable/disable. | ◐ (control) |
| Windows settings | `winconfig` | Security (UAC, Secure Boot, Defender, VBS, firewall, BitLocker), behaviour, page files, updates, features, environment. | ◐ |
| Snapshots & changes | `snapshots` | Save configuration snapshots and compare any two. | — |

## Clean up

| Page | `--page` | What it does | Admin |
|---|---|---|---|
| Uninstaller | `uninstaller` | All programs (filters: new this week, updates, system components; sizes; export). Uninstall and quick (silent) uninstall that wait for every uninstaller helper and confirm the program is gone (otherwise: try again, as administrator, or forced removal); forced removal; remove from list only. Leftover wizard (Safe / Moderate / Advanced) over registry, folders, app data, shortcuts and services, with registry backup and Recycle Bin. Forced scan by name. Uninstall history. Optional restore point. | ◐ |
| Project cleaner | `projects` | Like kondo: find software projects (Rust, Node.js, Python, .NET, Unity, Unreal, Godot, Maven, Gradle, CMake, Flutter, …) and clean their build output and dependency folders; filters by type, age and size; Recycle Bin or permanent. | — |
| Windows apps | `storeapps` | Store and built-in apps; uninstall (all users in Admin view). | ◐ |
| Browser extensions | `extensions` | Extensions in Chrome, Edge, Brave, Vivaldi, Opera and Firefox per profile; show files; remove. | — |
| Junk files cleaner | `junk` | Temp files, thumbnail cache, error reports, crash dumps, shader and browser caches, Recycle Bin; Windows temp, update downloads, delivery cache and setup logs in Admin view. | ◐ |
| Privacy cleaner | `privacy` | Recent files, jump lists, Run history, Explorer typed paths and searches, clipboard, DNS cache. | — |
| Secure delete | `shred` | Overwrite (1/3/7 passes), rename and delete files or folders. | — |
| Backups & restore | `backups` | Restore registry backups made by the Uninstaller; list and create Windows restore points; open System Restore. | ◐ (restore points) |
| Windows tools | `tools` | One-click launcher for 23 built-in Windows tools. | — |

## Deep

| Page | `--page` | What it does | Admin |
|---|---|---|---|
| Process inspector | `inspector` | Full-screen process details with a picker. | 🛡 |
| Kernel objects | `handles` | Object types with object/handle counts; processes holding most handles. | 🛡 |
| Live system events | `etw` | Real-time ETW trace: processes, threads, DLL loads, network, DNS, file create/delete, power, PowerShell. | 🛡 |
| Event Viewer | `events` | Errors and warnings from any Windows log for 1 h – 30 days. | ◐ (Security log) |
| Event timeline | `timeline` | Starts, exits, spikes, alerts, automation, snapshots and Windows errors: category chips with counts, event lanes over time, telemetry with the same events as markers; click an event to open its process or that moment in Performance. | — |
| Recording | `recording` | Record all counters to CSV for a set time or until stopped. | — |
| Historical graphs | `graphs` | Up to 1 hour of history, or a saved recording. | — |
| Hardware sensors | `sensors` | Thermal zones, clocks, fans, battery, NVIDIA GPU (when its tools are installed). | ◐ |
| File & DLL finder | `filelocks` | Which programs or services use a file or folder (drop it on the window); which processes loaded a DLL. | ◐ (all processes) |
| Crashes & reliability | `crashes` | Blue screens, unexpected restarts/shutdowns, app crashes and hangs (7–90 days), most-crashing apps, stability index, crash dump files. | ◐ (dump files) |
| Disk health | `diskhealth` | Drive health, wear, temperature, hours, errors, SMART prediction, TRIM. | ◐ |

## Insights

| Page | `--page` | What it does | Admin |
|---|---|---|---|
| Health intelligence | `health` | 0–100 score gauge, clickable breakdown with weights and an evidence chart per factor, score history recomputed from recorded data, anomalies with related events, prioritized recommendations with evidence, HTML report. | — |
| Bottlenecks | `bottlenecks` | CPU, run queue, driver time, memory, commit, paging, disks, free space, network, GPU, heat, throttling. | — |
| Process behaviour | `behaviour` | Labels: CPU-bound, bursty, disk-heavy, growing memory/handles/threads, GPU, network-chatty, idle… | — |
| Leak candidates | `leaks` | Steady growth of memory, handles or threads. | — |
| Startup analysis | `startupanalysis` | Startup entries ranked by estimated impact; recent boot times. | ◐ (boot times) |
| Correlated events | `correlations` | Spikes matched with what happened within ±5 s. | — |
| Change impact | `changeimpact` | Differences between two snapshots and load change. | — |

## Automate

| Page | `--page` | What it does | Admin |
|---|---|---|---|
| Rules | `rules` | Metric + threshold + duration → alert, end, suspend, priority, efficiency, script, recording, profile. | ◐ (other users' processes) |
| Alerts | `alerts` | Everything rules raised; acknowledge; filter. | — |
| Profiles | `profiles` | System profiles (power plan, priorities, sampling) and per-process profiles applied at every start. | ◐ |
| Scheduled monitoring | `schedules` | Every N minutes or daily: record, snapshot, health report. | — |
| Scripts | `scripts` | PowerShell/cmd library with output; JSON export of live data. | — |
| Settings | `settings` | Appearance (themes incl. Aurora, Aurora Light and High contrast; accent; typeface; glass panels; zoom; text size; density; graphs and event markers), layout & navigation, process table (inspector position and width), monitoring, shortcuts, your data. | — |

## Command line

Besides the start options below, `atm <command>` runs any of 34 commands without opening the window (processes, performance, network, windows, services, events, crashes, health, locks, DLLs, memory, programs, uninstall, projects, junk, disk) — see [CLI.md](CLI.md).

| Option | Effect |
|---|---|
| `--page <name>` | Open a page (names above) |
| `--scan <drive or folder>` | Open the Disk space analyzer and scan straight away |
| `--theme <name>` | Aurora, Aurora Light, High contrast, Midnight, Graphite, Ocean, Forest or Light for this run (`aurora-light` style also works) |
| `--compact` | Icons-only sidebar |
| `--screenshot <file.png>` | Draw, save a picture of the window, exit (automated checks) |
| `--wait <seconds>` | With `--screenshot`: wait longer before the picture |
| `--view admin`, `--pid <n>`, `--tab <name>` | Developer previews (see the developer guide) |
| `--leftovers-test <name> <file>` | List what a leftover scan would find for a program; deletes nothing |
| `--uninstall-runner-test "<command>" <file> [program]` | Run a command through the uninstall runner and report what it waited for and whether the (optional) program is still installed; nothing is removed |

## Not included (and why)

| Feature seen in other tools | Reason |
|---|---|
| Tracing new installations as they happen | Needs a kernel filter driver; this app installs no drivers |
| Online database of uninstall logs | Belongs to another vendor's service |
| "Hunter mode" (target a program by its window/icon) | Not planned |
| Wiping free space on a whole drive | Fills the drive temporarily; use `cipher /w:` or BitLocker instead |
| Fan speeds and voltages on most PCs | Windows exposes no standard reading without vendor drivers |
| Bandwidth per process in the process table | Needs a running trace; see the Network monitor page |
