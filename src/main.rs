#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Advanced TaskManager — an advanced, low-overhead Windows task manager with a
//! Standard view and an Admin view.

use atm_core::{cleanup, cli, projects, tools, ui};

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    // Command-line use: `atm <command> ...` runs the command and exits (see `atm help`).
    if args.len() >= 2 && cli::is_command(&args[1]) {
        cli::attach_parent_console();
        std::process::exit(cli::run(&args[1..]));
    }
    // Developer check of the uninstall runner with any command (nothing is registered or removed):
    // --uninstall-runner-test "<command line>" <out.txt>
    if args.len() >= 4 && args[1] == "--uninstall-runner-test" {
        // optional 4th argument: borrow an installed program's entry and folder for the "is it gone?"
        // check (its real uninstaller is NOT run — only the given command)
        let mut p = cleanup::Program { name: "Runner test".into(), key_path: "HKCU\\Software\\__none__\\runner-test".into(), ..Default::default() };
        if let Some(name) = args.get(4) {
            if let Some(real) = cleanup::programs().into_iter().find(|x| x.name.to_lowercase().contains(&name.to_lowercase())) {
                p = real;
            }
        }
        p.uninstall = args[2].clone();
        p.quiet.clear();
        p.msi = false;
        let watch = cleanup::UninstallWatch::default();
        let t0 = std::time::Instant::now();
        let r = cleanup::uninstall_and_wait(&p, false, false, &watch);
        let text = match r {
            Ok(o) => format!("waited {:.1}s\nexit {:?}\nstill_installed {}\nwaited_for {:?}\n{}\n", t0.elapsed().as_secs_f32(), o.exit_code, o.still_installed, o.waited_for, o.message),
            Err(e) => format!("error after {:.1}s: {e}\n", t0.elapsed().as_secs_f32()),
        };
        let _ = std::fs::write(&args[3], text);
        return Ok(());
    }
    // Dry run of the leftover scanner (lists matches, deletes nothing): --leftovers-test <name> <out.txt>
    if args.len() >= 4 && args[1] == "--leftovers-test" {
        let progs = cleanup::programs();
        let p = progs.iter().find(|p| p.name.to_lowercase().contains(&args[2].to_lowercase())).cloned().unwrap_or(cleanup::Program { name: args[2].clone(), ..Default::default() });
        let mut out = format!("{} | {} | {}\n", p.name, p.publisher, p.location);
        for lvl in [cleanup::Level::Safe, cleanup::Level::Moderate, cleanup::Level::Advanced] {
            for l in cleanup::scan_leftovers(&p, lvl) {
                out.push_str(&format!("{lvl:?}\t{}\t{:?}\t{}\t{}\n", if l.selected { "x" } else { " " }, l.kind, l.path, l.reason));
            }
        }
        let _ = std::fs::write(&args[3], out);
        return Ok(());
    }
    if args.len() >= 4 && args[1] == "--projects-test" {
        // Developer check: list what the Project cleaner finds under a folder; deletes nothing.
        let st = projects::Scan::default();
        let mut out = String::new();
        match projects::scan(&[std::path::PathBuf::from(&args[2])], &st) {
            Ok(list) => {
                out.push_str(&format!("{} projects, {} folders searched\n", list.len(), st.dirs.load(std::sync::atomic::Ordering::Relaxed)));
                for p in list {
                    let arts = p.artifacts.iter().map(|a| format!("{}={}", a.name, a.bytes)).collect::<Vec<_>>().join(",");
                    out.push_str(&format!("{}\t{}\t{}\t{}\t{}\n", p.bytes, p.kinds.join("+"), p.modified, arts, p.path.display()));
                }
            }
            Err(e) => out.push_str(&format!("ERROR\t{e}\n")),
        }
        let _ = std::fs::write(&args[3], out);
        return Ok(());
    }
    if args.len() >= 4 && args[1] == "--locks-test" {
        // Developer check: which processes use a file or folder (Restart Manager), and
        // which processes loaded a module matching the same text; nothing is changed.
        let files = tools::files_for(&args[2], 5000);
        let mut out = format!("{} file(s) checked under {}\n", files.len(), args[2]);
        match tools::who_locks(&files) {
            Ok(l) => {
                for x in l {
                    out.push_str(&format!("LOCK\t{}\t{}\t{}\t{}\n", x.pid, x.app, x.kind, x.service));
                }
            }
            Err(e) => out.push_str(&format!("ERROR\t{e}\n")),
        }
        let _ = std::fs::write(&args[3], out);
        return Ok(());
    }
    let mut screenshot = None;
    let mut page = None;
    let mut opts = ui::StartOpts::default();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--screenshot" if i + 1 < args.len() => {
                screenshot = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 1;
            }
            "--view" if i + 1 < args.len() => {
                opts.preview_admin = args[i + 1] == "admin";
                i += 1;
            }
            "--pid" if i + 1 < args.len() => {
                opts.pid = args[i + 1].parse().ok();
                i += 1;
            }
            "--theme" if i + 1 < args.len() => {
                opts.theme = Some(args[i + 1].clone());
                i += 1;
            }
            "--compact" => opts.compact = true,
            "--scan" if i + 1 < args.len() => {
                opts.scan = Some(args[i + 1].clone());
                if page.is_none() {
                    page = Some(ui::Page::DiskSpace);
                }
                i += 1;
            }
            "--wait" if i + 1 < args.len() => {
                opts.wait_secs = args[i + 1].parse().unwrap_or(0);
                i += 1;
            }
            "--tab" if i + 1 < args.len() => {
                opts.tab = Some(args[i + 1].clone());
                i += 1;
            }
            "--page" if i + 1 < args.len() => {
                page = page_from_name(&args[i + 1]);
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Advanced TaskManager")
        .with_inner_size([1480.0, 920.0])
        .with_min_inner_size([1000.0, 640.0]);
    if let Some(icon) = ui::app_icon() {
        viewport = viewport.with_icon(icon);
    }
    if screenshot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("Advanced TaskManager", options, Box::new(move |cc| Ok(Box::new(ui::App::new(cc, screenshot, page, opts)))))
}

fn page_from_name(n: &str) -> Option<ui::Page> {
    use ui::Page::*;
    Some(match n.to_lowercase().as_str() {
        "dashboard" => Dashboard,
        "processes" => Processes,
        "performance" => Performance,
        "netmonitor" | "netmon" | "traffic" | "resmon" => NetMonitor,
        "connections" | "tcpview" | "network" => Connections,
        "windows" | "windowlist" => WindowList,
        "filelocks" | "locks" | "finder" => FileLocks,
        "crashes" | "reliability" => Crashes,
        "projects" | "projectcleaner" | "kondo" => ProjectCleaner,
        "services" => Services,
        "startup" => Startup,
        "health" => Health,
        "timeline" => Timeline,
        "graphs" => Graphs,
        "rules" => Rules,
        "sysinfo" => SystemInfo,
        "devices" => Devices,
        "custom" => CustomDash,
        "behaviour" => Behaviour,
        "inspector" => Inspector,
        "power" => Power,
        "uninstaller" => Uninstaller,
        "storeapps" => StoreApps,
        "extensions" => Extensions,
        "junk" => Junk,
        "privacy" => Privacy,
        "shred" => Shred,
        "backups" => Backups,
        "tools" => WinTools,
        "diskspace" | "disk" => DiskSpace,
        "adapters" => Adapters,
        "winconfig" => WinConfig,
        "snapshots" => Snapshots,
        "events" => Events,
        "recording" => Recording,
        "sensors" => Sensors,
        "diskhealth" => DiskHealth,
        "bottlenecks" => Bottlenecks,
        "leaks" => Leaks,
        "startupanalysis" => StartupAnalysis,
        "correlations" => Correlations,
        "changeimpact" => ChangeImpact,
        "alerts" => Alerts,
        "profiles" => Profiles,
        "schedules" => Schedules,
        "scripts" => Scripts,
        "settings" => Settings,
        "history" => History,
        "tasks" => Tasks,
        "drivers" => Drivers,
        "handles" => Handles,
        "etw" => Etw,
        _ => return None,
    })
}
