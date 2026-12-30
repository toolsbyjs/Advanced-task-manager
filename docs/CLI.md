# Command line reference

Advanced TaskManager can be used entirely from a terminal or a script — handy for administrators, remote sessions and automation. Every command uses the same engine as the app.

## The programs

| File | What it is |
|---|---|
| `atm.exe` | The app. Double-click it (or run `atm.exe` with no command) to open the window. `atm.exe <command>` also runs commands; this works when its output is piped or captured, and in `.bat`/`.cmd` scripts. |
| `atm.com` / `atmc.exe` | The console companion (the same program under two names). In an interactive terminal it waits for the command, prints, and sets the exit code. Because Windows prefers `.com` over `.exe`, typing **`atm <command>`** in a folder that holds both (or with that folder on `PATH`) runs it, while double-clicking `atm.exe` still opens the window. `atm` alone opens the app. |

The release zip contains all three. If you build from source, copy `target\release\atmc.exe` to `atm.com` next to `atm.exe`.

```powershell
# put the folder on PATH for this session
$env:PATH = "C:\Tools\atm;$env:PATH"
atm help
```

## Global options and exit codes

| | |
|---|---|
| `--json` | Machine-readable output for any command (errors become `{"error": …, "exit_code": …}`) |
| `atm help <command>` | The options of one command |
| Exit code 0 | Done |
| Exit code 1 | Failed (e.g. access denied, an action Windows refused) |
| Exit code 2 | Wrong usage (unknown command or option, ambiguous name, missing `--yes`) |
| Exit code 3 | Nothing matched (no such process, program, window or DLL) |

Commands that change something (`kill`, `uninstall`, `projects --clean`, `junk --clean`, `service`, `memory`) act only on what you name; the destructive clean-up commands need `--yes`. Run the terminal **as administrator** for other users' processes, services, Windows caches, closing connections and the memory lists.

While a command measures (stats, ps, health…), sampling is **passive**: your rules, profiles and schedules from the app are not run and no settings are written.

## Commands

### Monitoring
| Command | What it does |
|---|---|
| `atm stats` | CPU, memory, commit, each disk (active, throughput, IOPS, latency), drives, network adapters, GPU, temperature, counts, uptime |
| `atm ps [--sort cpu\|mem\|io\|name\|pid] [--top N] [--filter TEXT]` | Processes with CPU %, private memory, working set, disk rate, threads, handles, user (`--top 0` = all) |
| `atm top [--interval SECS] [--count N] [--sort …]` | Refreshing view of the busiest processes; with `--json` one JSON line per refresh |
| `atm info <pid\|name>` | Path, command line, user, parent, start time, CPU time, memory, priority, efficiency mode, integrity |
| `atm health` | Health score, its seven factors and the recommendations |
| `atm bottlenecks` | What is limiting the system right now |
| `atm report [--out FILE.html] [--open]` | Save the HTML health report |
| `atm sysinfo` | Computer, Windows, processor, memory modules, graphics, disks |

### Processes
| Command | What it does |
|---|---|
| `atm kill <pid\|name> [--tree] [--all]` | End a process; `--tree` also ends the processes it started; a name matching several processes needs `--all` |
| `atm suspend <pid\|name> [--all]` / `atm resume …` | Pause / continue |
| `atm priority <pid\|name> <idle\|below\|normal\|above\|high\|realtime> [--all]` | Change priority |
| `atm efficiency <pid\|name> <on\|off> [--all]` | Efficiency mode |
| `atm dump <pid> [--full] [--out FILE]` | Write a minidump (or a full dump) |

### Network, windows, files
| Command | What it does |
|---|---|
| `atm net [--listening] [--established] [--pid N] [--filter TEXT]` | Connections with their processes |
| `atm net-traffic [--interval SECS] [--pid N] [--filter TEXT]` | Measure for some seconds (default 5) what each process receives and sends, per connection, with direction, latency, host name and resent segments, plus failed connections and name lookups (administrator) |
| `atm net-close <local> <remote>` | Close an IPv4 TCP connection (addresses exactly as `atm net` prints them; administrator) |
| `atm windows [--all] [--hung]` | Open windows; `--hung` lists only those not responding (exit 3 if none) |
| `atm window <handle> <front\|min\|max\|restore\|close>` | Act on a window |
| `atm locks <file-or-folder>` | Which programs and services have it open |
| `atm find-dll <text>` | Which processes loaded a matching DLL |

### System
| Command | What it does |
|---|---|
| `atm services [--filter TEXT] [--running]` | Services |
| `atm service <name> <start\|stop\|restart>` | Control a service (administrator) |
| `atm startup` | Programs that start with Windows |
| `atm events [--log System] [--hours 24] [--level critical,error,warning,info] [--max 100]` | Event log entries |
| `atm crashes [--days 30]` | Blue screens, unexpected restarts/shutdowns, app crashes and hangs |
| `atm memory <trim\|flush\|standby>` | Trim working sets / flush the modified list / clear the standby cache (last two: administrator) |

### Clean-up
| Command | What it does |
|---|---|
| `atm programs [--filter TEXT]` | Installed programs |
| `atm uninstall <name> [--quiet] --yes` | Run the program's uninstaller (silently with `--quiet` when it supports it) and wait until it is really gone |
| `atm projects <folder>… [--older DAYS] [--min-mb N] [--clean [--permanent] --yes]` | Find software projects and their build/dependency folders; `--clean --yes` moves them to the Recycle Bin (`--permanent` deletes) |
| `atm junk [--older DAYS] [--clean --yes]` | Temporary and cache files (Windows caches too when run as administrator) |
| `atm disk <drive-or-folder> [--top N]` | Largest folders and files (fast file-table scan as administrator) |

## Examples

```powershell
atm ps --sort mem --top 10
atm kill chrome --all --tree
atm net --listening --json | ConvertFrom-Json | Where-Object { $_.local -like '*:3389' }
atm windows --hung; if ($LASTEXITCODE -eq 0) { "Something is hanging" }
atm locks "D:\Shares\Finance\budget.xlsx"
atm projects D:\dev --older 90 --min-mb 100            # dry run
atm projects D:\dev --older 90 --clean --yes           # reclaim
atm health --json > "\\server\reports\$env:COMPUTERNAME-health.json"
atm top --interval 5 --count 12 --json >> perf-log.jsonl
```

Scheduled health check (Task Scheduler, run whether logged on or not):

```cmd
"C:\Tools\atm\atm.com" report --out "C:\Reports\health-%COMPUTERNAME%.html"
```
