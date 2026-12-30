//! Network monitor page (like the Network tab of Windows' Resource Monitor): processes with
//! traffic, their inbound and outbound connections, remote hosts, listening ports, name lookups
//! and a connection log.

use super::widgets::*;
use super::{App, Confirm, Page};
use crate::netinfo::{area, Verdict};
use crate::netmon::{service, Dir, Flow, Key, LogKind, Model, Monitor, Peer, ProcNet, Traffic};
use crate::tools;
use crate::util::{self, fmt_bytes};
use egui::{Color32, RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use std::cmp::Ordering as Ord_;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum NetTab {
    #[default]
    Connections,
    Hosts,
    Listening,
    Lookups,
    Log,
}

pub fn tab_from_name(n: &str) -> NetTab {
    match n {
        "hosts" => NetTab::Hosts,
        "listening" => NetTab::Listening,
        "dns" => NetTab::Lookups,
        "log" => NetTab::Log,
        _ => NetTab::Connections,
    }
}

pub struct NetUi {
    pub mon: Option<Monitor>,
    /// Only this process.
    pub sel: Option<u32>,
    /// The connection shown in the details window.
    pub flow: Option<Key>,
    pub filter: String,
    pub tab: NetTab,
    pub dir: Option<Dir>,
    pub hide_local: bool,
    pub hide_closed: bool,
    /// Column and descending, for each table.
    pub sort_procs: (usize, bool),
    pub sort_flows: (usize, bool),
    pub sort_hosts: (usize, bool),
}

impl Default for NetUi {
    fn default() -> Self {
        Self { mon: None, sel: None, flow: None, filter: String::new(), tab: NetTab::default(), dir: None, hide_local: false, hide_closed: false, sort_procs: (2, true), sort_flows: (6, true), sort_hosts: (4, true) }
    }
}

enum Act {
    Close((u32, u32, u32, u32), String),
    Inspect(u32),
    Kill(u32, String),
    Copy(String),
    Only(u32),
    Find(String),
    Details(Key),
}

/// Round-trip time: green is snappy, red is noticeable in everyday use.
fn latency_color(ms: u32) -> Color32 {
    match ms {
        0..=60 => GREEN,
        61..=150 => YELLOW,
        _ => RED,
    }
}

fn verdict_color(v: Verdict) -> Color32 {
    match v {
        Verdict::Blocked => GREEN,
        Verdict::Limited => BLUE,
        Verdict::Allowed => YELLOW,
        Verdict::Off => RED,
    }
}

fn bytes_or_dash(v: u64, measured: bool) -> String {
    if !measured { "–".into() } else if v == 0 { "0".into() } else { fmt_bytes(v as f64) }
}

fn rate_or_dash(v: f32, measured: bool) -> String {
    if !measured { "–".into() } else if v == 0.0 { "0".into() } else { net_rate(v as f64) }
}

fn dir_color(d: Dir) -> Color32 {
    match d {
        Dir::In => PURPLE,
        Dir::Out => CYAN,
    }
}

/// Clickable column titles; a second click turns the order round.
fn headers(h: &mut egui_extras::TableRow, titles: &[&str], text_cols: usize, sort: &mut (usize, bool)) {
    for (i, t) in titles.iter().enumerate() {
        h.col(|ui| {
            let on = sort.0 == i;
            let arrow = if !on { "" } else if sort.1 { " ⏷" } else { " ⏶" };
            let text = RichText::new(format!("{t}{arrow}")).size(12.0).color(if on { c_text() } else { c_dim() });
            if ui.add(egui::Label::new(text).sense(Sense::click()).truncate()).clicked() {
                *sort = if on { (i, !sort.1) } else { (i, i >= text_cols) };
            }
        });
    }
}

fn mono(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).font(f_mono(11.5)).color(color)).truncate());
}

fn plain(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).color(color)).truncate());
}

fn remote_text(m: &Model, r: &SocketAddr) -> String {
    match m.host(&r.ip()) {
        Some(h) => format!("{h}:{}", r.port()),
        None => r.to_string(),
    }
}

fn service_of(f: &Flow) -> &'static str {
    match (f.dir, f.key.tcp) {
        (Dir::In, true) => service(f.key.local.port()),
        _ => Some(service(f.key.remote.port())).filter(|s| !s.is_empty()).unwrap_or_else(|| service(f.key.local.port())),
    }
}

pub fn page(app: &mut App, ui: &mut Ui) {
    if app.net.mon.is_none() {
        app.net.mon = Some(Monitor::start(app.shared.clone(), ui.ctx().clone()));
    }
    let (model, paused_flag) = {
        let m = app.net.mon.as_ref().unwrap();
        (m.model.clone(), m.paused.clone())
    };
    let mut paused = paused_flag.load(Ordering::SeqCst);
    let (mut restart, mut elevate) = (false, false);
    title_bar(ui, "Network monitor", "What every process sends and receives, over which connections and in which direction", |ui| {
        ui.toggle_value(&mut paused, "⏸ Pause").on_hover_text("Freeze the page; counting goes on in the background");
        restart = ui.button("⟲ Reset").on_hover_text("Start all totals and the log from zero").clicked();
    });
    paused_flag.store(paused, Ordering::SeqCst);
    let m = model.lock().unwrap();
    let measured = m.no_traffic.is_none();
    if let Some(why) = &m.no_traffic {
        ui.horizontal(|ui| {
            if app.elevated {
                notice(ui, &format!("⚠ Traffic can't be measured: {why}"), RED);
            } else {
                elevate = ui.button("Restart as administrator").clicked();
                notice(ui, "🛡 Traffic amounts, latency, host names, DNS lookups and failed connections need administrator rights.", PURPLE);
            }
        });
        ui.add_space(4.0);
    }
    if m.ticks == 0 {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Reading connections…");
        });
        return;
    }
    let mut act: Option<Act> = None;

    // ---- totals and graph
    let live = || m.flows.values().filter(|f| f.closed.is_none() && f.key.tcp);
    let inbound = live().filter(|f| f.dir == Dir::In).count();
    let outbound = live().filter(|f| f.dir == Dir::Out).count();
    let sel_proc = app.net.sel.and_then(|p| m.procs.get(&p));
    if measured {
        let (title, t, rx, tx) = match sel_proc {
            Some(p) => (format!("{} (PID {})", p.name, p.pid), p.net.plus(p.local), &p.hist_rx, &p.hist_tx),
            None => ("All processes".to_string(), m.total, &m.hist_rx, &m.hist_tx),
        };
        let sub = if sel_proc.is_some() { "Including traffic within this PC" } else { "Traffic with other machines" };
        panel(ui, &title, sub, |_| {}, |ui| {
            stat_row(
                ui,
                &[
                    ("Receiving", net_rate(t.rx_rate as f64), ink(ORANGE)),
                    ("Sending", net_rate(t.tx_rate as f64), ink(CYAN)),
                    ("Received", fmt_bytes(t.rx as f64), c_text()),
                    ("Sent", fmt_bytes(t.tx as f64), c_text()),
                    ("Measuring for", util::fmt_dur((util::now_unix() - m.started).max(0) as u64), c_dim()),
                ],
            );
            chart(
                ui,
                &[Series { data: rx.to_vec(120), color: ORANGE, label: "Receiving" }, Series { data: tx.to_vec(120), color: CYAN, label: "Sending" }],
                90.0,
                None,
                120,
                &|v| net_rate(v as f64),
            );
        });
        ui.add_space(6.0);
    }
    ui.horizontal_wrapped(|ui| {
        pill(ui, &format!("{inbound} inbound"), PURPLE);
        pill(ui, &format!("{outbound} outbound"), CYAN);
        pill(ui, &format!("{} listening", m.listeners.iter().filter(|l| l.tcp).count()), BLUE);
        if m.lost > 0 {
            pill(ui, &format!("⚠ {} events lost", util::fmt_num(m.lost as u64)), YELLOW);
        }
        search_field(ui, &mut app.net.filter, "🔍 Process, host, address, port…", 240.0);
        if chip(ui, "Hide local-only", PURPLE, app.net.hide_local) {
            app.net.hide_local = !app.net.hide_local;
        }
        if let Some(p) = app.net.sel {
            let n = sel_proc.map(|p| p.name.clone()).unwrap_or_else(|| "process".into());
            if chip(ui, &format!("✖ Only {n} ({p})"), GREEN, true) {
                app.net.sel = None;
            }
        }
    });
    ui.add_space(4.0);

    // ---- filtering
    let q = app.net.filter.trim().to_lowercase();
    let name_of = |pid: u32| m.procs.get(&pid).map(|p| p.name.clone()).unwrap_or_else(|| if pid == 4 { "System".into() } else { "?".into() });
    // svchost.exe says little; the services inside it say more
    let full_name = |pid: u32| match m.procs.get(&pid) {
        Some(p) if !p.services.is_empty() && p.name.eq_ignore_ascii_case("svchost.exe") => format!("{} [{}]", p.name, p.services.join(", ")),
        _ => name_of(pid),
    };
    let hit = |pid: u32, addrs: &[SocketAddr]| {
        q.is_empty()
            || pid.to_string() == q
            || name_of(pid).to_lowercase().contains(&q)
            || m.procs.get(&pid).map(|p| p.services.iter().any(|s| s.to_lowercase().contains(&q))).unwrap_or(false)
            || addrs.iter().any(|a| a.to_string().contains(&q) || m.host(&a.ip()).map(|h| h.to_lowercase().contains(&q)).unwrap_or(false))
    };

    // ---- processes
    let hide_local = app.net.hide_local;
    let traffic = |p: &ProcNet| if hide_local { p.net } else { p.net.plus(p.local) };
    let mut per: HashMap<u32, (usize, usize, bool)> = HashMap::new(); // inbound, outbound, matches
    for f in m.flows.values() {
        if hide_local && f.local_only() {
            continue;
        }
        let e = per.entry(f.key.pid).or_default();
        if f.closed.is_none() {
            match f.dir {
                Dir::In => e.0 += 1,
                Dir::Out => e.1 += 1,
            }
        }
        e.2 |= hit(f.key.pid, &[f.key.local, f.key.remote]);
    }
    let mut procs: Vec<(&ProcNet, Traffic, usize, usize)> = m
        .procs
        .values()
        .map(|p| {
            let (i, o, matches) = per.get(&p.pid).copied().unwrap_or_default();
            (p, traffic(p), i, o, matches)
        })
        .filter(|(p, t, i, o, matches)| (t.rx + t.tx > 0 || i + o > 0) && (*matches || hit(p.pid, &[])))
        .map(|(p, t, i, o, _)| (p, t, i, o))
        .collect();
    let (sc, desc) = app.net.sort_procs;
    procs.sort_by(|a, b| {
        let o = match sc {
            0 => a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase()),
            1 => a.0.pid.cmp(&b.0.pid),
            // without traffic figures, order by connections
            2 if !measured => (a.2 + a.3).cmp(&(b.2 + b.3)),
            2 => a.1.rx_rate.total_cmp(&b.1.rx_rate).then((a.1.rx + a.1.tx).cmp(&(b.1.rx + b.1.tx))),
            3 => a.1.tx_rate.total_cmp(&b.1.tx_rate),
            4 => a.1.rx.cmp(&b.1.rx),
            5 => a.1.tx.cmp(&b.1.tx),
            6 => a.2.cmp(&b.2),
            _ => a.3.cmp(&b.3),
        };
        if desc { o.reverse() } else { o }.then_with(|| a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase())).then(a.0.pid.cmp(&b.0.pid))
    });
    section_label(ui, &format!("Processes with network activity ({}) · click one to see only its connections", procs.len()));
    let mut sort = app.net.sort_procs;
    let sel = app.net.sel;
    let list_h = (ui.available_height() * 0.36).max(110.0);
    ui.push_id("net_procs", |ui| {
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .sense(Sense::click())
            .auto_shrink([false, true])
            .max_scroll_height(list_h)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::initial(220.0).clip(true))
            .column(Column::initial(70.0))
            .columns(Column::initial(110.0).clip(true), 4)
            .columns(Column::initial(80.0).clip(true), 2)
            .column(Column::remainder().clip(true))
            .header(22.0, |mut h| {
                headers(&mut h, &["Process", "PID", "Receiving", "Sending", "Received", "Sent", "Inbound", "Outbound"], 1, &mut sort);
                h.col(|ui| {
                    ui.label(RichText::new("Path").size(12.0).color(c_dim()));
                });
            })
            .body(|body| {
                body.rows(row_h(), procs.len(), |mut row| {
                    let (p, t, i, o) = &procs[row.index()];
                    row.set_selected(sel == Some(p.pid));
                    row.col(|ui| plain(ui, if p.alive { full_name(p.pid) } else { format!("{} (ended)", p.name) }, if p.alive { c_text() } else { c_dim() }));
                    row.col(|ui| mono(ui, p.pid.to_string(), c_text()));
                    row.col(|ui| mono(ui, rate_or_dash(t.rx_rate, measured), if t.rx_rate > 0.0 { ink(ORANGE) } else { c_dim() }));
                    row.col(|ui| mono(ui, rate_or_dash(t.tx_rate, measured), if t.tx_rate > 0.0 { ink(CYAN) } else { c_dim() }));
                    row.col(|ui| mono(ui, bytes_or_dash(t.rx, measured), c_text()));
                    row.col(|ui| mono(ui, bytes_or_dash(t.tx, measured), c_text()));
                    row.col(|ui| mono(ui, i.to_string(), if *i > 0 { ink(PURPLE) } else { c_dim() }));
                    row.col(|ui| mono(ui, o.to_string(), if *o > 0 { ink(CYAN) } else { c_dim() }));
                    row.col(|ui| plain(ui, p.path.clone(), c_dim()));
                    let r = row.response();
                    if r.clicked() {
                        act = Some(Act::Only(p.pid));
                    }
                    r.context_menu(|ui| {
                        if ui.button("🔍 Inspect process").clicked() {
                            act = Some(Act::Inspect(p.pid));
                            ui.close_menu();
                        }
                        if ui.add_enabled(p.alive, egui::Button::new(RichText::new("End process…").color(ink(RED)))).clicked() {
                            act = Some(Act::Kill(p.pid, p.name.clone()));
                            ui.close_menu();
                        }
                    });
                });
            });
    });
    app.net.sort_procs = sort;
    ui.add_space(8.0);

    // ---- details
    let mut copy = false;
    ui.horizontal_wrapped(|ui| {
        segmented(ui, &mut app.net.tab, &[(NetTab::Connections, "Connections"), (NetTab::Hosts, "Remote hosts"), (NetTab::Listening, "Listening ports"), (NetTab::Lookups, "DNS lookups"), (NetTab::Log, "Connection log")]);
        if matches!(app.net.tab, NetTab::Connections | NetTab::Log) {
            segmented(ui, &mut app.net.dir, &[(None, "Both directions"), (Some(Dir::In), "Inbound"), (Some(Dir::Out), "Outbound")]);
        }
        if app.net.tab == NetTab::Connections && chip(ui, "Hide closed", YELLOW, app.net.hide_closed) {
            app.net.hide_closed = !app.net.hide_closed;
        }
        copy = ui.button("📋 Copy list").on_hover_text("Copy the rows shown, ready to paste into a spreadsheet").clicked();
    });
    let dir = app.net.dir;
    match app.net.tab {
        NetTab::Connections => {
            let mut rows: Vec<&Flow> = m
                .flows
                .values()
                .filter(|f| sel.map(|p| f.key.pid == p).unwrap_or(true))
                .filter(|f| dir.map(|d| f.dir == d).unwrap_or(true))
                .filter(|f| !(hide_local && f.local_only()) && !(app.net.hide_closed && f.closed.is_some()))
                .filter(|f| hit(f.key.pid, &[f.key.local, f.key.remote]))
                .collect();
            let (sc, desc) = app.net.sort_flows;
            let names: HashMap<u32, String> = rows.iter().map(|f| (f.key.pid, name_of(f.key.pid).to_lowercase())).collect();
            rows.sort_by(|a, b| {
                let o = match sc {
                    0 => names[&a.key.pid].cmp(&names[&b.key.pid]),
                    1 => a.dir.label().cmp(b.dir.label()),
                    2 => b.key.tcp.cmp(&a.key.tcp),
                    3 => a.key.local.cmp(&b.key.local),
                    4 => remote_text(&m, &a.key.remote).cmp(&remote_text(&m, &b.key.remote)),
                    5 => a.state.cmp(b.state),
                    6 if !measured => Ord_::Equal,
                    6 => a.traffic.rate().total_cmp(&b.traffic.rate()).then((a.traffic.rx + a.traffic.tx).cmp(&(b.traffic.rx + b.traffic.tx))),
                    7 => a.traffic.tx_rate.total_cmp(&b.traffic.tx_rate),
                    8 => a.traffic.rx.cmp(&b.traffic.rx),
                    9 => a.traffic.tx.cmp(&b.traffic.tx),
                    10 => a.path.map(|p| p.rtt).cmp(&b.path.map(|p| p.rtt)),
                    _ => a.retrans.cmp(&b.retrans),
                };
                if desc { o.reverse() } else { o }.then_with(|| names[&a.key.pid].cmp(&names[&b.key.pid])).then(a.key.cmp(&b.key))
            });
            if copy {
                let mut t = String::from("Process\tPID\tDirection\tProtocol\tLocal\tRemote\tHost\tState\tReceived\tSent\tRetransmits\tLatency ms\n");
                for f in &rows {
                    let amount = |v: u64| if measured { v.to_string() } else { String::new() };
                    t += &format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", name_of(f.key.pid), f.key.pid, f.dir.label(), if f.key.tcp { "TCP" } else { "UDP" }, f.key.local, f.key.remote, m.host(&f.key.remote.ip()).unwrap_or(""), f.state, amount(f.traffic.rx), amount(f.traffic.tx), amount(f.retrans as u64), f.path.map(|p| p.rtt.to_string()).unwrap_or_default());
                }
                act = Some(Act::Copy(t));
            }
            if rows.is_empty() {
                empty_state(ui, "🔀", "No matching connections", "Nothing is connected right now, or the filters hide it.");
            } else {
                let mut sort = app.net.sort_flows;
                let admin = app.admin();
                ui.push_id("net_flows", |ui| {
                    TableBuilder::new(ui)
                        .striped(true)
                        .resizable(true)
                        .sense(Sense::click())
                        .auto_shrink([false, false])
                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                        .column(Column::initial(150.0).clip(true))
                        .column(Column::initial(75.0).clip(true))
                        .column(Column::initial(95.0).clip(true))
                        .column(Column::initial(145.0).clip(true))
                        .column(Column::initial(180.0).clip(true))
                        .column(Column::initial(80.0).clip(true))
                        .columns(Column::initial(78.0).clip(true), 4)
                        .column(Column::initial(62.0).clip(true))
                        .column(Column::remainder().clip(true))
                        .header(22.0, |mut h| {
                            headers(&mut h, &["Process", "Direction", "Protocol", "Local", "Remote", "State", "Receiving", "Sending", "Received", "Sent", "Latency", "Resent"], 6, &mut sort);
                        })
                        .body(|body| {
                            let now = util::now_unix();
                            body.rows(row_h(), rows.len(), |mut row| {
                                let f = rows[row.index()];
                                let name = name_of(f.key.pid);
                                let gone = f.closed.is_some();
                                row.set_selected(app.net.flow == Some(f.key));
                                let fresh = f.key.tcp && !gone && f.first_seen > m.started + 2 && now - f.first_seen < 4;
                                let tint = if gone { wash(RED, 0.12) } else if fresh { wash(GREEN, 0.20) } else { Color32::TRANSPARENT };
                                let text = if gone { c_dim() } else { c_text() };
                                let mut cell = |add: &mut dyn FnMut(&mut Ui)| {
                                    row.col(|ui| {
                                        if tint != Color32::TRANSPARENT {
                                            ui.painter().rect_filled(ui.max_rect().expand2(egui::vec2(4.0, 1.0)), 0.0, tint);
                                        }
                                        add(ui);
                                    });
                                };
                                cell(&mut |ui| {
                                    ui.add(egui::Label::new(RichText::new(format!("{} ({})", full_name(f.key.pid), f.key.pid)).color(text)).truncate());
                                });
                                cell(&mut |ui| plain(ui, f.dir.label(), ink(dir_color(f.dir))));
                                cell(&mut |ui| {
                                    let s = service_of(f);
                                    let p = if f.key.tcp { "TCP" } else { "UDP" };
                                    plain(ui, if s.is_empty() { p.to_string() } else { format!("{p} · {s}") }, text)
                                });
                                cell(&mut |ui| mono(ui, f.key.local.to_string(), text));
                                cell(&mut |ui| {
                                    ui.add(egui::Label::new(RichText::new(remote_text(&m, &f.key.remote)).font(f_mono(11.5)).color(text)).truncate()).on_hover_text(f.key.remote.to_string());
                                });
                                cell(&mut |ui| plain(ui, if f.key.tcp { f.state } else { "–" }, ink(if gone { RED } else if f.state == "Established" { GREEN } else { YELLOW })));
                                cell(&mut |ui| mono(ui, rate_or_dash(f.traffic.rx_rate, measured), if f.traffic.rx_rate > 0.0 { ink(ORANGE) } else { c_dim() }));
                                cell(&mut |ui| mono(ui, rate_or_dash(f.traffic.tx_rate, measured), if f.traffic.tx_rate > 0.0 { ink(CYAN) } else { c_dim() }));
                                cell(&mut |ui| mono(ui, bytes_or_dash(f.traffic.rx, measured), text));
                                cell(&mut |ui| mono(ui, bytes_or_dash(f.traffic.tx, measured), text));
                                cell(&mut |ui| match f.path {
                                    Some(p) => mono(ui, format!("{} ms", p.rtt), if gone { c_dim() } else { ink(latency_color(p.rtt)) }),
                                    None => mono(ui, "–", c_dim()),
                                });
                                cell(&mut |ui| mono(ui, if measured && f.key.tcp { f.retrans.to_string() } else { "–".into() }, if f.retrans > 0 { ink(YELLOW) } else { c_dim() }));
                                let resp = row.response();
                                if resp.clicked() {
                                    act = Some(Act::Details(f.key));
                                }
                                resp.context_menu(|ui| {
                                    ui.label(RichText::new(format!("{name} ➡ {}", f.key.remote)).strong());
                                    ui.separator();
                                    if ui.button("Details").clicked() {
                                        act = Some(Act::Details(f.key));
                                        ui.close_menu();
                                    }
                                    if ui.button("Only this process").clicked() {
                                        act = Some(Act::Only(f.key.pid));
                                        ui.close_menu();
                                    }
                                    if ui.button("🔍 Inspect process").clicked() {
                                        act = Some(Act::Inspect(f.key.pid));
                                        ui.close_menu();
                                    }
                                    if ui.button("📋 Copy remote address").clicked() {
                                        act = Some(Act::Copy(f.key.remote.to_string()));
                                        ui.close_menu();
                                    }
                                    let why = if f.raw.is_none() { "Only open IPv4 TCP connections can be closed" } else { "Needs the Admin view" };
                                    if ui.add_enabled(f.raw.is_some() && admin, egui::Button::new("✖ Close connection")).on_disabled_hover_text(why).clicked() {
                                        act = f.raw.map(|r| Act::Close(r, format!("{} ➡ {}", f.key.local, f.key.remote)));
                                        ui.close_menu();
                                    }
                                    if ui.button(RichText::new("End process…").color(ink(RED))).clicked() {
                                        act = Some(Act::Kill(f.key.pid, name.clone()));
                                        ui.close_menu();
                                    }
                                });
                            });
                        });
                });
                app.net.sort_flows = sort;
            }
        }
        NetTab::Listening => {
            let mut rows: Vec<_> = m.listeners.iter().filter(|l| sel.map(|p| l.pid == p).unwrap_or(true) && !(hide_local && l.local.ip().is_loopback()) && hit(l.pid, &[l.local])).collect();
            rows.sort_by_key(|l| (!l.tcp, l.local.port(), l.local.ip(), l.pid));
            let reach = |a: &SocketAddr| {
                if a.ip().is_loopback() {
                    "This PC only".to_string()
                } else if a.ip().is_unspecified() {
                    "Any adapter".to_string()
                } else {
                    m.adapters.get(&a.ip()).cloned().unwrap_or_else(|| "One address".into())
                }
            };
            let firewall = |l: &crate::netmon::Listener| match (&l.firewall, &m.firewall) {
                (Some((v, why)), _) => (v.label().to_string(), why.clone(), verdict_color(*v)),
                _ if l.local.ip().is_loopback() => ("Not reachable from outside".into(), String::new(), GREEN),
                (None, Some(Err(e))) => ("Unknown".into(), e.clone(), c_dim()),
                _ => ("Reading rules…".into(), String::new(), c_dim()),
            };
            ui.label(RichText::new("What Windows Firewall does with connections from other machines. Another firewall or your router may still block them.").color(c_dim()).size(11.5));
            if copy {
                let mut t = String::from("Process\tPID\tProtocol\tAddress\tPort\tFirewall\tRule\n");
                for l in &rows {
                    let fw = firewall(l);
                    t += &format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\n", name_of(l.pid), l.pid, if l.tcp { "TCP" } else { "UDP" }, l.local.ip(), l.local.port(), fw.0, fw.1);
                }
                act = Some(Act::Copy(t));
            }
            ui.push_id("net_listen", |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .auto_shrink([false, false])
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::initial(80.0))
                    .column(Column::initial(130.0).clip(true))
                    .column(Column::initial(260.0).clip(true))
                    .column(Column::initial(200.0).clip(true))
                    .column(Column::initial(150.0).clip(true))
                    .column(Column::initial(170.0).clip(true))
                    .column(Column::remainder().clip(true))
                    .header(22.0, |mut h| {
                        for t in ["Port", "Protocol", "Process", "Address", "Adapter", "Firewall", "Rule"] {
                            h.col(|ui| {
                                ui.label(RichText::new(t).size(12.0).color(c_dim()));
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(row_h(), rows.len(), |mut row| {
                            let l = rows[row.index()];
                            let s = service(l.local.port());
                            let p = if l.tcp { "TCP" } else { "UDP" };
                            row.col(|ui| mono(ui, l.local.port().to_string(), c_text()));
                            row.col(|ui| plain(ui, if s.is_empty() { p.to_string() } else { format!("{p} · {s}") }, c_text()));
                            row.col(|ui| plain(ui, format!("{} ({})", full_name(l.pid), l.pid), c_text()));
                            row.col(|ui| mono(ui, l.local.ip().to_string(), c_text()));
                            row.col(|ui| plain(ui, reach(&l.local), c_text()));
                            let (t, why, c) = firewall(l);
                            row.col(|ui| plain(ui, t, if c == c_dim() { c } else { ink(c) }));
                            row.col(|ui| plain(ui, why, c_dim()));
                        });
                    });
            });
        }
        NetTab::Hosts => {
            let mut rows: Vec<(&IpAddr, &Peer)> = m
                .peers
                .iter()
                .filter(|(_, p)| sel.map(|s| p.pids.contains(&s)).unwrap_or(true))
                .filter(|(ip, p)| {
                    q.is_empty() || ip.to_string().contains(&q) || m.host(ip).map(|h| h.to_lowercase().contains(&q)).unwrap_or(false) || p.pids.iter().any(|x| hit(*x, &[]))
                })
                .collect();
            let host = |ip: &IpAddr| m.host(ip).unwrap_or("").to_string();
            let who = |p: &Peer| {
                let mut v: Vec<String> = p.pids.iter().map(|x| name_of(*x)).collect();
                v.sort();
                v.dedup();
                v.join(", ")
            };
            let (sc, desc) = app.net.sort_hosts;
            rows.sort_by(|a, b| {
                let o = match sc {
                    0 => host(a.0).cmp(&host(b.0)),
                    1 => a.0.cmp(b.0),
                    2 => area(a.0).cmp(area(b.0)),
                    3 => who(a.1).cmp(&who(b.1)),
                    4 => a.1.open.cmp(&b.1.open),
                    5 => a.1.traffic.rx_rate.total_cmp(&b.1.traffic.rx_rate),
                    6 => a.1.traffic.tx_rate.total_cmp(&b.1.traffic.tx_rate),
                    7 => a.1.traffic.rx.cmp(&b.1.traffic.rx),
                    _ => a.1.traffic.tx.cmp(&b.1.traffic.tx),
                };
                if desc { o.reverse() } else { o }.then(a.0.cmp(b.0))
            });
            if copy {
                let mut t = String::from("Host\tAddress\tWhere\tProcesses\tConnections\tReceived\tSent\tFirst seen\tLast active\n");
                for (ip, p) in &rows {
                    let amount = |v: u64| if measured { v.to_string() } else { String::new() };
                    t += &format!("{}\t{ip}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", host(ip), area(ip), who(p), p.open, amount(p.traffic.rx), amount(p.traffic.tx), util::fmt_time(p.first_seen), util::fmt_time(p.last_active));
                }
                act = Some(Act::Copy(t));
            }
            if sel.is_some() {
                ui.label(RichText::new("Hosts this process talked to; amounts include other processes using the same host.").color(c_dim()).size(11.5));
            }
            if rows.is_empty() {
                empty_state(ui, "🌐", "No remote hosts", "No other machine has been contacted, or the filters hide it.");
            } else {
                let mut sort = app.net.sort_hosts;
                ui.push_id("net_hosts", |ui| {
                    TableBuilder::new(ui)
                        .striped(true)
                        .resizable(true)
                        .sense(Sense::click())
                        .auto_shrink([false, false])
                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                        .column(Column::initial(230.0).clip(true))
                        .column(Column::initial(170.0).clip(true))
                        .column(Column::initial(105.0).clip(true))
                        .column(Column::initial(200.0).clip(true))
                        .column(Column::initial(85.0).clip(true))
                        .columns(Column::initial(85.0).clip(true), 3)
                        .column(Column::remainder().clip(true))
                        .header(22.0, |mut h| headers(&mut h, &["Host", "Address", "Where", "Processes", "Connections", "Receiving", "Sending", "Received", "Sent"], 4, &mut sort))
                        .body(|body| {
                            body.rows(row_h(), rows.len(), |mut row| {
                                let (ip, p) = rows[row.index()];
                                let text = if p.open > 0 { c_text() } else { c_dim() };
                                let t = &p.traffic;
                                row.col(|ui| plain(ui, m.host(ip).unwrap_or("–"), text));
                                row.col(|ui| mono(ui, ip.to_string(), text));
                                row.col(|ui| plain(ui, area(ip), text));
                                row.col(|ui| plain(ui, who(p), text));
                                row.col(|ui| mono(ui, p.open.to_string(), text));
                                row.col(|ui| mono(ui, rate_or_dash(t.rx_rate, measured), if t.rx_rate > 0.0 { ink(ORANGE) } else { c_dim() }));
                                row.col(|ui| mono(ui, rate_or_dash(t.tx_rate, measured), if t.tx_rate > 0.0 { ink(CYAN) } else { c_dim() }));
                                row.col(|ui| mono(ui, bytes_or_dash(t.rx, measured), text));
                                row.col(|ui| mono(ui, bytes_or_dash(t.tx, measured), text));
                                let resp = row.response().on_hover_text("Click to see its connections");
                                if resp.clicked() {
                                    act = Some(Act::Find(ip.to_string()));
                                }
                            });
                        });
                });
                app.net.sort_hosts = sort;
            }
        }
        NetTab::Lookups => {
            let rows: Vec<_> = m
                .lookups
                .iter()
                .rev()
                .filter(|l| sel.map(|p| l.pid == p).unwrap_or(true))
                .filter(|l| q.is_empty() || l.host.to_lowercase().contains(&q) || l.process.to_lowercase().contains(&q) || l.pid.to_string() == q || l.ips.iter().any(|i| i.to_string().contains(&q)))
                .collect();
            let answers = |l: &crate::netmon::Lookup| l.ips.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
            if copy {
                let mut t = String::from("Time\tProcess\tPID\tName\tType\tResult\tAnswers\n");
                for l in &rows {
                    t += &format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\n", util::fmt_time(l.time), l.process, l.pid, l.host, l.kind_name(), l.result(), answers(l));
                }
                act = Some(Act::Copy(t));
            }
            if rows.is_empty() {
                empty_state(ui, "🌐", "No lookups yet", if measured { "Names that programs look up through Windows from now on appear here. Browsers with their own secure DNS don't use it." } else { "Seeing name lookups needs administrator rights." });
            } else {
                ui.push_id("net_dns", |ui| {
                    TableBuilder::new(ui)
                        .striped(true)
                        .resizable(true)
                        .auto_shrink([false, false])
                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                        .column(Column::initial(80.0))
                        .column(Column::initial(200.0).clip(true))
                        .column(Column::initial(300.0).clip(true))
                        .column(Column::initial(60.0))
                        .column(Column::initial(150.0).clip(true))
                        .column(Column::remainder().clip(true))
                        .header(22.0, |mut h| {
                            for t in ["Time", "Process", "Name", "Type", "Result", "Answers"] {
                                h.col(|ui| {
                                    ui.label(RichText::new(t).size(12.0).color(c_dim()));
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(row_h(), rows.len(), |mut row| {
                                let l = rows[row.index()];
                                row.col(|ui| mono(ui, util::fmt_clock(l.time), c_dim()));
                                row.col(|ui| plain(ui, format!("{} ({})", l.process, l.pid), c_text()));
                                row.col(|ui| plain(ui, l.host.clone(), c_text()));
                                row.col(|ui| plain(ui, l.kind_name(), c_dim()));
                                row.col(|ui| plain(ui, l.result(), ink(if l.status == 0 { GREEN } else { YELLOW })));
                                row.col(|ui| mono(ui, answers(l), c_text()));
                            });
                        });
                });
            }
        }
        NetTab::Log => {
            let rows: Vec<_> = m
                .log
                .iter()
                .rev()
                .filter(|e| sel.map(|p| e.pid == p).unwrap_or(true))
                .filter(|e| dir.map(|d| e.flow.map(|f| f.1 == d).unwrap_or(false)).unwrap_or(true))
                .filter(|e| match &e.flow {
                    Some((k, _)) => !(hide_local && (k.remote.ip().is_loopback() || k.local.ip() == k.remote.ip())) && hit(e.pid, &[k.local, k.remote]),
                    None => hit(e.pid, &[]),
                })
                .collect();
            let kind = |k: LogKind| match k {
                LogKind::Opened => ("Opened", GREEN),
                LogKind::Closed => ("Closed", c_dim()),
                LogKind::Failed => ("Failed", RED),
            };
            let detail = |e: &crate::netmon::LogEntry| match (&e.flow, e.kind) {
                (Some(_), LogKind::Closed) if measured => format!("received {}, sent {}{}{}", fmt_bytes(e.rx as f64), fmt_bytes(e.tx as f64), if e.note.is_empty() { "" } else { " · " }, e.note),
                _ => e.note.clone(),
            };
            if copy {
                let mut t = String::from("Time\tEvent\tProcess\tPID\tDirection\tLocal\tRemote\tHost\tDetails\n");
                for e in &rows {
                    let (l, r, h, d) = match &e.flow {
                        Some((k, d)) => (k.local.to_string(), k.remote.to_string(), m.host(&k.remote.ip()).unwrap_or("").to_string(), d.label()),
                        None => Default::default(),
                    };
                    t += &format!("{}\t{}\t{}\t{}\t{d}\t{l}\t{r}\t{h}\t{}\n", util::fmt_time(e.time), kind(e.kind).0, e.name, e.pid, detail(e));
                }
                act = Some(Act::Copy(t));
            }
            if rows.is_empty() {
                empty_state(ui, "📜", "Nothing logged yet", "TCP connections opened or closed from now on appear here.");
            } else {
                ui.push_id("net_log", |ui| {
                    TableBuilder::new(ui)
                        .striped(true)
                        .resizable(true)
                        .auto_shrink([false, false])
                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                        .column(Column::initial(80.0))
                        .column(Column::initial(70.0))
                        .column(Column::initial(200.0).clip(true))
                        .column(Column::initial(80.0))
                        .column(Column::initial(180.0).clip(true))
                        .column(Column::initial(270.0).clip(true))
                        .column(Column::remainder().clip(true))
                        .header(22.0, |mut h| {
                            for t in ["Time", "Event", "Process", "Direction", "Local", "Remote", "Details"] {
                                h.col(|ui| {
                                    ui.label(RichText::new(t).size(12.0).color(c_dim()));
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(row_h(), rows.len(), |mut row| {
                                let e = rows[row.index()];
                                let (t, c) = kind(e.kind);
                                row.col(|ui| mono(ui, util::fmt_clock(e.time), c_dim()));
                                row.col(|ui| plain(ui, t, ink(c)));
                                row.col(|ui| plain(ui, format!("{} ({})", e.name, e.pid), c_text()));
                                row.col(|ui| {
                                    if let Some((_, d)) = e.flow {
                                        plain(ui, d.label(), ink(dir_color(d)));
                                    }
                                });
                                row.col(|ui| mono(ui, e.flow.map(|f| f.0.local.to_string()).unwrap_or_default(), c_text()));
                                row.col(|ui| mono(ui, e.flow.map(|f| remote_text(&m, &f.0.remote)).unwrap_or_default(), c_text()));
                                row.col(|ui| plain(ui, detail(e), c_dim()));
                            });
                        });
                });
            }
        }
    }
    if let Some(k) = app.net.flow {
        let mut open = true;
        match m.flows.get(&k) {
            Some(f) => details(ui, &m, f, &full_name(k.pid), measured, &mut open),
            None => open = false, // closed a while ago
        }
        if !open {
            app.net.flow = None;
        }
    }
    drop(procs);
    drop(m);

    match act {
        Some(Act::Close(raw, what)) => {
            let r = tools::close_tcp(raw).map(|_| format!("Closed {what}"));
            app.result(r);
        }
        Some(Act::Inspect(pid)) => {
            app.procs.selected = Some(pid);
            app.page = Page::Processes;
        }
        Some(Act::Kill(pid, name)) => app.confirm = Some(Confirm::Kill(pid, name)),
        Some(Act::Copy(t)) => {
            ui.ctx().copy_text(t);
            app.notify("Copied", false);
        }
        Some(Act::Details(k)) => app.net.flow = if app.net.flow == Some(k) { None } else { Some(k) },
        Some(Act::Find(t)) => {
            app.net.filter = t;
            app.net.tab = NetTab::Connections;
        }
        Some(Act::Only(pid)) => app.net.sel = if app.net.sel == Some(pid) { None } else { Some(pid) },
        None => {}
    }
    if restart {
        app.net.mon = None; // the next frame starts a new one
    }
    if elevate {
        app.request_admin();
    }
}

/// Everything known about one connection.
fn details(ui: &Ui, m: &Model, f: &Flow, name: &str, measured: bool, open: &mut bool) {
    let k = &f.key;
    let now = util::now_unix();
    egui::Window::new("Connection details").open(open).default_width(430.0).resizable(true).collapsible(true).pivot(egui::Align2::RIGHT_BOTTOM).default_pos(ui.ctx().screen_rect().right_bottom() - egui::vec2(24.0, 40.0)).show(ui.ctx(), |ui| {
        ui.label(RichText::new(format!("{name} {} {}", if f.dir == Dir::Out { "➡" } else { "⬅" }, remote_text(m, &k.remote))).strong());
        ui.add_space(4.0);
        if measured {
            chart(
                ui,
                &[Series { data: f.hist_rx.to_vec(120), color: ORANGE, label: "Receiving" }, Series { data: f.hist_tx.to_vec(120), color: CYAN, label: "Sending" }],
                80.0,
                None,
                120,
                &|v| net_rate(v as f64),
            );
        }
        let s = service_of(f);
        let mut rows: Vec<(&str, String)> = vec![
            ("Process", format!("{name} (PID {})", k.pid)),
            ("Path", m.procs.get(&k.pid).map(|p| p.path.clone()).unwrap_or_default()),
            ("Direction", f.dir.label().into()),
            ("Protocol", format!("{}{}", if k.tcp { "TCP" } else { "UDP" }, if s.is_empty() { String::new() } else { format!(", usually {s}") })),
            ("Remote", format!("{} ({})", k.remote, area(&k.remote.ip()))),
            ("Host name", m.host(&k.remote.ip()).unwrap_or("not seen").into()),
            ("Local", k.local.to_string()),
            ("Adapter", m.adapters.get(&k.local.ip()).cloned().unwrap_or_else(|| "–".into())),
            ("First seen", format!("{} ({} ago)", util::fmt_clock(f.first_seen), util::fmt_dur((now - f.first_seen).max(0) as u64))),
        ];
        if k.tcp {
            rows.push(("State", if f.reason.is_empty() { f.state.into() } else { format!("{}, {}", f.state, f.reason) }));
        }
        if measured {
            rows.push(("Received / sent", format!("{} / {}", fmt_bytes(f.traffic.rx as f64), fmt_bytes(f.traffic.tx as f64))));
            rows.push(("Last traffic", format!("{} ago", util::fmt_dur((now - f.last_active).max(0) as u64))));
            if k.tcp {
                rows.push(("Resent segments", f.retrans.to_string()));
            }
        }
        if let Some(p) = f.path {
            rows.push(("Latency", format!("{} ms (lowest {}, highest {}, varies by {})", p.rtt, p.min, p.max, p.jitter)));
            rows.push(("Timeouts", p.timeouts.to_string()));
            rows.push(("Largest segment", format!("{} bytes", p.mss)));
        } else if k.tcp && !f.local_only() {
            rows.push(("Latency", if measured { "not measured yet".into() } else { "needs administrator rights".into() }));
        }
        kv(ui, "net_flow_kv", &rows);
    });
}
