//! Utility pages modelled on well-known Windows power tools:
//! Network connections (TCPView), Windows (window list with "not responding"),
//! File & DLL finder ("who is using this file?", Process Explorer's DLL search) and
//! Crashes & reliability (BlueScreenView / Reliability Monitor).

use super::widgets::*;
use super::{App, Confirm, Page};
use crate::sys::Conn;
use crate::tools::{self, Locker, WinAction, WinInfo};
use crate::util::{self, fmt_bytes, jf64, jstr, Job};
use egui::{Color32, RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Instant;

pub struct UtilUi {
    // connections
    pub conns: Vec<Conn>,
    pub conns_at: Option<Instant>,
    /// When each connection was first seen / seen closing (for highlighting).
    pub conn_seen: HashMap<String, Instant>,
    pub conn_gone: Vec<(Conn, Instant)>,
    pub conn_filter: String,
    pub conn_proto: u8, // 0 all, 1 TCP, 2 UDP
    pub conn_state: u8, // 0 all, 1 listening, 2 established, 3 other
    pub hide_local: bool,
    pub conn_paused: bool,
    pub conn_sel: Option<String>,
    // windows
    pub wins: Vec<WinInfo>,
    pub wins_at: Option<Instant>,
    pub win_filter: String,
    pub win_all: bool,
    pub win_sel: Option<isize>,
    pub picking: Option<Instant>,
    // file & DLL finder
    pub lock_path: String,
    pub locks: Job<(String, usize, Vec<Locker>)>,
    pub dll_query: String,
    pub dlls: Job<Vec<(u32, String, String)>>,
    // crashes
    pub crash_days: u32,
    pub crashes: Job<Vec<Value>>,
    pub stability: Job<Vec<Value>>,
    pub crash_kind: String,
}

impl Default for UtilUi {
    fn default() -> Self {
        Self {
            conns: vec![],
            conns_at: None,
            conn_seen: HashMap::new(),
            conn_gone: vec![],
            conn_filter: String::new(),
            conn_proto: 0,
            conn_state: 0,
            hide_local: false,
            conn_paused: false,
            conn_sel: None,
            wins: vec![],
            wins_at: None,
            win_filter: String::new(),
            win_all: false,
            win_sel: None,
            picking: None,
            lock_path: String::new(),
            locks: Job::default(),
            dll_query: String::new(),
            dlls: Job::default(),
            crash_days: 30,
            crashes: Job::default(),
            stability: Job::default(),
            crash_kind: String::new(),
        }
    }
}

fn conn_key(c: &Conn) -> String {
    format!("{}|{}|{}|{}", c.proto, c.local, c.remote, c.pid)
}

fn is_local(addr: &str) -> bool {
    addr.starts_with("127.") || addr.starts_with("[::1]") || addr.starts_with("0.0.0.0") || addr.starts_with("[::]")
}

fn state_color(s: &str) -> Color32 {
    match s {
        "Listening" => BLUE,
        "Established" => GREEN,
        "Time wait" | "Close wait" | "FIN wait 1" | "FIN wait 2" | "Closing" | "Last ACK" => YELLOW,
        "" => TEAL,
        _ => ORANGE,
    }
}

// ---------------------------------------------------------------- network connections

pub fn connections(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    // refresh every 2 s unless paused
    if !app.util.conn_paused && app.util.conns_at.map(|t| t.elapsed().as_millis() >= 2000).unwrap_or(true) {
        let now = Instant::now();
        let fresh = crate::sys::connections();
        let new_keys: std::collections::HashSet<String> = fresh.iter().map(conn_key).collect();
        for c in &app.util.conns {
            if !new_keys.contains(&conn_key(c)) {
                app.util.conn_gone.push((c.clone(), now));
            }
        }
        let first = app.util.conns_at.is_none();
        for c in &fresh {
            app.util.conn_seen.entry(conn_key(c)).or_insert(if first { now - std::time::Duration::from_secs(60) } else { now });
        }
        app.util.conn_seen.retain(|k, _| new_keys.contains(k));
        app.util.conn_gone.retain(|(_, t)| t.elapsed().as_secs() < 4);
        app.util.conns = fresh;
        app.util.conns_at = Some(now);
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(1000));
    let names: HashMap<u32, (String, String)> = {
        let s = app.shared.lock().unwrap();
        s.procs.values().map(|p| (p.pid, (p.name.clone(), p.st.path.clone()))).collect()
    };
    let u = &app.util;
    let listening = u.conns.iter().filter(|c| c.state == "Listening").count();
    let established = u.conns.iter().filter(|c| c.state == "Established").count();
    let udp = u.conns.iter().filter(|c| c.proto.starts_with("UDP")).count();
    let procs: std::collections::HashSet<u32> = u.conns.iter().map(|c| c.pid).collect();
    let mut paused = u.conn_paused;
    title_bar(ui, "Network connections", "Every TCP and UDP endpoint on this PC and the process that owns it — new ones flash green, closed ones red", |ui| {
        ui.toggle_value(&mut paused, "⏸ Pause").on_hover_text("Freeze the list while you read it");
    });
    app.util.conn_paused = paused;
    ui.horizontal(|ui| {
        pill(ui, &format!("{} established", established), GREEN);
        pill(ui, &format!("{} listening", listening), BLUE);
        pill(ui, &format!("{} UDP", udp), TEAL);
        pill(ui, &format!("{} processes", procs.len()), CYAN);
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        search_field(ui, &mut app.util.conn_filter, "🔍 Process, address or port…", 240.0);
        segmented(ui, &mut app.util.conn_proto, &[(0, "All"), (1, "TCP"), (2, "UDP")]);
        segmented(ui, &mut app.util.conn_state, &[(0, "Any state"), (1, "Listening"), (2, "Established"), (3, "Other")]);
        if chip(ui, "Hide local-only", PURPLE, app.util.hide_local) {
            app.util.hide_local = !app.util.hide_local;
        }
    });
    let f = app.util.conn_filter.trim().to_lowercase();
    let mut rows: Vec<(Conn, bool)> = app
        .util
        .conns
        .iter()
        .cloned()
        .map(|c| (c, false))
        .chain(app.util.conn_gone.iter().map(|(c, _)| (c.clone(), true)))
        .filter(|(c, _)| match app.util.conn_proto {
            1 => c.proto.starts_with("TCP"),
            2 => c.proto.starts_with("UDP"),
            _ => true,
        })
        .filter(|(c, _)| match app.util.conn_state {
            1 => c.state == "Listening",
            2 => c.state == "Established",
            3 => c.state != "Listening" && c.state != "Established",
            _ => true,
        })
        .filter(|(c, _)| !app.util.hide_local || !(is_local(&c.local) && (c.remote.is_empty() || is_local(&c.remote))))
        .filter(|(c, _)| {
            f.is_empty() || {
                let n = names.get(&c.pid).map(|x| x.0.to_lowercase()).unwrap_or_default();
                n.contains(&f) || c.local.contains(&f) || c.remote.contains(&f) || c.pid.to_string() == f || c.state.to_lowercase().contains(&f)
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        let na = names.get(&a.0.pid).map(|x| x.0.to_lowercase()).unwrap_or_default();
        let nb = names.get(&b.0.pid).map(|x| x.0.to_lowercase()).unwrap_or_default();
        na.cmp(&nb).then(a.0.proto.cmp(b.0.proto)).then(a.0.local.cmp(&b.0.local))
    });
    ui.label(RichText::new(format!("{} shown · {} open · {} just closed", rows.len(), app.util.conns.len(), app.util.conn_gone.len())).color(c_dim()).size(11.5));
    let admin = app.admin();
    let mut action: Option<(Conn, u8)> = None; // 1 close, 2 inspect, 3 end, 4 copy
    let sel = app.util.conn_sel.clone();
    TableBuilder::new(ui)
        .id_salt("conns")
        .striped(true)
        .resizable(true)
        .sense(Sense::click())
        .auto_shrink([false, false])
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::initial(190.0).clip(true))
        .column(Column::initial(60.0))
        .column(Column::initial(60.0))
        .column(Column::initial(230.0).clip(true))
        .column(Column::initial(230.0).clip(true))
        .column(Column::initial(100.0))
        .column(Column::remainder().clip(true))
        .header(22.0, |mut h| {
            for t in ["Process", "PID", "Protocol", "Local address", "Remote address", "State", "Path"] {
                h.col(|ui| {
                    ui.label(RichText::new(t).size(12.0).color(c_dim()));
                });
            }
        })
        .body(|body| {
            body.rows(row_h(), rows.len(), |mut row| {
                let (c, gone) = &rows[row.index()];
                let key = conn_key(c);
                let fresh = app.util.conn_seen.get(&key).map(|t| t.elapsed().as_secs() < 4).unwrap_or(false);
                row.set_selected(sel.as_deref() == Some(key.as_str()));
                let (name, path) = names.get(&c.pid).cloned().unwrap_or_else(|| (if c.pid == 0 { "System Idle".into() } else if c.pid == 4 { "System".into() } else { "?".into() }, String::new()));
                let tint = if *gone { wash(RED, 0.22) } else if fresh { wash(GREEN, 0.20) } else { Color32::TRANSPARENT };
                let paint = |ui: &mut Ui| {
                    if tint != Color32::TRANSPARENT {
                        ui.painter().rect_filled(ui.max_rect().expand2(egui::vec2(4.0, 1.0)), 0.0, tint);
                    }
                };
                row.col(|ui| {
                    paint(ui);
                    ui.add(egui::Label::new(RichText::new(&name).color(c_text())).truncate());
                });
                row.col(|ui| {
                    paint(ui);
                    ui.label(RichText::new(c.pid.to_string()).font(f_mono(11.5)));
                });
                row.col(|ui| {
                    paint(ui);
                    ui.label(c.proto);
                });
                row.col(|ui| {
                    paint(ui);
                    ui.label(RichText::new(&c.local).font(f_mono(11.5)));
                });
                row.col(|ui| {
                    paint(ui);
                    ui.label(RichText::new(&c.remote).font(f_mono(11.5)));
                });
                row.col(|ui| {
                    paint(ui);
                    let st = if *gone { "Closed" } else if c.state.is_empty() { "Open" } else { c.state };
                    ui.label(RichText::new(st).color(ink(if *gone { RED } else { state_color(c.state) })));
                });
                row.col(|ui| {
                    paint(ui);
                    ui.add(egui::Label::new(RichText::new(&path).color(c_dim()).size(11.5)).truncate());
                });
                let r = row.response();
                if r.clicked() {
                    app.util.conn_sel = Some(key.clone());
                }
                r.context_menu(|ui| {
                    ui.label(RichText::new(format!("{name} (PID {})", c.pid)).strong());
                    ui.separator();
                    let can_close = c.raw.is_some() && !*gone;
                    if ui.add_enabled(can_close && admin, egui::Button::new("✖ Close connection")).on_disabled_hover_text(if !can_close { "Only open IPv4 TCP connections can be closed" } else { "Needs the Admin view" }).clicked() {
                        action = Some((c.clone(), 1));
                        ui.close_menu();
                    }
                    if ui.button("🔍 Inspect process").clicked() {
                        action = Some((c.clone(), 2));
                        ui.close_menu();
                    }
                    if ui.button(RichText::new("End process…").color(ink(RED))).clicked() {
                        action = Some((c.clone(), 3));
                        ui.close_menu();
                    }
                    if ui.button("📋 Copy").clicked() {
                        action = Some((c.clone(), 4));
                        ui.close_menu();
                    }
                });
            });
        });
    if let Some((c, a)) = action {
        let name = names.get(&c.pid).map(|x| x.0.clone()).unwrap_or_default();
        match a {
            1 => {
                let r = tools::close_tcp(c.raw.unwrap()).map(|_| format!("Closed {} ➡ {}", c.local, c.remote));
                app.util.conns_at = None;
                app.result(r);
            }
            2 => {
                app.procs.selected = Some(c.pid);
                app.page = Page::Processes;
            }
            3 => app.confirm = Some(Confirm::Kill(c.pid, name)),
            _ => {
                ui.ctx().copy_text(format!("{}\t{}\t{}\t{}\t{}\t{}", name, c.pid, c.proto, c.local, c.remote, c.state));
                app.notify("Copied", false);
            }
        }
    }
}

// ---------------------------------------------------------------- windows

pub fn windows(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    if app.util.wins_at.map(|t| t.elapsed().as_millis() >= 1500).unwrap_or(true) {
        app.util.wins = tools::windows();
        app.util.wins_at = Some(Instant::now());
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(700));
    if let Some(t) = app.util.picking {
        let left = 3.0 - t.elapsed().as_secs_f32();
        if left <= 0.0 {
            app.util.picking = None;
            let h = tools::foreground_window();
            app.util.wins = tools::windows();
            app.util.win_sel = Some(h);
            app.util.win_all = true;
            if let Some(w) = app.util.wins.iter().find(|w| w.hwnd == h) {
                app.notify(format!("Picked \"{}\" (PID {})", if w.title.is_empty() { &w.class } else { &w.title }, w.pid), false);
            }
        }
    }
    let names: HashMap<u32, String> = {
        let s = app.shared.lock().unwrap();
        s.procs.values().map(|p| (p.pid, p.name.clone())).collect()
    };
    let hung: Vec<&WinInfo> = app.util.wins.iter().filter(|w| w.hung && w.visible).collect();
    let picking = app.util.picking.map(|t| 3.0 - t.elapsed().as_secs_f32());
    let mut pick = false;
    title_bar(ui, "Windows", "Every open window, which process owns it and whether it responds", |ui| {
        let label = match picking {
            Some(s) => format!("Switch to the window… {:.0}", s.ceil()),
            None => "🎯 Pick a window".into(),
        };
        if ui.button(label).on_hover_text("Click, then switch to any window within 3 seconds; it is selected here").clicked() {
            pick = true;
        }
    });
    if pick {
        app.util.picking = Some(Instant::now());
    }
    if !hung.is_empty() {
        notice(ui, &format!("⚠ Not responding: {}", hung.iter().map(|w| format!("{} ({})", if w.title.is_empty() { &w.class } else { &w.title }, names.get(&w.pid).cloned().unwrap_or_default())).collect::<Vec<_>>().join(", ")), RED);
        ui.add_space(4.0);
    }
    ui.horizontal(|ui| {
        search_field(ui, &mut app.util.win_filter, "🔍 Title, class or process…", 260.0);
        if chip(ui, "Include hidden and untitled", PURPLE, app.util.win_all) {
            app.util.win_all = !app.util.win_all;
        }
    });
    let f = app.util.win_filter.trim().to_lowercase();
    let rows: Vec<WinInfo> = app
        .util
        .wins
        .iter()
        .filter(|w| app.util.win_all || (w.visible && !w.title.is_empty()))
        .filter(|w| f.is_empty() || w.title.to_lowercase().contains(&f) || w.class.to_lowercase().contains(&f) || names.get(&w.pid).map(|n| n.to_lowercase().contains(&f)).unwrap_or(false))
        .cloned()
        .collect();
    ui.label(RichText::new(format!("{} shown of {} top-level windows", rows.len(), app.util.wins.len())).color(c_dim()).size(11.5));
    let sel = app.util.win_sel;
    let mut act: Option<(WinInfo, u8)> = None;
    let scroll_to = rows.iter().position(|w| Some(w.hwnd) == sel && picking.is_none());
    let mut tb = TableBuilder::new(ui)
        .id_salt("wins")
        .striped(true)
        .resizable(true)
        .sense(Sense::click())
        .auto_shrink([false, false])
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::initial(330.0).clip(true))
        .column(Column::initial(170.0).clip(true))
        .column(Column::initial(60.0))
        .column(Column::initial(120.0))
        .column(Column::initial(110.0))
        .column(Column::initial(180.0).clip(true))
        .column(Column::remainder());
    if let Some(i) = scroll_to {
        tb = tb.scroll_to_row(i, Some(egui::Align::Center));
    }
    tb.header(22.0, |mut h| {
        for t in ["Title", "Process", "PID", "State", "Size", "Class", "Handle"] {
            h.col(|ui| {
                ui.label(RichText::new(t).size(12.0).color(c_dim()));
            });
        }
    })
    .body(|body| {
        body.rows(row_h(), rows.len(), |mut row| {
            let w = &rows[row.index()];
            row.set_selected(Some(w.hwnd) == sel);
            let (state, color) = if w.hung {
                ("Not responding", RED)
            } else if !w.visible {
                ("Hidden", c_dim())
            } else if w.minimized {
                ("Minimized", YELLOW)
            } else if w.maximized {
                ("Maximized", CYAN)
            } else {
                ("Normal", GREEN)
            };
            row.col(|ui| {
                ui.add(egui::Label::new(RichText::new(if w.title.is_empty() { "(no title)" } else { &w.title }).color(if w.title.is_empty() { c_dim() } else { c_text() })).truncate());
            });
            row.col(|ui| {
                ui.add(egui::Label::new(names.get(&w.pid).cloned().unwrap_or_else(|| "?".into())).truncate());
            });
            row.col(|ui| {
                ui.label(RichText::new(w.pid.to_string()).font(f_mono(11.5)));
            });
            row.col(|ui| {
                ui.label(RichText::new(state).color(ink(color)));
            });
            row.col(|ui| {
                ui.label(RichText::new(format!("{}×{}", w.rect.2, w.rect.3)).font(f_mono(11.5)).color(c_dim()));
            });
            row.col(|ui| {
                ui.add(egui::Label::new(RichText::new(&w.class).color(c_dim()).size(11.5)).truncate());
            });
            row.col(|ui| {
                ui.label(RichText::new(format!("0x{:X}{}", w.hwnd, if w.owned { " · owned" } else { "" })).font(f_mono(11.0)).color(c_dim()));
            });
            let r = row.response();
            if r.clicked() {
                app.util.win_sel = Some(w.hwnd);
            }
            if r.double_clicked() {
                act = Some((w.clone(), 1));
            }
            r.context_menu(|ui| {
                for (label, code) in [("⬆ Bring to front", 1u8), ("Minimize", 2), ("Maximize", 3), ("Restore", 4), ("✖ Close window", 5), ("🔍 Inspect process", 6)] {
                    if ui.button(label).clicked() {
                        act = Some((w.clone(), code));
                        ui.close_menu();
                    }
                }
                if ui.button(RichText::new("End process…").color(ink(RED))).clicked() {
                    act = Some((w.clone(), 7));
                    ui.close_menu();
                }
            });
        });
    });
    if let Some((w, code)) = act {
        let name = names.get(&w.pid).cloned().unwrap_or_default();
        let r = match code {
            1 => tools::window_action(w.hwnd, WinAction::Activate).map(|_| String::new()),
            2 => tools::window_action(w.hwnd, WinAction::Minimize).map(|_| String::new()),
            3 => tools::window_action(w.hwnd, WinAction::Maximize).map(|_| String::new()),
            4 => tools::window_action(w.hwnd, WinAction::Restore).map(|_| String::new()),
            5 => tools::window_action(w.hwnd, WinAction::Close).map(|_| format!("Asked \"{}\" to close", w.title)),
            6 => {
                app.procs.selected = Some(w.pid);
                app.page = Page::Processes;
                Ok(String::new())
            }
            _ => {
                app.confirm = Some(Confirm::Kill(w.pid, name));
                Ok(String::new())
            }
        };
        app.util.wins_at = None;
        match r {
            Ok(m) if !m.is_empty() => app.notify(m, false),
            Ok(_) => {}
            Err(e) => app.notify(e, true),
        }
    }
}

// ---------------------------------------------------------------- file & DLL finder

pub fn file_locks(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    title_bar(ui, "File & DLL finder", "Find which programs keep a file or folder in use, or which processes loaded a DLL", |_| {});
    // files dropped on the window go straight into the search
    let dropped: Option<String> = ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.as_ref().map(|p| p.to_string_lossy().to_string())));
    let mut run_lock = false;
    if let Some(p) = dropped {
        app.util.lock_path = p;
        run_lock = true;
    }
    let names: HashMap<u32, (String, String)> = {
        let s = app.shared.lock().unwrap();
        s.procs.values().map(|p| (p.pid, (p.name.clone(), p.st.path.clone()))).collect()
    };
    let mut kill: Option<(u32, String)> = None;
    let mut inspect: Option<u32> = None;
    let mut services = false;
    egui::ScrollArea::vertical().id_salt("locks").auto_shrink([false, false]).show(ui, |ui| {
        panel(ui, "🔒 Who is using this file?", "Type or paste a path, or drop a file or folder onto this window. Folders are checked file by file (up to 5,000 files).", |_| {}, |ui| {
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut app.util.lock_path).hint_text("C:\\path\\to\\file.docx  or a folder").desired_width((ui.available_width() - 120.0).max(200.0)));
                if (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) || ui.add_enabled(!app.util.lock_path.trim().is_empty(), egui::Button::new("🔍 Find")).clicked() {
                    run_lock = true;
                }
            });
            if run_lock {
                let path = app.util.lock_path.trim().trim_matches('"').to_string();
                app.util.locks = Job::default();
                app.util.locks.start(&ctx, move || {
                    let files = tools::files_for(&path, 5000);
                    let n = files.len();
                    tools::who_locks(&files).map(|l| (path, n, l))
                });
            }
            if !app.util.locks.started {
                ui.label(RichText::new("Typical use: Windows says \"the file is open in another program\" when you try to delete, move or rename it.").color(c_dim()).size(11.5));
                return;
            }
            if !job_status(ui, &app.util.locks) {
                return;
            }
            let Some((path, n, list)) = app.util.locks.take_ok() else { return };
            ui.add_space(4.0);
            if list.is_empty() {
                notice(ui, &format!("✔ Nothing is using {} ({} file{} checked). If Windows still refuses, the file may be protected or open by a program running as administrator — try the Admin view.", path, n, if n == 1 { "" } else { "s" }), GREEN);
                return;
            }
            ui.label(RichText::new(format!("{} program{} using {} ({} file{} checked):", list.len(), if list.len() == 1 { " is" } else { "s are" }, path, n, if n == 1 { "" } else { "s" })).strong());
            for l in &list {
                egui::Frame::none().fill(c_bg()).rounding(6.0).inner_margin(egui::Margin::symmetric(8.0, 5.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let exe = names.get(&l.pid).cloned().unwrap_or_default();
                        ui.label(RichText::new(if l.app.is_empty() { exe.0.clone() } else { l.app.clone() }).font(f_title(13.0)));
                        ui.label(RichText::new(format!("PID {}", l.pid)).font(f_mono(11.5)).color(c_dim()));
                        pill(ui, l.kind, if l.kind == "Service" { TEAL } else if l.kind.starts_with("Critical") { RED } else { BLUE });
                        if !l.service.is_empty() {
                            pill(ui, &format!("service {}", l.service), TEAL);
                        }
                        if !exe.1.is_empty() {
                            ui.add(egui::Label::new(RichText::new(&exe.1).color(c_dim()).size(11.0)).truncate());
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !l.kind.starts_with("Critical") && ui.button(RichText::new("End process…").color(ink(RED))).clicked() {
                                kill = Some((l.pid, if exe.0.is_empty() { l.app.clone() } else { exe.0.clone() }));
                            }
                            if !l.service.is_empty() && ui.button("Services ➡").clicked() {
                                services = true;
                            }
                            if ui.button("🔍 Inspect").clicked() {
                                inspect = Some(l.pid);
                            }
                        });
                    });
                });
                ui.add_space(3.0);
            }
            ui.label(RichText::new("Tip: closing the file in that program is safer than ending it — unsaved work in it would be lost.").color(c_dim()).size(11.5));
        });
        ui.add_space(10.0);
        panel(ui, "🔍 Which processes loaded a DLL?", "Searches the modules of every process you can read (all of them in the Admin view)", |_| {}, |ui| {
            let mut go = false;
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut app.util.dll_query).hint_text("e.g. d3d11.dll, nvwgf, \\Program Files\\Vendor\\").desired_width(320.0));
                if (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) || ui.add_enabled(app.util.dll_query.trim().len() >= 2, egui::Button::new("🔍 Search")).clicked() {
                    go = true;
                }
                if app.util.dlls.is_running() {
                    ui.spinner();
                }
            });
            if go {
                let q = app.util.dll_query.clone();
                let pids: Vec<(u32, String)> = names.iter().map(|(p, n)| (*p, n.0.clone())).collect();
                app.util.dlls = Job::default();
                app.util.dlls.start(&ctx, move || Ok(tools::find_module(&pids, &q)));
            }
            if !app.util.dlls.started || app.util.dlls.is_running() {
                return;
            }
            let Some(list) = app.util.dlls.take_ok() else { return };
            let procs: std::collections::HashSet<u32> = list.iter().map(|x| x.0).collect();
            ui.label(RichText::new(format!("{} matches in {} processes", list.len(), procs.len())).color(c_dim()));
            if !app.admin() {
                ui.label(RichText::new("🛡 Processes of other users and services are only searched in the Admin view.").color(ink(PURPLE)).size(11.5));
            }
            TableBuilder::new(ui)
                .id_salt("dll_hits")
                .striped(true)
                .resizable(true)
                .sense(Sense::click())
                .max_scroll_height(420.0)
                .auto_shrink([false, true])
                .column(Column::initial(200.0).clip(true))
                .column(Column::initial(70.0))
                .column(Column::remainder().clip(true))
                .header(20.0, |mut h| {
                    for t in ["Process", "PID", "Module"] {
                        h.col(|ui| {
                            ui.label(RichText::new(t).size(12.0).color(c_dim()));
                        });
                    }
                })
                .body(|body| {
                    body.rows(row_h(), list.len(), |mut row| {
                        let (pid, name, path) = &list[row.index()];
                        row.col(|ui| {
                            ui.add(egui::Label::new(name.as_str()).truncate());
                        });
                        row.col(|ui| {
                            ui.label(RichText::new(pid.to_string()).font(f_mono(11.5)));
                        });
                        row.col(|ui| {
                            ui.add(egui::Label::new(RichText::new(path).font(f_mono(11.5))).truncate());
                        });
                        if row.response().on_hover_text("Double-click to inspect the process").double_clicked() {
                            inspect = Some(*pid);
                        }
                    });
                });
        });
    });
    if let Some((pid, name)) = kill {
        app.confirm = Some(Confirm::Kill(pid, name));
    }
    if let Some(pid) = inspect {
        app.procs.selected = Some(pid);
        app.page = Page::Processes;
    }
    if services {
        app.page = Page::Services;
    }
}

// ---------------------------------------------------------------- crashes & reliability

fn kind_color(k: &str) -> Color32 {
    match k {
        "Blue screen" => RED,
        "Unexpected restart" | "Unexpected shutdown" => ORANGE,
        "App crash" => PINK,
        "App hang" => YELLOW,
        _ => BLUE,
    }
}

pub fn crashes(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let days = app.util.crash_days;
    app.util.crashes.ensure(&ctx, move || tools::crash_events(days));
    app.util.stability.ensure(&ctx, tools::stability_index);
    let mut d = app.util.crash_days;
    let mut refresh = false;
    title_bar(ui, "Crashes & reliability", "Blue screens, unexpected restarts, app crashes and hangs, crash dumps and Windows' stability index", |ui| {
        if ui.button("⟲ Refresh").clicked() {
            refresh = true;
        }
        if segmented(ui, &mut d, &[(7, "7 days"), (30, "30 days"), (90, "90 days")]) {
            refresh = true;
        }
    });
    app.util.crash_days = d;
    if refresh {
        app.util.crashes = Job::default();
        app.util.stability = Job::default();
        return;
    }
    if !job_status(ui, &app.util.crashes) {
        return;
    }
    let rows = app.util.crashes.take_ok().unwrap_or_default();
    let count = |k: &str| rows.iter().filter(|r| jstr(r, "Kind") == k).count();
    let kinds = ["Blue screen", "Unexpected restart", "Unexpected shutdown", "App crash", "App hang"];
    let dumps = tools::dump_files();
    let mut open_path: Option<String> = None;
    let mut open_folder: Option<String> = None;
    egui::ScrollArea::vertical().id_salt("crashes").auto_shrink([false, false]).show(ui, |ui| {
        ui.columns(5, |cols| {
            for (i, k) in kinds.iter().enumerate() {
                let n = count(k);
                let on = app.util.crash_kind == *k;
                let r = egui::Frame::none()
                    .fill(if on { wash(kind_color(k), 0.14) } else { c_card() })
                    .stroke(egui::Stroke::new(1.0, if on { kind_color(k) } else { c_border() }))
                    .rounding(look().rounding)
                    .inner_margin(egui::Margin::same(10.0))
                    .show(&mut cols[i], |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(*k).size(12.0).color(c_dim()));
                        ui.label(RichText::new(n.to_string()).font(f_mono(24.0)).color(if n > 0 { ink(kind_color(k)) } else { c_text() }));
                        ui.label(RichText::new(format!("last {d} days")).size(10.5).color(c_dim()));
                    });
                if r.response.interact(Sense::click()).on_hover_text("Click to show only these").clicked() {
                    app.util.crash_kind = if on { String::new() } else { k.to_string() };
                }
            }
        });
        ui.add_space(8.0);
        ui.columns(2, |cols| {
            // most crashing apps
            panel(&mut cols[0], "Apps that crash or hang most", "Counted from Application Error and Application Hang events", |_| {}, |ui| {
                let mut by_app: HashMap<String, (usize, usize)> = HashMap::new();
                for r in rows.iter().filter(|r| matches!(jstr(r, "Kind").as_str(), "App crash" | "App hang")) {
                    let a = jstr(r, "App");
                    let e = by_app.entry(if a.is_empty() { "(unknown)".into() } else { a }).or_default();
                    if jstr(r, "Kind") == "App crash" {
                        e.0 += 1;
                    } else {
                        e.1 += 1;
                    }
                }
                let mut v: Vec<_> = by_app.into_iter().collect();
                v.sort_by(|a, b| (b.1 .0 + b.1 .1).cmp(&(a.1 .0 + a.1 .1)));
                if v.is_empty() {
                    empty_state(ui, "✔", "No app crashes or hangs", "Nothing recorded in this period.");
                }
                let top = v.first().map(|x| x.1 .0 + x.1 .1).unwrap_or(1).max(1) as f32;
                for (a, (c, h)) in v.iter().take(10) {
                    ui.horizontal(|ui| {
                        fixed_label(ui, 180.0, RichText::new(a.as_str()).color(c_text()));
                        track(ui, (c + h) as f32 / top, PINK, (ui.available_width() - 140.0).max(40.0), 6.0);
                        ui.label(RichText::new(format!("{c} crash{} · {h} hang{}", if *c == 1 { "" } else { "es" }, if *h == 1 { "" } else { "s" })).font(f_mono(11.0)));
                    });
                }
            });
            // stability index
            panel(&mut cols[1], "Stability index", "Windows' own reliability score (1–10) per day, from Reliability Monitor", |_| {}, |ui| {
                if app.util.stability.is_running() && !app.util.stability.started {
                    ui.spinner();
                }
                match app.util.stability.take_ok() {
                    Some(v) if !v.is_empty() => {
                        let data: Vec<f32> = v.iter().map(|r| jf64(r, "Index") as f32).collect();
                        let last = data.last().copied().unwrap_or(0.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{last:.1}")).font(f_mono(26.0)).color(ink(if last >= 8.0 { GREEN } else if last >= 5.0 { YELLOW } else { RED })));
                            ui.label(RichText::new(format!("/ 10 on {}", jstr(v.last().unwrap(), "Day"))).color(c_dim()));
                        });
                        let series = [Series { data: data.clone(), color: GREEN, label: "Stability" }];
                        let mut spec = ChartSpec::new(&series, 110.0, TimeView::live(data.len().max(2)), &|x| format!("{x:.1}"));
                        spec.max = Some(10.0);
                        chart_ex(ui, &spec);
                        ui.label(RichText::new(format!("{} – {}", jstr(&v[0], "Day"), jstr(v.last().unwrap(), "Day"))).font(f_mono(10.5)).color(c_dim()));
                    }
                    Some(_) => empty_state(ui, "🕘", "No reliability data", "Windows keeps it only when the RAC scheduled task runs; it may be turned off on this PC."),
                    None => {
                        ui.spinner();
                    }
                }
            });
        });
        ui.add_space(8.0);
        let filt = app.util.crash_kind.clone();
        panel(ui, "Events", if filt.is_empty() { "Newest first" } else { "Filtered — click the card again to show all" }, |_| {}, |ui| {
            let list: Vec<&Value> = rows.iter().filter(|r| filt.is_empty() || jstr(r, "Kind") == filt).collect();
            if list.is_empty() {
                empty_state(ui, "✔", "Nothing recorded", "No crashes, hangs or unexpected shutdowns in this period.");
            }
            for r in list.iter().take(300) {
                let k = jstr(r, "Kind");
                ui.horizontal(|ui| {
                    ui.label(RichText::new(jstr(r, "Time")).font(f_mono(11.5)).color(c_dim()));
                    pill(ui, &k, kind_color(&k));
                    let app_n = jstr(r, "App");
                    if !app_n.is_empty() {
                        ui.label(RichText::new(&app_n).strong());
                        let m = jstr(r, "Module");
                        if !m.is_empty() {
                            ui.label(RichText::new(format!("in {m}")).color(c_dim()));
                        }
                        let c = jstr(r, "Code");
                        if !c.is_empty() {
                            ui.label(RichText::new(c).font(f_mono(11.0)).color(ink(ORANGE)));
                        }
                    } else {
                        ui.add(egui::Label::new(RichText::new(jstr(r, "Message")).size(12.0)).truncate()).on_hover_text(format!("{} (event {})", jstr(r, "Source"), jstr(r, "Id")));
                    }
                });
            }
        });
        ui.add_space(8.0);
        panel(ui, "Crash dump files", "Memory dumps Windows wrote after blue screens (open them with WinDbg to see the cause)", |ui| {
            if ui.small_button("📂 Minidump folder").clicked() {
                open_folder = Some(format!("{}\\Minidump", std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into())));
            }
        }, |ui| {
            if dumps.is_empty() {
                empty_state(ui, "✔", "No crash dumps", "None in the Minidump folder (reading it may need the Admin view).");
            }
            for f in &dumps {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(util::fmt_time(f.modified)).font(f_mono(11.5)).color(c_dim()));
                    ui.label(RichText::new(&f.path).font(f_mono(11.5)));
                    ui.label(RichText::new(fmt_bytes(f.size as f64)).color(c_dim()));
                    if ui.small_button("Show").clicked() {
                        open_path = Some(f.path.clone());
                    }
                });
            }
        });
    });
    if let Some(p) = open_path {
        crate::sys::open_file_location(&p);
    }
    if let Some(p) = open_folder {
        util::open_path(std::path::Path::new(&p));
    }
}
