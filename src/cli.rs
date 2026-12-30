//! Command-line interface: `atm <command> [options]` (or `atmc` / `atm.com` in a terminal).
//! Every command uses the same engine as the app. Text tables by default, `--json` for
//! scripts. Exit codes: 0 done, 1 failed, 2 wrong usage, 3 nothing matched.

use crate::collector::{self, ProcInfo, Shared, State};
use crate::util::{self, fmt_bytes, fmt_num, fmt_rate};
use crate::{cleanup, disk, intel, netinfo, netmon, projects, queries, sys, tools};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const COMMANDS: &[(&str, &str, &str)] = &[
    // (name, usage, what it does)
    ("stats", "stats", "CPU, memory, disks, network, GPU, temperature and uptime right now"),
    ("ps", "ps [--sort cpu|mem|io|name|pid] [--top N] [--filter TEXT]", "Processes with CPU, memory, disk and counts"),
    ("top", "top [--interval SECS] [--count N] [--sort ...]", "Live view of the busiest processes (Ctrl+C to stop)"),
    ("info", "info <pid|name>", "Everything about a process: path, command line, user, start, usage, priority"),
    ("kill", "kill <pid|name> [--tree] [--all]", "End a process (with --tree its child processes too; --all for every name match)"),
    ("suspend", "suspend <pid|name> [--all]", "Pause a process"),
    ("resume", "resume <pid|name> [--all]", "Continue a paused process"),
    ("priority", "priority <pid|name> <idle|below|normal|above|high|realtime> [--all]", "Change a process's priority"),
    ("efficiency", "efficiency <pid|name> <on|off> [--all]", "Turn Efficiency mode on or off"),
    ("dump", "dump <pid> [--full] [--out FILE]", "Write a memory dump of a process"),
    ("net", "net [--listening] [--established] [--pid N] [--filter TEXT]", "TCP/UDP connections and the processes that own them"),
    ("net-traffic", "net-traffic [--interval SECS] [--pid N] [--filter TEXT]", "Measure inbound and outbound traffic per process and connection (administrator)"),
    ("net-close", "net-close <local-address> <remote-address>", "Close an IPv4 TCP connection (administrator)"),
    ("windows", "windows [--all] [--hung]", "Open windows, their processes and whether they respond"),
    ("window", "window <handle> <front|min|max|restore|close>", "Act on a window (handle from `windows`)"),
    ("services", "services [--filter TEXT] [--running]", "Windows services"),
    ("service", "service <name> <start|stop|restart>", "Control a service (administrator)"),
    ("startup", "startup", "Programs that start with Windows"),
    ("health", "health", "Health score, its factors and recommendations"),
    ("bottlenecks", "bottlenecks", "What is limiting the system right now"),
    ("report", "report [--out FILE.html] [--open]", "Save the HTML health report"),
    ("events", "events [--log System] [--hours 24] [--level critical,error,warning] [--max 100]", "Windows event log entries"),
    ("crashes", "crashes [--days 30]", "Blue screens, unexpected restarts, app crashes and hangs"),
    ("locks", "locks <file-or-folder>", "Which programs are using a file or folder"),
    ("find-dll", "find-dll <text>", "Processes that loaded a DLL matching the text"),
    ("memory", "memory <trim|flush|standby>", "Trim working sets / flush modified list / clear standby cache (last two: administrator)"),
    ("programs", "programs [--filter TEXT]", "Installed programs"),
    ("uninstall", "uninstall <name> [--quiet] --yes", "Run a program's uninstaller and wait until it is gone"),
    ("projects", "projects <folder>... [--older DAYS] [--min-mb N] [--clean [--permanent] --yes]", "Find (and clean) build output and dependency folders of software projects"),
    ("junk", "junk [--older DAYS] [--clean --yes]", "Temporary and cache files that can be removed"),
    ("disk", "disk <drive-or-folder> [--top N]", "Largest folders and files"),
    ("sysinfo", "sysinfo", "Computer, Windows, processor, memory, graphics and disks"),
    ("version", "version", "Program version"),
    ("help", "help [command]", "This help"),
];

/// Options that take a value.
const VALUE_OPTS: &[&str] = &["--sort", "--top", "--filter", "--interval", "--count", "--log", "--hours", "--level", "--max", "--days", "--older", "--min-mb", "--out", "--pid"];

/// Whether the first argument is a command-line command (rather than an app start option).
pub fn is_command(a: &str) -> bool {
    let a = a.trim_start_matches('/').to_lowercase();
    matches!(a.as_str(), "-h" | "--help" | "-?" | "?" | "--version" | "-v") || COMMANDS.iter().any(|c| c.0 == a)
}

/// The app is a windowed program; when it runs a command from a terminal, write to that
/// terminal. Output that is already redirected (pipe, file) is left alone.
pub fn attach_parent_console() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_WRITE, OPEN_EXISTING};
        use windows_sys::Win32::System::Console::{AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
        let valid = |h: *mut core::ffi::c_void| !h.is_null() && h as isize != -1;
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        let err = GetStdHandle(STD_ERROR_HANDLE);
        if valid(out) && valid(err) {
            return;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
        let h = CreateFileW(name.as_ptr(), 0x8000_0000 | 0x4000_0000, FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if valid(h) {
            if !valid(out) {
                SetStdHandle(STD_OUTPUT_HANDLE, h);
                // start below the prompt the terminal already printed
                println!();
            }
            if !valid(err) {
                SetStdHandle(STD_ERROR_HANDLE, h);
            }
        }
    }
}

/// Open the app window (from the console companion) and return at once.
pub fn open_app(args: &[String]) -> i32 {
    let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("atm.exe")));
    let Some(exe) = exe.filter(|p| p.is_file()) else {
        eprintln!("atm.exe was not found next to this program.");
        return 1;
    };
    let pass: Vec<&String> = args.iter().filter(|a| !a.eq_ignore_ascii_case("gui") && !a.eq_ignore_ascii_case("open")).collect();
    match std::process::Command::new(exe).args(pass).spawn() {
        Ok(_) => {
            println!("Advanced TaskManager is opening. Run `atm help` for the command line.");
            0
        }
        Err(e) => {
            eprintln!("Could not start the app: {e}");
            1
        }
    }
}

// ---------------------------------------------------------------- arguments and output

struct Args {
    cmd: String,
    pos: Vec<String>,
    opts: HashMap<String, Option<String>>,
}

impl Args {
    fn parse(a: &[String]) -> Result<Args, String> {
        let cmd = a.first().map(|c| c.trim_start_matches('/').to_lowercase()).unwrap_or_default();
        let mut pos = vec![];
        let mut opts = HashMap::new();
        let mut i = 1;
        while i < a.len() {
            let x = &a[i];
            if x.starts_with("--") {
                let (k, inline) = match x.split_once('=') {
                    Some((k, v)) => (k.to_lowercase(), Some(v.to_string())),
                    None => (x.to_lowercase(), None),
                };
                if VALUE_OPTS.contains(&k.as_str()) && inline.is_none() {
                    let v = a.get(i + 1).cloned().ok_or_else(|| format!("{k} needs a value"))?;
                    opts.insert(k, Some(v));
                    i += 2;
                    continue;
                }
                opts.insert(k, inline);
            } else {
                pos.push(x.clone());
            }
            i += 1;
        }
        Ok(Args { cmd, pos, opts })
    }
    fn flag(&self, k: &str) -> bool {
        self.opts.contains_key(k)
    }
    fn val(&self, k: &str) -> Option<&str> {
        self.opts.get(k).and_then(|v| v.as_deref())
    }
    fn num(&self, k: &str, default: u64) -> Result<u64, String> {
        match self.val(k) {
            Some(v) => v.parse().map_err(|_| format!("{k} expects a number, not '{v}'")),
            None => Ok(default),
        }
    }
    fn json(&self) -> bool {
        self.flag("--json")
    }
}

/// Command failure with its exit code.
struct Fail(i32, String);

impl From<String> for Fail {
    fn from(s: String) -> Self {
        Fail(1, s)
    }
}

fn usage(s: impl Into<String>) -> Fail {
    Fail(2, s.into())
}

/// Print rows as aligned columns.
fn table(headers: &[&str], rows: &[Vec<String>]) {
    let mut w: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for r in rows {
        for (i, c) in r.iter().enumerate() {
            if i < w.len() {
                w[i] = w[i].max(c.chars().count().min(70));
            }
        }
    }
    let line = |cells: Vec<String>| {
        let n = cells.len();
        let mut s = String::new();
        for (i, c) in cells.into_iter().enumerate() {
            let c: String = if c.chars().count() > 70 && i + 1 < n { c.chars().take(69).collect::<String>() + "…" } else { c };
            if i + 1 == n {
                s.push_str(&c);
            } else {
                s.push_str(&format!("{c:<width$}  ", width = w[i]));
            }
        }
        s.trim_end().to_string()
    };
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", line(headers.iter().map(|h| h.to_string()).collect()));
    let _ = writeln!(out, "{}", line(w.iter().map(|n| "-".repeat(*n)).collect()));
    for r in rows {
        let _ = writeln!(out, "{}", line(r.clone()));
    }
}

fn print_json(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn kv(rows: &[(&str, String)]) {
    let w = rows.iter().map(|r| r.0.len()).max().unwrap_or(0);
    for (k, v) in rows {
        println!("{k:<w$}  {v}");
    }
}

// ---------------------------------------------------------------- sampling

/// Start the sampler passively and wait for `n` samples (CPU and rates need at least two).
fn sample(n: u64) -> Shared {
    collector::PASSIVE.store(true, Ordering::SeqCst);
    let elevated = sys::is_elevated();
    if elevated {
        sys::enable_debug_privilege();
    }
    let shared = collector::start(egui::Context::default(), elevated);
    let t0 = Instant::now();
    while shared.lock().unwrap().samples < n && t0.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(50));
    }
    shared
}

/// Ctrl+C skips destructors, and a trace session would keep running without its owner.
fn end_trace_on_ctrl_c() {
    unsafe extern "system" fn handler(_: u32) -> i32 {
        netmon::stop_own_session();
        0 // then the default handling: exit
    }
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(handler), 1);
    }
}

/// Processes matching a PID or a name (with or without .exe, any case).
fn find_procs<'a>(s: &'a State, target: &str) -> Vec<&'a ProcInfo> {
    if let Ok(pid) = target.parse::<u32>() {
        return s.procs.get(&pid).into_iter().collect();
    }
    let t = target.to_lowercase();
    let t2 = if t.ends_with(".exe") { t.clone() } else { format!("{t}.exe") };
    let mut v: Vec<&ProcInfo> = s.procs.values().filter(|p| p.pid > 4 && (p.name.to_lowercase() == t || p.name.to_lowercase() == t2)).collect();
    v.sort_by_key(|p| p.pid);
    v
}

/// One or (with --all) all matching processes, as (pid, name).
fn targets(s: &State, a: &Args) -> Result<Vec<(u32, String)>, Fail> {
    let t = a.pos.first().ok_or_else(|| usage("Give a PID or process name"))?;
    let found = find_procs(s, t);
    if found.is_empty() {
        return Err(Fail(3, format!("No process matches '{t}'")));
    }
    if found.len() > 1 && !a.flag("--all") {
        let list = found.iter().map(|p| format!("{} ({})", p.name, p.pid)).collect::<Vec<_>>().join(", ");
        return Err(usage(format!("'{t}' matches {} processes: {list}. Use a PID, or add --all.", found.len())));
    }
    Ok(found.iter().map(|p| (p.pid, p.name.clone())).collect())
}

fn proc_json(p: &ProcInfo) -> Value {
    json!({
        "pid": p.pid, "ppid": p.ppid, "name": p.name, "cpu": (p.cpu * 10.0).round() / 10.0,
        "private_bytes": p.private_bytes, "working_set": p.ws, "io_bytes_per_sec": (p.io_read_rate + p.io_write_rate) as u64,
        "gpu": p.gpu, "threads": p.threads, "handles": p.handles, "connections": p.connections,
        "session": p.session, "suspended": p.suspended, "user": p.st.user, "path": p.st.path,
        "started": util::filetime_to_unix(p.create_time),
    })
}

fn sorted_procs<'a>(s: &'a State, a: &Args) -> Result<Vec<&'a ProcInfo>, Fail> {
    let f = a.val("--filter").unwrap_or("").to_lowercase();
    let mut v: Vec<&ProcInfo> = s
        .procs
        .values()
        .filter(|p| p.pid != 0)
        .filter(|p| f.is_empty() || p.name.to_lowercase().contains(&f) || p.st.path.to_lowercase().contains(&f) || p.pid.to_string() == f || p.st.user.to_lowercase().contains(&f))
        .collect();
    match a.val("--sort").unwrap_or("cpu") {
        "cpu" => v.sort_by(|x, y| y.cpu.total_cmp(&x.cpu)),
        "mem" | "memory" => v.sort_by(|x, y| y.private_bytes.cmp(&x.private_bytes)),
        "io" | "disk" => v.sort_by(|x, y| (y.io_read_rate + y.io_write_rate).total_cmp(&(x.io_read_rate + x.io_write_rate))),
        "name" => v.sort_by(|x, y| x.name.to_lowercase().cmp(&y.name.to_lowercase())),
        "pid" => v.sort_by_key(|p| p.pid),
        o => return Err(usage(format!("--sort must be cpu, mem, io, name or pid (not '{o}')"))),
    }
    let top = a.num("--top", 25)? as usize;
    if top > 0 {
        v.truncate(top);
    }
    Ok(v)
}

fn print_procs(v: &[&ProcInfo]) {
    let rows: Vec<Vec<String>> = v
        .iter()
        .map(|p| {
            vec![
                p.pid.to_string(),
                p.name.clone(),
                format!("{:.1}", p.cpu),
                fmt_bytes(p.private_bytes as f64),
                fmt_bytes(p.ws as f64),
                fmt_rate((p.io_read_rate + p.io_write_rate) as f64),
                p.threads.to_string(),
                p.handles.to_string(),
                p.st.user.rsplit('\\').next().unwrap_or("").to_string(),
            ]
        })
        .collect();
    table(&["PID", "NAME", "CPU%", "MEMORY", "WORKING SET", "DISK", "THREADS", "HANDLES", "USER"], &rows);
}

fn stats_json(s: &State) -> Value {
    json!({
        "cpu": { "percent": s.cpu_total, "kernel_percent": s.cpu_kernel, "name": s.cpu_name, "logical_processors": s.ncpu, "queue": s.sys.proc_queue },
        "memory": { "percent": s.mem_used_pct(), "total": s.mem.st.total, "available": s.mem.st.avail, "committed": s.mem.st.commit_total, "commit_limit": s.mem.st.commit_limit, "compressed": s.mem.compressed, "standby": s.mem.standby, "hard_pages_per_sec": s.mem.pages_sec },
        "disks": s.disks.iter().map(|d| json!({"name": d.name, "active_percent": d.active, "read_bps": d.read, "write_bps": d.write, "iops": d.iops, "latency_ms": d.resp_ms, "queue": d.queue})).collect::<Vec<_>>(),
        "volumes": s.volumes.iter().map(|v| json!({"root": v.root, "label": v.label, "fs": v.fs, "kind": v.kind, "total": v.total, "free": v.free})).collect::<Vec<_>>(),
        "network": s.nets.iter().filter(|n| n.row.up).map(|n| json!({"name": n.row.alias, "rx_bps": n.rx, "tx_bps": n.tx, "link_bps": n.row.speed})).collect::<Vec<_>>(),
        "gpu": { "percent": s.gpu.total, "dedicated_used": s.gpu.dedicated_used, "shared_used": s.gpu.shared_used },
        "temperature_c": if s.temps.is_empty() { Value::Null } else { json!(s.max_temp()) },
        "processes": s.procs.len(), "threads": s.mem.st.threads, "handles": s.mem.st.handles,
        "uptime_secs": s.sys.uptime,
    })
}

fn print_stats(s: &State) {
    let used = s.mem.st.total.saturating_sub(s.mem.st.avail);
    let mut rows: Vec<(&str, String)> = vec![
        ("CPU", format!("{:.1}% (kernel {:.1}%) · {} · {} logical processors", s.cpu_total, s.cpu_kernel, s.cpu_name, s.ncpu)),
        ("Memory", format!("{:.0}% · {} of {} in use · {} available", s.mem_used_pct(), fmt_bytes(used as f64), fmt_bytes(s.mem.st.total as f64), fmt_bytes(s.mem.st.avail as f64))),
        ("Committed", format!("{} of {}", fmt_bytes(s.mem.st.commit_total as f64), fmt_bytes(s.mem.st.commit_limit as f64))),
    ];
    let disks: Vec<String> = s.disks.iter().map(|d| format!("{} {:.0}% R {} W {} {:.0} IOPS {:.1} ms", d.name, d.active, fmt_rate(d.read as f64), fmt_rate(d.write as f64), d.iops, d.resp_ms)).collect();
    for d in disks.iter() {
        rows.push(("Disk", d.clone()));
    }
    for v in s.volumes.iter().filter(|v| v.total > 0) {
        rows.push(("Drive", format!("{} {} free of {} ({})", v.root, fmt_bytes(v.free as f64), fmt_bytes(v.total as f64), v.fs)));
    }
    for n in s.nets.iter().filter(|n| n.row.up && (n.rx + n.tx > 0.0 || n.row.hardware)) {
        rows.push(("Network", format!("{} ⬇ {} ⬆ {}", n.row.alias, fmt_rate(n.rx as f64), fmt_rate(n.tx as f64))));
    }
    rows.push(("GPU", format!("{:.0}% · {} dedicated in use", s.gpu.total, fmt_bytes(s.gpu.dedicated_used as f64))));
    if !s.temps.is_empty() {
        rows.push(("Temperature", format!("{:.0} °C hottest sensor", s.max_temp())));
    }
    rows.push(("Processes", format!("{} · {} threads · {} handles", s.procs.len(), fmt_num(s.mem.st.threads as u64), fmt_num(s.mem.st.handles as u64))));
    rows.push(("Up time", util::fmt_dur(s.sys.uptime)));
    kv(&rows);
}

fn rows_table(rows: &[Value], keys: &[&str], headers: &[&str]) {
    let data: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            keys.iter()
                .map(|k| match r.get(*k) {
                    Some(Value::String(s)) => s.replace(['\r', '\n'], " "),
                    Some(Value::Null) | None => String::new(),
                    Some(v) => v.to_string(),
                })
                .collect()
        })
        .collect();
    table(headers, &data);
}

// ---------------------------------------------------------------- help

fn help(cmd: Option<&str>) {
    if let Some(c) = cmd.and_then(|c| COMMANDS.iter().find(|x| x.0 == c.to_lowercase())) {
        println!("atm {}\n\n{}\n\nAdd --json for machine-readable output.", c.1, c.2);
        return;
    }
    println!("Advanced TaskManager {} — command line\n", env!("CARGO_PKG_VERSION"));
    println!("Usage: atm <command> [options]      (atm alone, or a double-click, opens the app)\n");
    let w = COMMANDS.iter().map(|c| c.0.len()).max().unwrap_or(0);
    for c in COMMANDS {
        println!("  {:<w$}  {}", c.0, c.2);
    }
    println!("\nOptions for every command: --json (JSON output). `atm help <command>` shows its options.");
    println!("Exit codes: 0 done, 1 failed, 2 wrong usage, 3 nothing matched.");
    println!("Run from an administrator terminal for other users' processes, services and system clean-up.");
    println!("\nExamples:\n  atm ps --sort mem --top 10\n  atm kill notepad --all\n  atm net --listening\n  atm locks \"C:\\Reports\\q3.xlsx\"\n  atm projects D:\\dev --older 90 --clean --yes\n  atm health --json > health.json");
}

// ---------------------------------------------------------------- run

/// Run a command; returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    let a = match Args::parse(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("atm: {e}");
            return 2;
        }
    };
    let r = dispatch(&a);
    let _ = std::io::stdout().flush();
    match r {
        Ok(()) => 0,
        Err(Fail(code, msg)) => {
            if a.json() {
                println!("{}", json!({"error": msg, "exit_code": code}));
            } else {
                eprintln!("atm {}: {msg}", a.cmd);
                if code == 2 {
                    if let Some(c) = COMMANDS.iter().find(|c| c.0 == a.cmd) {
                        eprintln!("usage: atm {}", c.1);
                    }
                }
            }
            code
        }
    }
}

fn done(json: bool, ok: bool, msg: String) -> Result<(), Fail> {
    if json {
        print_json(&json!({"ok": ok, "message": msg}));
    } else {
        println!("{msg}");
    }
    if ok {
        Ok(())
    } else {
        Err(Fail(1, String::new()))
    }
}

fn dispatch(a: &Args) -> Result<(), Fail> {
    let json = a.json();
    match a.cmd.as_str() {
        "help" | "-h" | "--help" | "-?" | "?" => {
            help(a.pos.first().map(|s| s.as_str()));
            Ok(())
        }
        "version" | "--version" | "-v" => {
            if json {
                print_json(&json!({"version": env!("CARGO_PKG_VERSION")}));
            } else {
                println!("Advanced TaskManager {}", env!("CARGO_PKG_VERSION"));
            }
            Ok(())
        }
        "stats" => {
            let sh = sample(3);
            let s = sh.lock().unwrap();
            if json {
                print_json(&stats_json(&s));
            } else {
                print_stats(&s);
            }
            Ok(())
        }
        "ps" => {
            let sh = sample(2);
            let s = sh.lock().unwrap();
            let v = sorted_procs(&s, a)?;
            if json {
                print_json(&Value::Array(v.iter().map(|p| proc_json(p)).collect()));
            } else {
                print_procs(&v);
                println!("\n{} of {} processes", v.len(), s.procs.len());
            }
            Ok(())
        }
        "top" => {
            let interval = a.num("--interval", 2)?.max(1);
            let count = a.num("--count", 0)?;
            let sh = sample(2);
            let mut n = 0;
            loop {
                {
                    let s = sh.lock().unwrap();
                    let v = sorted_procs(&s, a)?;
                    if !json {
                        print!("\x1b[2J\x1b[H");
                        println!(
                            "CPU {:.0}%  Memory {:.0}%  Disk {:.0}%  GPU {:.0}%  Net ⬇ {} ⬆ {}  ·  {} processes  ·  {}  (Ctrl+C to stop)\n",
                            s.cpu_total,
                            s.mem_used_pct(),
                            s.disk_active_max(),
                            s.gpu.total,
                            fmt_rate(s.net_rx() as f64),
                            fmt_rate(s.net_tx() as f64),
                            s.procs.len(),
                            util::fmt_clock(util::now_unix())
                        );
                        print_procs(&v);
                    } else {
                        println!("{}", json!({"time": util::now_unix(), "stats": stats_json(&s), "processes": v.iter().map(|p| proc_json(p)).collect::<Vec<_>>()}));
                    }
                    let _ = std::io::stdout().flush();
                }
                n += 1;
                if count > 0 && n >= count {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_secs(interval));
            }
        }
        "info" => {
            let sh = sample(2);
            let s = sh.lock().unwrap();
            let t = a.pos.first().ok_or_else(|| usage("Give a PID or process name"))?;
            let found = find_procs(&s, t);
            if found.is_empty() {
                return Err(Fail(3, format!("No process matches '{t}'")));
            }
            let mut all = vec![];
            for p in found {
                let d = sys::query_dynamic(p.pid);
                let mut v = proc_json(p);
                v["command_line"] = json!(p.st.cmdline);
                v["description"] = json!(p.st.description);
                v["publisher"] = json!(p.st.company);
                v["version"] = json!(p.st.version);
                v["integrity"] = json!(p.st.integrity);
                v["elevated"] = json!(p.st.elevated);
                v["priority_class"] = json!(d.priority_class);
                v["efficiency_mode"] = json!(d.efficiency_mode);
                v["cpu_time_secs"] = json!(p.cpu_time);
                if json {
                    all.push(v);
                } else {
                    let started = util::filetime_to_unix(p.create_time);
                    kv(&[
                        ("Process", format!("{} (PID {})", p.name, p.pid)),
                        ("Description", p.st.description.clone()),
                        ("Publisher", p.st.company.clone()),
                        ("Version", p.st.version.clone()),
                        ("Path", p.st.path.clone()),
                        ("Command line", p.st.cmdline.clone()),
                        ("User", p.st.user.clone()),
                        ("Parent", s.procs.get(&p.ppid).map(|x| format!("{} ({})", x.name, x.pid)).unwrap_or_else(|| p.ppid.to_string())),
                        ("Started", format!("{} ({} ago)", util::fmt_time(started), util::fmt_dur((util::now_unix() - started).max(0) as u64))),
                        ("CPU", format!("{:.1}% (CPU time {})", p.cpu, util::fmt_dur(p.cpu_time as u64))),
                        ("Memory", format!("{} private · {} working set", fmt_bytes(p.private_bytes as f64), fmt_bytes(p.ws as f64))),
                        ("Disk", fmt_rate((p.io_read_rate + p.io_write_rate) as f64)),
                        ("Threads / handles", format!("{} / {}", p.threads, p.handles)),
                        ("Connections", p.connections.to_string()),
                        ("Priority", d.priority_class.clone()),
                        ("Efficiency mode", d.efficiency_mode.map(|b| if b { "On" } else { "Off" }.to_string()).unwrap_or_else(|| "-".into())),
                        ("Integrity / elevated", format!("{} / {}", p.st.integrity, p.st.elevated.map(|b| if b { "yes" } else { "no" }).unwrap_or("-"))),
                        ("Status", if p.suspended { "Suspended".into() } else { "Running".into() }),
                    ]);
                    println!();
                }
            }
            if json {
                print_json(&Value::Array(all));
            }
            Ok(())
        }
        "kill" => {
            let sh = sample(1);
            let s = sh.lock().unwrap();
            let ts = targets(&s, a)?;
            let mut msgs = vec![];
            let mut failed = 0;
            for (pid, name) in ts {
                let mut list = vec![pid];
                if a.flag("--tree") {
                    let mut i = 0;
                    while i < list.len() {
                        let cur = list[i];
                        let ct = s.procs.get(&cur).map(|p| p.create_time).unwrap_or(0);
                        for p in s.procs.values() {
                            if p.ppid == cur && p.pid != cur && p.create_time >= ct && !list.contains(&p.pid) {
                                list.push(p.pid);
                            }
                        }
                        i += 1;
                    }
                }
                for &p in list.iter().rev() {
                    let n = s.procs.get(&p).map(|x| x.name.clone()).unwrap_or_else(|| name.clone());
                    match sys::terminate(p) {
                        Ok(()) => msgs.push(format!("Ended {n} (PID {p})")),
                        Err(e) => {
                            failed += 1;
                            msgs.push(format!("Could not end {n} (PID {p}): {e}"));
                        }
                    }
                }
            }
            done(json, failed == 0, msgs.join("\n"))
        }
        "suspend" | "resume" => {
            let sh = sample(1);
            let s = sh.lock().unwrap();
            let on = a.cmd == "suspend";
            let mut msgs = vec![];
            let mut ok = true;
            for (pid, name) in targets(&s, a)? {
                match sys::suspend_process(pid, on) {
                    Ok(()) => msgs.push(format!("{} {name} (PID {pid})", if on { "Suspended" } else { "Resumed" })),
                    Err(e) => {
                        ok = false;
                        msgs.push(format!("{name} (PID {pid}): {e}"));
                    }
                }
            }
            done(json, ok, msgs.join("\n"))
        }
        "priority" => {
            let level = a.pos.get(1).ok_or_else(|| usage("Give a priority level"))?.to_lowercase();
            let class = match level.as_str() {
                "idle" | "low" => 0x40,
                "below" | "belownormal" | "below-normal" => 0x4000,
                "normal" => 0x20,
                "above" | "abovenormal" | "above-normal" => 0x8000,
                "high" => 0x80,
                "realtime" => 0x100,
                o => return Err(usage(format!("Unknown priority '{o}'"))),
            };
            let sh = sample(1);
            let s = sh.lock().unwrap();
            let mut msgs = vec![];
            let mut ok = true;
            for (pid, name) in targets(&s, a)? {
                match sys::set_priority(pid, class) {
                    Ok(()) => msgs.push(format!("{name} (PID {pid}) priority set to {}", sys::priority_name(class))),
                    Err(e) => {
                        ok = false;
                        msgs.push(format!("{name} (PID {pid}): {e}"));
                    }
                }
            }
            done(json, ok, msgs.join("\n"))
        }
        "efficiency" => {
            let on = match a.pos.get(1).map(|s| s.to_lowercase()).as_deref() {
                Some("on") => true,
                Some("off") => false,
                _ => return Err(usage("Say on or off")),
            };
            let sh = sample(1);
            let s = sh.lock().unwrap();
            let mut msgs = vec![];
            let mut ok = true;
            for (pid, name) in targets(&s, a)? {
                match sys::set_efficiency(pid, on) {
                    Ok(()) => msgs.push(format!("Efficiency mode {} for {name} (PID {pid})", if on { "on" } else { "off" })),
                    Err(e) => {
                        ok = false;
                        msgs.push(format!("{name} (PID {pid}): {e}"));
                    }
                }
            }
            done(json, ok, msgs.join("\n"))
        }
        "dump" => {
            let pid: u32 = a.pos.first().and_then(|p| p.parse().ok()).ok_or_else(|| usage("Give the PID"))?;
            let path = match a.val("--out") {
                Some(p) => std::path::PathBuf::from(p),
                None => std::env::current_dir().unwrap_or_default().join(format!("pid{pid}-{}.dmp", util::stamp())),
            };
            sys::create_dump(pid, &path, a.flag("--full"))?;
            done(json, true, format!("Dump written to {}", path.display()))
        }
        "net" => {
            let sh = sample(1);
            let s = sh.lock().unwrap();
            let f = a.val("--filter").unwrap_or("").to_lowercase();
            let pid: Option<u32> = a.val("--pid").and_then(|p| p.parse().ok());
            let name = |p: u32| s.procs.get(&p).map(|x| x.name.clone()).unwrap_or_else(|| if p == 4 { "System".into() } else { "?".into() });
            let mut v: Vec<sys::Conn> = sys::connections()
                .into_iter()
                .filter(|c| !a.flag("--listening") || c.state == "Listening")
                .filter(|c| !a.flag("--established") || c.state == "Established")
                .filter(|c| pid.map(|p| c.pid == p).unwrap_or(true))
                .filter(|c| f.is_empty() || name(c.pid).to_lowercase().contains(&f) || c.local.contains(&f) || c.remote.contains(&f))
                .collect();
            v.sort_by(|x, y| name(x.pid).to_lowercase().cmp(&name(y.pid).to_lowercase()).then(x.local.cmp(&y.local)));
            if json {
                print_json(&Value::Array(v.iter().map(|c| json!({"process": name(c.pid), "pid": c.pid, "protocol": c.proto, "local": c.local, "remote": c.remote, "state": c.state})).collect()));
            } else {
                let rows: Vec<Vec<String>> = v.iter().map(|c| vec![c.proto.to_string(), c.local.clone(), c.remote.clone(), c.state.to_string(), c.pid.to_string(), name(c.pid)]).collect();
                table(&["PROTO", "LOCAL", "REMOTE", "STATE", "PID", "PROCESS"], &rows);
                println!("\n{} connections", v.len());
            }
            Ok(())
        }
        "net-traffic" => {
            let secs = a.num("--interval", 5)?.clamp(2, 3600);
            let pid: Option<u32> = match a.val("--pid") {
                Some(p) => Some(p.parse().map_err(|_| usage(format!("--pid expects a number, not '{p}'")))?),
                None => None,
            };
            let f = a.val("--filter").unwrap_or("").to_lowercase();
            let sh = sample(1);
            end_trace_on_ctrl_c();
            let mon = netmon::Monitor::start(sh, egui::Context::default());
            if let Some(e) = &mon.model.lock().unwrap().no_traffic {
                return Err(Fail(1, e.clone()));
            }
            if !json {
                eprintln!("Measuring for {secs} seconds…");
            }
            std::thread::sleep(Duration::from_secs(secs) + Duration::from_millis(1500));
            let m = mon.model.lock().unwrap();
            let name = |p: u32| m.procs.get(&p).map(|x| x.name.clone()).unwrap_or_else(|| "?".into());
            let host = |k: &netmon::Key| m.host(&k.remote.ip()).unwrap_or("").to_string();
            let mut v: Vec<&netmon::Flow> = m
                .flows
                .values()
                .filter(|x| x.traffic.rx + x.traffic.tx > 0)
                .filter(|x| pid.map(|p| x.key.pid == p).unwrap_or(true))
                .filter(|x| f.is_empty() || name(x.key.pid).to_lowercase().contains(&f) || x.key.remote.to_string().contains(&f) || x.key.local.to_string().contains(&f) || host(&x.key).to_lowercase().contains(&f))
                .collect();
            v.sort_by_key(|x| std::cmp::Reverse(x.traffic.rx + x.traffic.tx));
            let shown = |p: u32, n: &str, more: &str| pid.map(|x| x == p).unwrap_or(true) && (f.is_empty() || n.to_lowercase().contains(&f) || more.to_lowercase().contains(&f));
            let fails: Vec<&netmon::LogEntry> = m.log.iter().filter(|e| e.kind == netmon::LogKind::Failed && shown(e.pid, &e.name, &e.flow.map(|x| x.0.remote.to_string()).unwrap_or_default())).collect();
            let lookups: Vec<&netmon::Lookup> = m.lookups.iter().filter(|l| shown(l.pid, &l.process, &l.host)).collect();
            let proto = |k: &netmon::Key| if k.tcp { "TCP" } else { "UDP" };
            if json {
                print_json(&json!({
                    "seconds": util::now_unix() - m.started,
                    "events_lost": m.lost,
                    "received": m.total.rx,
                    "sent": m.total.tx,
                    "connections": v.iter().map(|x| json!({"process": name(x.key.pid), "pid": x.key.pid, "protocol": proto(&x.key), "direction": x.dir.label(), "local": x.key.local.to_string(), "remote": x.key.remote.to_string(), "host": host(&x.key), "state": x.state, "received": x.traffic.rx, "sent": x.traffic.tx, "retransmits": x.retrans, "local_only": x.local_only(), "latency_ms": x.path.map(|p| p.rtt), "area": netinfo::area(&x.key.remote.ip()), "services": m.procs.get(&x.key.pid).map(|p| p.services.clone())})).collect::<Vec<_>>(),
                    "failures": fails.iter().map(|e| json!({"process": e.name, "pid": e.pid, "remote": e.flow.map(|f| f.0.remote.to_string()), "reason": e.note})).collect::<Vec<_>>(),
                    "lookups": lookups.iter().map(|l| json!({"process": l.process, "pid": l.pid, "name": l.host, "type": l.kind_name(), "result": l.result(), "answers": l.ips.iter().map(|i| i.to_string()).collect::<Vec<_>>()})).collect::<Vec<_>>(),
                }));
            } else {
                let rows: Vec<Vec<String>> = v
                    .iter()
                    .map(|x| vec![name(x.key.pid), x.key.pid.to_string(), proto(&x.key).into(), x.dir.label().into(), x.key.local.to_string(), x.key.remote.to_string(), fmt_bytes(x.traffic.rx as f64), fmt_bytes(x.traffic.tx as f64), x.path.map(|p| format!("{} ms", p.rtt)).unwrap_or_else(|| "-".into()), x.retrans.to_string(), host(&x.key)])
                    .collect();
                table(&["PROCESS", "PID", "PROTO", "DIRECTION", "LOCAL", "REMOTE", "RECEIVED", "SENT", "LATENCY", "RETRANS", "HOST"], &rows);
                if !fails.is_empty() {
                    println!("\nFailed connections");
                    let rows: Vec<Vec<String>> = fails.iter().map(|e| vec![e.name.clone(), e.pid.to_string(), e.flow.map(|f| f.0.remote.to_string()).unwrap_or_default(), e.note.clone()]).collect();
                    table(&["PROCESS", "PID", "REMOTE", "REASON"], &rows);
                }
                if !lookups.is_empty() {
                    println!("\nName lookups");
                    let rows: Vec<Vec<String>> = lookups.iter().map(|l| vec![l.process.clone(), l.pid.to_string(), l.host.clone(), l.kind_name(), l.result()]).collect();
                    table(&["PROCESS", "PID", "NAME", "TYPE", "RESULT"], &rows);
                }
                println!("\nNetwork total: received {}, sent {} (traffic within this PC not included)", fmt_bytes(m.total.rx as f64), fmt_bytes(m.total.tx as f64));
                if m.lost > 0 {
                    println!("{} events were lost; the real figures are higher.", m.lost);
                }
            }
            Ok(())
        }
        "net-close" => {
            let (l, r) = match (a.pos.first(), a.pos.get(1)) {
                (Some(l), Some(r)) => (l, r),
                _ => return Err(usage("Give the local and remote address, as `atm net` shows them")),
            };
            let c = sys::connections().into_iter().find(|c| &c.local == l && &c.remote == r && c.raw.is_some()).ok_or_else(|| Fail(3, format!("No open IPv4 TCP connection {l} ➡ {r}")))?;
            tools::close_tcp(c.raw.unwrap())?;
            done(json, true, format!("Closed {l} ➡ {r}"))
        }
        "windows" => {
            let sh = sample(1);
            let s = sh.lock().unwrap();
            let v: Vec<tools::WinInfo> = tools::windows().into_iter().filter(|w| a.flag("--all") || (w.visible && !w.title.is_empty())).filter(|w| !a.flag("--hung") || w.hung).collect();
            let name = |p: u32| s.procs.get(&p).map(|x| x.name.clone()).unwrap_or_default();
            let state = |w: &tools::WinInfo| if w.hung { "Not responding" } else if !w.visible { "Hidden" } else if w.minimized { "Minimized" } else if w.maximized { "Maximized" } else { "Normal" };
            if json {
                print_json(&Value::Array(v.iter().map(|w| json!({"handle": format!("0x{:X}", w.hwnd), "title": w.title, "process": name(w.pid), "pid": w.pid, "state": state(w), "class": w.class, "width": w.rect.2, "height": w.rect.3})).collect()));
            } else {
                let rows: Vec<Vec<String>> = v.iter().map(|w| vec![format!("0x{:X}", w.hwnd), state(w).to_string(), w.pid.to_string(), name(w.pid), w.title.clone()]).collect();
                table(&["HANDLE", "STATE", "PID", "PROCESS", "TITLE"], &rows);
            }
            if a.flag("--hung") && v.is_empty() {
                return Err(Fail(3, "No window is hanging".into()));
            }
            Ok(())
        }
        "window" => {
            let h = a.pos.first().ok_or_else(|| usage("Give the window handle"))?;
            let hwnd = if let Some(x) = h.strip_prefix("0x").or_else(|| h.strip_prefix("0X")) { isize::from_str_radix(x, 16) } else { h.parse::<isize>() }.map_err(|_| usage(format!("'{h}' is not a window handle")))?;
            let act = match a.pos.get(1).map(|s| s.to_lowercase()).as_deref() {
                Some("front") | Some("activate") => tools::WinAction::Activate,
                Some("min") | Some("minimize") => tools::WinAction::Minimize,
                Some("max") | Some("maximize") => tools::WinAction::Maximize,
                Some("restore") => tools::WinAction::Restore,
                Some("close") => tools::WinAction::Close,
                _ => return Err(usage("Say front, min, max, restore or close")),
            };
            tools::window_action(hwnd, act)?;
            done(json, true, "Done".into())
        }
        "services" => {
            let mut rows = queries::services()?;
            let f = a.val("--filter").unwrap_or("").to_lowercase();
            rows.retain(|r| f.is_empty() || util::jstr(r, "Name").to_lowercase().contains(&f) || util::jstr(r, "DisplayName").to_lowercase().contains(&f));
            if a.flag("--running") {
                rows.retain(|r| util::jstr(r, "State") == "Running");
            }
            rows.sort_by_key(|r| util::jstr(r, "Name").to_lowercase());
            if json {
                print_json(&Value::Array(rows));
            } else {
                rows_table(&rows, &["Name", "State", "StartMode", "ProcessId", "DisplayName"], &["NAME", "STATE", "START", "PID", "DISPLAY NAME"]);
            }
            Ok(())
        }
        "service" => {
            let name = a.pos.first().ok_or_else(|| usage("Give the service name"))?;
            let act = a.pos.get(1).map(|s| s.to_lowercase()).ok_or_else(|| usage("Say start, stop or restart"))?;
            if !matches!(act.as_str(), "start" | "stop" | "restart") {
                return Err(usage("Say start, stop or restart"));
            }
            let m = queries::service_action(name, &act)?;
            done(json, true, format!("{name}: {m}"))
        }
        "startup" => {
            let rows = queries::startup()?;
            if json {
                print_json(&Value::Array(rows));
            } else {
                let keys: Vec<String> = rows.first().and_then(|r| r.as_object()).map(|o| o.keys().cloned().collect()).unwrap_or_default();
                let pick: Vec<&str> = ["Name", "State", "Source", "Location", "Command"].into_iter().filter(|k| keys.iter().any(|x| x == k)).collect();
                let heads: Vec<String> = pick.iter().map(|k| k.to_uppercase()).collect();
                rows_table(&rows, &pick, &heads.iter().map(|s| s.as_str()).collect::<Vec<_>>());
            }
            Ok(())
        }
        "health" => {
            let sh = sample(3);
            let plan = util::run_hidden("powercfg", &["/getactivescheme"]).ok().and_then(|o| o.split('(').nth(1).map(|x| x.trim_end().trim_end_matches(')').to_string()));
            let startup_n = queries::startup().ok().map(|r| r.iter().filter(|x| util::jstr(x, "State") != "Disabled").count());
            let s = sh.lock().unwrap();
            let h = intel::health(&s);
            let recs = intel::recommendations(&s, startup_n, plan.as_deref());
            if json {
                print_json(&json!({
                    "score": h.score,
                    "factors": h.parts.iter().map(|(n, sc, d)| json!({"factor": n, "score": sc, "detail": d})).collect::<Vec<_>>(),
                    "recommendations": recs.iter().map(|f| json!({"severity": format!("{:?}", f.severity), "area": f.area, "title": f.title, "detail": f.detail, "advice": f.advice})).collect::<Vec<_>>(),
                }));
            } else {
                println!("Health score: {} / 100 ({})\n", h.score, if h.score >= 80 { "healthy" } else if h.score >= 60 { "needs attention" } else { "struggling" });
                table(&["FACTOR", "SCORE", "DETAIL"], &h.parts.iter().map(|(n, sc, d)| vec![n.to_string(), sc.to_string(), d.clone()]).collect::<Vec<_>>());
                println!("\nRecommendations:");
                for f in &recs {
                    println!("  [{:?}] {} — {}", f.severity, f.title, f.detail);
                    if !f.advice.is_empty() {
                        println!("      ➡ {}", f.advice);
                    }
                }
            }
            Ok(())
        }
        "bottlenecks" => {
            let sh = sample(3);
            let s = sh.lock().unwrap();
            let v = intel::bottlenecks(&s);
            if json {
                print_json(&Value::Array(v.iter().map(|f| json!({"severity": format!("{:?}", f.severity), "area": f.area, "title": f.title, "detail": f.detail, "advice": f.advice})).collect()));
            } else if v.is_empty() {
                println!("No bottlenecks right now: CPU, memory, disks, network and temperature have headroom.");
            } else {
                for f in &v {
                    println!("[{:?}] {}: {}\n    {}\n    ➡ {}", f.severity, f.area, f.title, f.detail, f.advice);
                }
            }
            Ok(())
        }
        "report" => {
            let sh = sample(3);
            let s = sh.lock().unwrap();
            let recs = intel::recommendations(&s, None, None);
            let html = intel::report_html(&s, &recs);
            let path = match a.val("--out") {
                Some(p) => std::path::PathBuf::from(p),
                None => util::sub_dir("reports").join(format!("health-report-{}.html", util::stamp())),
            };
            std::fs::write(&path, html).map_err(|e| format!("Could not write {}: {e}", path.display()))?;
            if a.flag("--open") {
                sys::shell_open("open", &path.to_string_lossy(), "");
            }
            done(json, true, format!("Report saved to {}", path.display()))
        }
        "events" => {
            let log = a.val("--log").unwrap_or("System");
            let hours = a.num("--hours", 24)? as u32;
            let max = a.num("--max", 100)? as u32;
            let levels: Vec<u8> = a
                .val("--level")
                .unwrap_or("critical,error,warning")
                .split(',')
                .filter_map(|l| match l.trim().to_lowercase().as_str() {
                    "critical" => Some(1),
                    "error" => Some(2),
                    "warning" => Some(3),
                    "info" | "information" => Some(4),
                    _ => None,
                })
                .collect();
            if levels.is_empty() {
                return Err(usage("--level takes critical, error, warning and/or info"));
            }
            let rows = queries::events(log, &levels, hours, max)?;
            if json {
                print_json(&Value::Array(rows));
            } else {
                rows_table(&rows, &["Time", "Level", "ProviderName", "Id", "Message"], &["TIME", "LEVEL", "SOURCE", "ID", "MESSAGE"]);
            }
            Ok(())
        }
        "crashes" => {
            let days = a.num("--days", 30)? as u32;
            let rows = tools::crash_events(days)?;
            if json {
                print_json(&Value::Array(rows));
            } else {
                rows_table(&rows, &["Time", "Kind", "App", "Module", "Code", "Message"], &["TIME", "KIND", "APP", "MODULE", "CODE", "MESSAGE"]);
                let mut by: HashMap<String, usize> = HashMap::new();
                for r in &rows {
                    *by.entry(util::jstr(r, "Kind")).or_default() += 1;
                }
                println!("\nLast {days} days: {}", if by.is_empty() { "nothing recorded".into() } else { by.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ") });
            }
            Ok(())
        }
        "locks" => {
            let p = a.pos.first().ok_or_else(|| usage("Give a file or folder"))?;
            let files = tools::files_for(p, 5000);
            if files.is_empty() {
                return Err(Fail(3, format!("No files found at {p}")));
            }
            let v = tools::who_locks(&files)?;
            if json {
                print_json(&Value::Array(v.iter().map(|l| json!({"pid": l.pid, "app": l.app, "kind": l.kind, "service": l.service})).collect()));
            } else if v.is_empty() {
                println!("Nothing is using {p} ({} file(s) checked).", files.len());
            } else {
                table(&["PID", "KIND", "SERVICE", "PROGRAM"], &v.iter().map(|l| vec![l.pid.to_string(), l.kind.to_string(), l.service.clone(), l.app.clone()]).collect::<Vec<_>>());
            }
            Ok(())
        }
        "find-dll" => {
            let q = a.pos.first().ok_or_else(|| usage("Give part of a DLL name or path"))?;
            let sh = sample(1);
            let pids: Vec<(u32, String)> = sh.lock().unwrap().procs.values().map(|p| (p.pid, p.name.clone())).collect();
            let v = tools::find_module(&pids, q);
            if json {
                print_json(&Value::Array(v.iter().map(|(p, n, m)| json!({"pid": p, "process": n, "module": m})).collect()));
            } else {
                table(&["PID", "PROCESS", "MODULE"], &v.iter().map(|(p, n, m)| vec![p.to_string(), n.clone(), m.clone()]).collect::<Vec<_>>());
                println!("\n{} match(es)", v.len());
            }
            if v.is_empty() {
                return Err(Fail(3, format!("No process loaded a module matching '{q}'")));
            }
            Ok(())
        }
        "memory" => {
            let before = sys::mem_status().avail;
            let msg = match a.pos.first().map(|s| s.to_lowercase()).as_deref() {
                Some("trim") => {
                    let sh = sample(1);
                    let pids: Vec<u32> = sh.lock().unwrap().procs.keys().copied().collect();
                    let (ok, skipped) = tools::trim_working_sets(&pids);
                    format!("Trimmed {ok} processes ({skipped} skipped)")
                }
                Some("flush") => {
                    tools::memory_command(tools::MemCommand::FlushModified)?;
                    "Modified pages written to disk".into()
                }
                Some("standby") => {
                    tools::memory_command(tools::MemCommand::PurgeStandby)?;
                    "Standby cache cleared".into()
                }
                _ => return Err(usage("Say trim, flush or standby")),
            };
            std::thread::sleep(Duration::from_millis(300));
            let diff = sys::mem_status().avail as i64 - before as i64;
            done(json, true, format!("{msg}. Available memory {}{}", if diff >= 0 { "+" } else { "-" }, fmt_bytes(diff.unsigned_abs() as f64)))
        }
        "programs" => {
            let f = a.val("--filter").unwrap_or("").to_lowercase();
            let mut v: Vec<cleanup::Program> = cleanup::programs().into_iter().filter(|p| f.is_empty() || p.name.to_lowercase().contains(&f) || p.publisher.to_lowercase().contains(&f)).collect();
            v.sort_by_key(|p| p.name.to_lowercase());
            if json {
                print_json(&Value::Array(v.iter().map(|p| json!({"name": p.name, "version": p.version, "publisher": p.publisher, "installed": p.install_date, "size_kb": p.size_kb, "location": p.location, "scope": p.scope, "system_component": p.system, "uninstall": p.uninstall, "quiet_uninstall": p.quiet})).collect()));
            } else {
                table(&["NAME", "VERSION", "PUBLISHER", "SIZE", "INSTALLED"], &v.iter().map(|p| vec![p.name.clone(), p.version.clone(), p.publisher.clone(), if p.size_kb > 0 { fmt_bytes(p.size_kb as f64 * 1024.0) } else { String::new() }, p.install_date.clone()]).collect::<Vec<_>>());
                println!("\n{} programs", v.len());
            }
            Ok(())
        }
        "uninstall" => {
            let name = a.pos.join(" ");
            if name.trim().is_empty() {
                return Err(usage("Give the program's name"));
            }
            let all = cleanup::programs();
            let low = name.to_lowercase();
            let exact: Vec<&cleanup::Program> = all.iter().filter(|p| p.name.to_lowercase() == low).collect();
            let found: Vec<&cleanup::Program> = if exact.is_empty() { all.iter().filter(|p| p.name.to_lowercase().contains(&low)).collect() } else { exact };
            if found.is_empty() {
                return Err(Fail(3, format!("No installed program matches '{name}'")));
            }
            if found.len() > 1 {
                return Err(usage(format!("'{name}' matches {} programs: {}. Use the full name.", found.len(), found.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join("; "))));
            }
            let p = found[0].clone();
            if !a.flag("--yes") {
                return Err(usage(format!("This runs the uninstaller of {}. Add --yes to go ahead.", p.name)));
            }
            println!("Uninstalling {} {}…", p.name, p.version);
            let watch = cleanup::UninstallWatch::default();
            let o = cleanup::uninstall_and_wait(&p, a.flag("--quiet"), false, &watch)?;
            let gone = !o.still_installed;
            done(json, gone, if gone { format!("{} was uninstalled. {}", p.name, o.message) } else { format!("{} is still installed. {}", p.name, o.message) })
        }
        "projects" => {
            if a.pos.is_empty() {
                return Err(usage("Give one or more folders to search"));
            }
            let roots: Vec<std::path::PathBuf> = a.pos.iter().map(std::path::PathBuf::from).collect();
            let st = projects::Scan::default();
            let mut v = projects::scan(&roots, &st)?;
            let older = a.num("--older", 0)? as i64;
            let min = a.num("--min-mb", 0)? * 1_048_576;
            let now = util::now_unix();
            v.retain(|p| (older == 0 || (p.modified > 0 && now - p.modified >= older * 86400)) && p.bytes >= min);
            let total: u64 = v.iter().map(|p| p.bytes).sum();
            if json && !a.flag("--clean") {
                print_json(&Value::Array(v.iter().map(|p| json!({"path": p.path, "kinds": p.kinds, "bytes": p.bytes, "modified": p.modified, "folders": p.artifacts.iter().map(|x| json!({"name": x.name, "bytes": x.bytes})).collect::<Vec<_>>()})).collect()));
            } else if !json {
                table(
                    &["SIZE", "TYPE", "CHANGED", "FOLDERS", "PROJECT"],
                    &v.iter().map(|p| vec![fmt_bytes(p.bytes as f64), p.kinds.join("+"), if p.modified > 0 { util::fmt_time(p.modified).chars().take(10).collect() } else { "-".into() }, p.artifacts.iter().map(|x| x.name.clone()).collect::<Vec<_>>().join(","), p.path.display().to_string()]).collect::<Vec<_>>(),
                );
                println!("\n{} projects, {} reclaimable", v.len(), fmt_bytes(total as f64));
            }
            if a.flag("--clean") {
                if !a.flag("--yes") {
                    return Err(usage(format!("This removes {} of build and dependency folders from {} projects. Add --yes to go ahead.", fmt_bytes(total as f64), v.len())));
                }
                let items: Vec<(std::path::PathBuf, projects::Artifact)> = v.iter().flat_map(|p| p.artifacts.iter().map(|x| (p.path.clone(), x.clone())).collect::<Vec<_>>()).collect();
                let c = projects::start_clean(items, a.flag("--permanent"), egui::Context::default());
                while !c.finished.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                let errs = c.errors.lock().unwrap().clone();
                for e in &errs {
                    eprintln!("  {e}");
                }
                return done(json, errs.is_empty(), format!("{} freed{}", fmt_bytes(c.freed.load(Ordering::SeqCst) as f64), if errs.is_empty() { String::new() } else { format!("; {} folder(s) could not be removed", errs.len()) }));
            }
            Ok(())
        }
        "junk" => {
            let elevated = sys::is_elevated();
            let older = a.num("--older", 0)? as i64 * 86400;
            let cats: Vec<cleanup::JunkCat> = cleanup::junk_categories().into_iter().filter(|c| c.default_on && (!c.admin || elevated)).collect();
            let mut rows = vec![];
            let mut js = vec![];
            let (mut tf, mut tb) = (0u64, 0u64);
            for c in &cats {
                if a.flag("--clean") && a.flag("--yes") {
                    let (del, freed, skipped) = cleanup::clean_junk(c, older);
                    tf += del;
                    tb += freed;
                    rows.push(vec![c.name.to_string(), del.to_string(), fmt_bytes(freed as f64), format!("{skipped} in use")]);
                    js.push(json!({"category": c.name, "deleted_files": del, "freed_bytes": freed, "skipped": skipped}));
                } else {
                    let sc = cleanup::scan_junk(c, older);
                    tf += sc.files;
                    tb += sc.bytes;
                    rows.push(vec![c.name.to_string(), sc.files.to_string(), fmt_bytes(sc.bytes as f64), if sc.denied { "partly denied".into() } else { String::new() }]);
                    js.push(json!({"category": c.name, "files": sc.files, "bytes": sc.bytes, "access_denied": sc.denied}));
                }
            }
            if a.flag("--clean") && !a.flag("--yes") {
                return Err(usage(format!("{} in {} files can be removed. Add --yes to clean.", fmt_bytes(tb as f64), tf)));
            }
            if json {
                print_json(&Value::Array(js));
            } else {
                table(&["CATEGORY", "FILES", "SIZE", "NOTE"], &rows);
                println!("\n{} {} in {} files{}", if a.flag("--clean") { "Freed" } else { "Total" }, fmt_bytes(tb as f64), tf, if elevated { "" } else { " (run as administrator to include Windows temp and update caches)" });
            }
            Ok(())
        }
        "disk" => {
            let path = a.pos.first().ok_or_else(|| usage("Give a drive or folder"))?;
            let top = a.num("--top", 15)? as usize;
            let prog = disk::Progress::default();
            let t = disk::scan(path, sys::is_elevated(), &prog)?;
            let root = &t.nodes[0];
            let mut dirs: Vec<u32> = root.children.iter().copied().filter(|&i| t.nodes[i as usize].is_dir).collect();
            dirs.sort_by(|x, y| t.nodes[*y as usize].size.cmp(&t.nodes[*x as usize].size));
            dirs.truncate(top);
            let mut files: Vec<u32> = (0..t.nodes.len() as u32).filter(|&i| !t.nodes[i as usize].is_dir).collect();
            files.sort_by(|x, y| t.nodes[*y as usize].size.cmp(&t.nodes[*x as usize].size));
            files.truncate(top);
            if json {
                print_json(&json!({
                    "path": t.root_path, "bytes": root.size, "files": root.files, "folders": root.dirs, "method": t.method, "seconds": t.secs,
                    "largest_folders": dirs.iter().map(|&i| json!({"path": t.path(i), "bytes": t.nodes[i as usize].size, "files": t.nodes[i as usize].files})).collect::<Vec<_>>(),
                    "largest_files": files.iter().map(|&i| json!({"path": t.path(i), "bytes": t.nodes[i as usize].size})).collect::<Vec<_>>(),
                }));
            } else {
                println!("{}: {} in {} files and {} folders ({} scan, {:.1} s)\n", t.root_path, fmt_bytes(root.size as f64), fmt_num(root.files as u64), fmt_num(root.dirs as u64), t.method, t.secs);
                println!("Largest folders");
                table(&["SIZE", "%", "FOLDER"], &dirs.iter().map(|&i| vec![fmt_bytes(t.nodes[i as usize].size as f64), format!("{:.0}", t.nodes[i as usize].size as f64 / root.size.max(1) as f64 * 100.0), t.path(i)]).collect::<Vec<_>>());
                println!("\nLargest files");
                table(&["SIZE", "FILE"], &files.iter().map(|&i| vec![fmt_bytes(t.nodes[i as usize].size as f64), t.path(i)]).collect::<Vec<_>>());
            }
            Ok(())
        }
        "sysinfo" => {
            let v = queries::system_info()?;
            if json {
                print_json(&v);
            } else if let Some(o) = v.as_object() {
                for (k, x) in o {
                    match x {
                        Value::Array(items) => {
                            println!("{k}:");
                            for it in items {
                                println!("  {}", it.as_object().map(|m| m.iter().filter(|(_, v)| !v.is_null()).map(|(a, b)| format!("{a}={}", b.as_str().map(|s| s.to_string()).unwrap_or_else(|| b.to_string()))).collect::<Vec<_>>().join("  ")).unwrap_or_else(|| it.to_string()));
                            }
                        }
                        Value::Object(m) => {
                            println!("{k}:");
                            for (a2, b) in m {
                                if !b.is_null() {
                                    println!("  {a2}: {}", b.as_str().map(|s| s.to_string()).unwrap_or_else(|| b.to_string()));
                                }
                            }
                        }
                        _ => println!("{k}: {}", x.as_str().map(|s| s.to_string()).unwrap_or_else(|| x.to_string())),
                    }
                }
            } else {
                print_json(&v);
            }
            Ok(())
        }
        other => Err(usage(format!("Unknown command '{other}'. Run `atm help`."))),
    }
}
