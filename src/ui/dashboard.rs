//! The modern dashboard and user-built custom dashboards.

use super::widgets::*;
use super::{App, Page};
use crate::collector::State;
use crate::config::{Dashboard, Widget};
use crate::intel;
use crate::util::{self, fmt_bytes};
use egui::{RichText, Ui};

#[derive(Default)]
pub struct DashUi {
    pub selected: usize,
    pub editing: bool,
    pub arranging: bool,
}

pub const SECTIONS: &[&str] = &["Summary tiles", "Health and bottlenecks", "Live graphs", "Top processes", "Events and drives"];

/// Sections in the person's order (sections missing from the saved order keep their place).
pub fn section_order(saved: &[String]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = saved.iter().filter_map(|n| SECTIONS.iter().find(|s| **s == n.as_str()).copied()).collect();
    for s in SECTIONS {
        if !out.contains(s) {
            out.push(s);
        }
    }
    out
}

/// Status colour of a utilisation value (green / amber / red).
fn util_status(v: f32) -> egui::Color32 {
    if v >= 90.0 {
        RED
    } else if v >= 70.0 {
        YELLOW
    } else {
        GREEN
    }
}

pub fn overview(app: &mut App, ui: &mut Ui) {
    let shared = app.shared.clone();
    let s = shared.lock().unwrap();
    let hidden = app.prefs.overview_hidden.clone();
    let order = section_order(&app.prefs.overview_order);
    let mut arrange = app.dash.arranging;
    title_bar(ui, "System Overview", &format!("{}  •  up {}  •  {} logical processors", s.cpu_name, util::fmt_dur(s.sys.uptime), s.ncpu), |ui| {
        ui.menu_button("⚙ Customize", |ui| {
            ui.label(RichText::new("Show on the overview").strong());
            for sec in SECTIONS {
                let mut on = !app.prefs.overview_hidden.iter().any(|x| x == sec);
                if ui.checkbox(&mut on, *sec).changed() {
                    if on {
                        app.prefs.overview_hidden.retain(|x| x != sec);
                    } else {
                        app.prefs.overview_hidden.push(sec.to_string());
                    }
                }
            }
            ui.separator();
            if ui.button("Reset order").clicked() {
                app.prefs.overview_order.clear();
                ui.close_menu();
            }
            if ui.button("Build my own dashboard ➡").clicked() {
                app.page = Page::CustomDash;
                ui.close_menu();
            }
        });
        ui.toggle_value(&mut arrange, "☰ Arrange").on_hover_text("Drag sections by their handle to reorder them");
    });
    app.dash.arranging = arrange;
    if arrange {
        notice(ui, "Arrange mode: drag a section by its ☰ handle and drop it on another section. Press Arrange again when done.", accent());
        ui.add_space(4.0);
    }
    let mut moved: Option<(usize, usize)> = None;
    let mut nav = Nav::default();
    egui::ScrollArea::vertical().id_salt("dash").auto_shrink([false, false]).show(ui, |ui| {
        for (pos, sec) in order.iter().enumerate() {
            if hidden.iter().any(|h| h == sec) {
                continue;
            }
            if arrange {
                let frame = egui::Frame::none().inner_margin(egui::Margin::same(4.0)).rounding(look().rounding).stroke(egui::Stroke::new(1.0, c_border()));
                let (_, dropped) = ui.dnd_drop_zone::<usize, ()>(frame, |ui| {
                    ui.set_width(ui.available_width());
                    ui.dnd_drag_source(egui::Id::new(("dash_sec", *sec)), pos, |ui| {
                        egui::Frame::none().fill(wash(accent(), 0.14)).rounding(6.0).inner_margin(egui::Margin::symmetric(8.0, 3.0)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(format!("☰  {sec}")).strong().color(c_text()));
                        });
                    })
                    .response
                    .on_hover_cursor(egui::CursorIcon::Grab);
                    ui.add_space(4.0);
                    section(app, ui, &s, sec, &mut nav);
                });
                if let Some(from) = dropped {
                    moved = Some((*from, pos));
                }
            } else {
                section(app, ui, &s, sec, &mut nav);
            }
            ui.add_space(10.0);
        }
    });
    drop(s);
    nav.apply(app);
    if let Some((from, to)) = moved {
        if from != to {
            let mut o: Vec<String> = order.iter().map(|x| x.to_string()).collect();
            let item = o.remove(from);
            o.insert(to.min(o.len()), item);
            app.prefs.overview_order = o;
        }
    }
}

/// Where a click on the overview wants to go (applied after the state lock is released).
#[derive(Default)]
struct Nav {
    perf: Option<super::perf::PerfTab>,
    perf_view: Option<TimeView>,
    page: Option<Page>,
    pid: Option<u32>,
}

impl Nav {
    fn apply(self, app: &mut App) {
        if let Some(t) = self.perf {
            app.perf.tab = t;
            app.page = Page::Performance;
        }
        if let Some(v) = self.perf_view {
            app.perf.zoom = Some(v);
            app.page = Page::Performance;
        }
        if let Some(pid) = self.pid {
            app.procs.selected = Some(pid);
            app.page = Page::Processes;
        }
        if let Some(p) = self.page {
            app.page = p;
        }
    }
}

fn section(app: &mut App, ui: &mut Ui, s: &State, sec: &str, nav: &mut Nav) {
    match sec {
        "Summary tiles" => summary_cards(ui, s, nav),
        "Health and bottlenecks" => {
            ui.columns(3, |cols| {
                health_hero(&mut cols[0], s, nav);
                bottleneck_card(&mut cols[1], s, nav);
                key_events(&mut cols[2], s, nav);
            });
        }
        "Live graphs" => live_charts(app, ui, s, nav),
        "Top processes" => {
            ui.columns(3, |cols| {
                top_list(&mut cols[0], s, Widget::TopCpu, nav);
                top_list(&mut cols[1], s, Widget::TopMemory, nav);
                top_list(&mut cols[2], s, Widget::TopDisk, nav);
            });
        }
        "Events and drives" => {
            ui.columns(2, |cols| {
                widget(app, &mut cols[0], s, Widget::SystemSummary);
                widget(app, &mut cols[1], s, Widget::Volumes);
            });
        }
        _ => {}
    }
}

fn summary_cards(ui: &mut Ui, s: &State, nav: &mut Nav) {
    use super::perf::PerfTab;
    let used = s.mem.st.total.saturating_sub(s.mem.st.avail);
    let disk_sub = s.disks.iter().map(|d| format!("{} {:.0}%", d.name.split(' ').last().unwrap_or(""), d.active)).collect::<Vec<_>>().join("  ");
    let net: Vec<f32> = s.hist.net_rx.to_vec(60).iter().zip(s.hist.net_tx.to_vec(60).iter()).map(|(a, b)| a + b).collect();
    let cpu = s.hist.cpu.to_vec(60);
    let mem = s.hist.mem.to_vec(60);
    let disk = s.hist.disk.to_vec(60);
    let gpu = s.hist.gpu.to_vec(60);
    let cards = [
        (PerfTab::Cpu, MetricCard { icon: "💻", label: "CPU", value: format!("{:.0}", s.cpu_total), unit: "%", sub: format!("{} processes · {} threads", s.procs.len(), util::fmt_num(s.mem.st.threads as u64)), color: CYAN, data: &cpu, max: Some(100.0), selected: false, status: Some(util_status(s.cpu_total)) }),
        (PerfTab::Memory, MetricCard { icon: "📊", label: "Memory", value: format!("{:.0}", s.mem_used_pct()), unit: "%", sub: format!("{} of {}", fmt_bytes(used as f64), fmt_bytes(s.mem.st.total as f64)), color: PURPLE, data: &mem, max: Some(100.0), selected: false, status: Some(util_status(s.mem_used_pct())) }),
        (PerfTab::Disk, MetricCard { icon: "🖴", label: "Disk", value: format!("{:.0}", s.disk_active_max()), unit: "%", sub: disk_sub, color: GREEN, data: &disk, max: Some(100.0), selected: false, status: Some(util_status(s.disk_active_max())) }),
        (PerfTab::Network, MetricCard { icon: "🌐", label: "Network", value: net_rate((s.net_rx() + s.net_tx()) as f64), unit: "", sub: format!("⬇ {}  ⬆ {}", util::fmt_rate(s.net_rx() as f64), util::fmt_rate(s.net_tx() as f64)), color: ORANGE, data: &net, max: None, selected: false, status: None }),
        (PerfTab::Gpu, MetricCard { icon: "🎮", label: "GPU", value: format!("{:.0}", s.gpu.total), unit: "%", sub: format!("{} dedicated", fmt_bytes(s.gpu.dedicated_used as f64)), color: PINK, data: &gpu, max: Some(100.0), selected: false, status: Some(util_status(s.gpu.total)) }),
    ];
    ui.columns(5, |cols| {
        for (i, (tab, m)) in cards.iter().enumerate() {
            if metric_card(&mut cols[i], m).on_hover_text("Open in the Performance observatory").clicked() {
                nav.perf = Some(*tab);
            }
        }
    });
}

/// Health score gauge with its weakest factors.
fn health_hero(ui: &mut Ui, s: &State, nav: &mut Nav) {
    let h = intel::health(s);
    let color = score_color(h.score);
    let mut header_go: Option<Page> = None;
    panel(
        ui,
        "System health",
        "Load, memory, disks, space, heat, alerts, uptime",
        |ui| {
            if ui.small_button("Report ➡").clicked() {
                header_go = Some(Page::Health);
            }
        },
        |ui| {
            ui.set_min_height(176.0);
            ui.horizontal(|ui| {
                if gauge(ui, h.score as f32, 140.0, color, &h.score.to_string(), score_label(h.score)).on_hover_text("Open the health report").clicked() {
                    nav.page = Some(Page::Health);
                }
                ui.vertical(|ui| {
                    let mut parts = h.parts.clone();
                    parts.sort_by_key(|p| p.1);
                    for (n, sc, d) in parts.iter().take(5) {
                        ui.horizontal(|ui| {
                            fixed_label(ui, 86.0, RichText::new(*n).size(11.5).color(c_dim()));
                            track(ui, *sc as f32 / 100.0, score_color(*sc), 70.0, 5.0).on_hover_text(d.as_str());
                            ui.label(RichText::new(sc.to_string()).font(f_mono(11.0)).color(ink(score_color(*sc))));
                        });
                    }
                });
            });
        },
    );
    if header_go.is_some() {
        nav.page = header_go;
    }
}

fn bottleneck_card(ui: &mut Ui, s: &State, nav: &mut Nav) {
    let found = intel::bottlenecks(s);
    let mut header_go: Option<Page> = None;
    panel(
        ui,
        "Bottlenecks",
        "What limits the system right now",
        |ui| {
            if ui.small_button("Analyse ➡").clicked() {
                header_go = Some(Page::Bottlenecks);
            }
        },
        |ui| {
            ui.set_min_height(176.0);
            if found.is_empty() {
                empty_state(ui, "✔", "No bottlenecks right now", "CPU, memory, disks, network and temperature have headroom.");
            }
            for f in found.iter().take(4) {
                let r = ui.horizontal(|ui| {
                    pill(ui, sev_label(f.severity), sev_color(f.severity));
                    ui.add(egui::Label::new(RichText::new(&f.title).strong()).truncate());
                });
                if !f.detail.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&f.detail).color(c_dim()).size(11.5)).truncate());
                }
                if r.response.interact(egui::Sense::click()).clicked() {
                    nav.page = Some(Page::Bottlenecks);
                }
            }
        },
    );
    if header_go.is_some() {
        nav.page = header_go;
    }
}

/// Latest notable events (alerts, spikes, automation; ordinary process starts are left out).
fn key_events(ui: &mut Ui, s: &State, nav: &mut Nav) {
    let mut header_go: Option<Page> = None;
    panel(
        ui,
        "Recent events",
        "Alerts, spikes, automation and changes",
        |ui| {
            if ui.small_button("Timeline ➡").clicked() {
                header_go = Some(Page::Timeline);
            }
        },
        |ui| {
            ui.set_min_height(176.0);
            let evs: Vec<_> = s.timeline.iter().rev().filter(|e| e.category != "Process" || e.severity != crate::collector::Severity::Info).take(7).collect();
            if evs.is_empty() {
                empty_state(ui, "🕘", "Quiet so far", "Spikes, alerts and automation runs appear here.");
            }
            for e in evs {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("⏺").size(9.0).color(sev_color(e.severity)));
                    ui.label(RichText::new(util::fmt_clock(e.time)).font(f_mono(11.0)).color(c_dim()));
                    ui.label(RichText::new(e.category).size(11.0).color(ink(cat_color(e.category))));
                    let r = ui.add(egui::Label::new(RichText::new(&e.text).size(12.0)).truncate().sense(egui::Sense::click()));
                    if r.on_hover_text("Click to see this moment").clicked() {
                        if let Some(pid) = e.pid {
                            nav.pid = Some(pid);
                        } else if let Some(ago) = ago_of(&s.hist.times, e.time) {
                            nav.perf_view = Some(TimeView { points: 120, end_ago: ago.saturating_sub(60) });
                        }
                    }
                });
            }
        },
    );
    if header_go.is_some() {
        nav.page = header_go;
    }
}

fn live_charts(app: &mut App, ui: &mut Ui, s: &State, nav: &mut Nav) {
    let view = TimeView::live(120);
    let markers = if app.prefs.chart_markers { timeline_markers(s, view) } else { vec![] };
    let a = [Series { data: view.take(&s.hist.cpu), color: CYAN, label: "CPU" }, Series { data: view.take(&s.hist.mem), color: PURPLE, label: "Memory" }];
    let b = [
        Series { data: view.take(&s.hist.disk_read), color: TEAL, label: "Disk read" },
        Series { data: view.take(&s.hist.disk_write), color: GREEN, label: "Disk write" },
        Series { data: view.take(&s.hist.net_rx), color: ORANGE, label: "Net down" },
    ];
    let mut out = vec![];
    ui.columns(2, |cols| {
        panel(&mut cols[0], "CPU and memory", "Last 2 minutes · click a moment to open it", |_| {}, |ui| {
            let mut spec = ChartSpec::new(&a, 160.0, view, &pct);
            spec.max = Some(100.0);
            spec.link = Some("overview");
            spec.markers = &markers;
            spec.times = Some(&s.hist.times);
            out.push(chart_ex(ui, &spec));
        });
        panel(&mut cols[1], "Disk and network", "Last 2 minutes · click a moment to open it", |_| {}, |ui| {
            let mut spec = ChartSpec::new(&b, 160.0, view, &rate);
            spec.link = Some("overview");
            spec.markers = &markers;
            spec.times = Some(&s.hist.times);
            out.push(chart_ex(ui, &spec));
        });
    });
    for o in out {
        if let Some(ago) = o.clicked_ago {
            nav.perf_view = Some(TimeView { points: 60, end_ago: ago.saturating_sub(30) });
        }
    }
}

fn top_list(ui: &mut Ui, s: &State, w: Widget, nav: &mut Nav) {
    let (title, color) = match w {
        Widget::TopCpu => ("Top CPU", CYAN),
        Widget::TopMemory => ("Top memory", PURPLE),
        _ => ("Top disk", GREEN),
    };
    let mut ps: Vec<_> = s.procs.values().filter(|p| p.pid != 0).collect();
    match w {
        Widget::TopCpu => ps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu)),
        Widget::TopMemory => ps.sort_by(|a, b| b.private_bytes.cmp(&a.private_bytes)),
        _ => ps.sort_by(|a, b| (b.io_read_rate + b.io_write_rate).total_cmp(&(a.io_read_rate + a.io_write_rate))),
    }
    let top = match w {
        Widget::TopCpu => ps.first().map(|p| p.cpu).unwrap_or(1.0).max(1.0),
        Widget::TopMemory => ps.first().map(|p| p.private_bytes as f32).unwrap_or(1.0).max(1.0),
        _ => ps.first().map(|p| p.io_read_rate + p.io_write_rate).unwrap_or(1.0).max(1.0),
    };
    let mut header_go: Option<Page> = None;
    panel(
        ui,
        title,
        "",
        |ui| {
            if ui.small_button("All ➡").clicked() {
                header_go = Some(Page::Processes);
            }
        },
        |ui| {
            for p in ps.iter().take(7) {
                let (val, v) = match w {
                    Widget::TopCpu => (format!("{:.1}%", p.cpu), p.cpu),
                    Widget::TopMemory => (fmt_bytes(p.private_bytes as f64), p.private_bytes as f32),
                    _ => (util::fmt_rate((p.io_read_rate + p.io_write_rate) as f64), p.io_read_rate + p.io_write_rate),
                };
                let r = ui.horizontal(|ui| {
                    fixed_label(ui, 150.0, RichText::new(&p.name).color(c_text()));
                    track(ui, v / top, color, (ui.available_width() - 78.0).max(30.0), 5.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(val).font(f_mono(11.5)).color(c_text()));
                    });
                });
                if r.response.interact(egui::Sense::click()).on_hover_text(format!("{} (PID {})\n{}\nClick to inspect", p.name, p.pid, p.st.path)).clicked() {
                    nav.pid = Some(p.pid);
                }
            }
        },
    );
    if header_go.is_some() {
        nav.page = header_go;
    }
}

pub fn widget(app: &mut App, ui: &mut Ui, s: &State, w: Widget) {
    match w {
        Widget::CpuChart => card(ui, "CPU", |ui| chart(ui, &[Series { data: s.hist.cpu.to_vec(120), color: CYAN, label: "CPU" }], 140.0, Some(100.0), 120, &pct)),
        Widget::MemoryChart => card(ui, "Memory", |ui| chart(ui, &[Series { data: s.hist.mem.to_vec(120), color: PURPLE, label: "In use" }], 140.0, Some(100.0), 120, &pct)),
        Widget::DiskChart => card(ui, "Disk", |ui| chart(ui, &[Series { data: s.hist.disk.to_vec(120), color: GREEN, label: "Busiest disk" }], 140.0, Some(100.0), 120, &pct)),
        Widget::NetworkChart => card(ui, "Network", |ui| {
            chart(ui, &[Series { data: s.hist.net_rx.to_vec(120), color: ORANGE, label: "Down" }, Series { data: s.hist.net_tx.to_vec(120), color: CYAN, label: "Up" }], 140.0, None, 120, &rate)
        }),
        Widget::GpuChart => card(ui, "GPU", |ui| chart(ui, &[Series { data: s.hist.gpu.to_vec(120), color: PINK, label: "GPU" }], 140.0, Some(100.0), 120, &pct)),
        Widget::CoreGrid => super::perf::core_grid(ui, s),
        Widget::TopCpu | Widget::TopMemory | Widget::TopDisk => {
            let (title, color) = match w {
                Widget::TopCpu => ("Top CPU users", CYAN),
                Widget::TopMemory => ("Top memory users", PURPLE),
                _ => ("Top disk users", GREEN),
            };
            let mut ps: Vec<_> = s.procs.values().filter(|p| p.pid != 0).collect();
            match w {
                Widget::TopCpu => ps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu)),
                Widget::TopMemory => ps.sort_by(|a, b| b.private_bytes.cmp(&a.private_bytes)),
                _ => ps.sort_by(|a, b| (b.io_read_rate + b.io_write_rate).total_cmp(&(a.io_read_rate + a.io_write_rate))),
            }
            let mut open = None;
            card(ui, title, |ui| {
                for p in ps.iter().take(7) {
                    let (val, frac) = match w {
                        Widget::TopCpu => (format!("{:.1}%", p.cpu), p.cpu / 100.0),
                        Widget::TopMemory => (fmt_bytes(p.private_bytes as f64), p.private_bytes as f32 / s.mem.st.total.max(1) as f32 * 4.0),
                        _ => (util::fmt_rate((p.io_read_rate + p.io_write_rate) as f64), (p.io_read_rate + p.io_write_rate) / 50e6),
                    };
                    ui.horizontal(|ui| {
                        bar(ui, frac, color, &val, 86.0);
                        if ui.add(egui::Label::new(&p.name).sense(egui::Sense::click()).truncate()).on_hover_text(&p.st.path).clicked() {
                            open = Some(p.pid);
                        }
                    });
                }
            });
            if let Some(pid) = open {
                app.procs.selected = Some(pid);
                app.page = Page::Processes;
            }
        }
        Widget::Alerts => card(ui, "Recent alerts", |ui| {
            if s.alerts.is_empty() {
                ui.label(RichText::new("No alerts. Rules watch your system in the background.").color(c_dim()));
            }
            for a in s.alerts.iter().rev().take(6) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("⏺").color(sev_color(a.severity)));
                    ui.label(RichText::new(util::fmt_clock(a.time)).color(c_dim()).monospace());
                    ui.label(&a.title);
                });
            }
        }),
        Widget::Health => {
            let h = intel::health(s);
            let mut open = false;
            card(ui, "Health score", |ui| {
                ui.set_min_height(150.0);
                ui.horizontal(|ui| {
                    if gauge(ui, h.score as f32, 120.0, score_color(h.score), &h.score.to_string(), score_label(h.score)).clicked() {
                        open = true;
                    }
                    ui.vertical(|ui| {
                        for (n, sc, d) in h.parts.iter().take(5) {
                            ui.horizontal(|ui| {
                                fixed_label(ui, 86.0, RichText::new(*n).size(11.5).color(c_dim()));
                                track(ui, *sc as f32 / 100.0, score_color(*sc), 60.0, 5.0).on_hover_text(d.as_str());
                                ui.label(RichText::new(sc.to_string()).font(f_mono(11.0)).color(ink(score_color(*sc))));
                            });
                        }
                    });
                });
                if ui.link("Health intelligence ➡").clicked() {
                    open = true;
                }
            });
            if open {
                app.page = Page::Health;
            }
        }
        Widget::Volumes => super::perf::volumes_card(ui, s),
        Widget::SystemSummary => card(ui, "System", |ui| {
            ui.set_min_height(150.0);
            kv(
                ui,
                "sys_sum",
                &[
                    ("Processor", s.cpu_name.clone()),
                    ("Memory", fmt_bytes(s.mem.st.total as f64)),
                    ("Processes", format!("{} ({} threads)", s.procs.len(), s.mem.st.threads)),
                    ("Handles", util::fmt_num(s.mem.st.handles as u64)),
                    ("Up time", util::fmt_dur(s.sys.uptime)),
                    ("Context switches/s", util::fmt_num(s.sys.ctx_switches as u64)),
                    ("Temperature", if s.temps.is_empty() { "No sensor".into() } else { format!("{:.0} °C", s.max_temp()) }),
                    ("View", if app.admin() { "Admin".into() } else { "Standard".into() }),
                ],
            );
        }),
        Widget::Timeline => card(ui, "Latest events", |ui| {
            egui::ScrollArea::vertical().id_salt("tl_w").max_height(200.0).show(ui, |ui| {
                for e in s.timeline.iter().rev().take(40) {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("⏺").color(sev_color(e.severity)));
                        ui.label(RichText::new(util::fmt_clock(e.time)).color(c_dim()).monospace());
                        ui.label(RichText::new(e.category).color(CYAN).size(12.0));
                        ui.add(egui::Label::new(RichText::new(&e.text).size(12.5)).truncate());
                    });
                }
            });
        }),
        Widget::Sensors => card(ui, "Temperatures", |ui| {
            if s.temps.is_empty() {
                ui.label(RichText::new("Windows reports no thermal zones on this PC.").color(c_dim()));
            }
            for (n, t) in &s.temps {
                ui.horizontal(|ui| {
                    bar(ui, *t / 105.0, load_color(*t), &format!("{t:.1} °C"), 90.0);
                    ui.label(n.split('\\').last().unwrap_or(n));
                });
            }
        }),
    }
}

pub fn custom(app: &mut App, ui: &mut Ui) {
    let shared = app.shared.clone();
    ui.horizontal(|ui| {
        ui.label(RichText::new("My dashboards").size(22.0).strong());
        let s = shared.lock().unwrap();
        let names: Vec<String> = s.config.dashboards.iter().map(|d| d.name.clone()).collect();
        drop(s);
        for (i, n) in names.iter().enumerate() {
            ui.selectable_value(&mut app.dash.selected, i, n);
        }
        if ui.button("✚ New dashboard").clicked() {
            let mut s = shared.lock().unwrap();
            let id = s.config.new_id();
            let n = s.config.dashboards.len() + 1;
            s.config.dashboards.push(Dashboard { id, name: format!("Dashboard {n}"), columns: 2, widgets: vec![Widget::CpuChart, Widget::MemoryChart] });
            s.config_dirty = true;
            app.dash.selected = s.config.dashboards.len() - 1;
            app.dash.editing = true;
        }
        ui.toggle_value(&mut app.dash.editing, "✏ Edit");
    });
    let mut s = shared.lock().unwrap();
    if s.config.dashboards.is_empty() {
        ui.label("No dashboards yet. Press New dashboard.");
        return;
    }
    let idx = app.dash.selected.min(s.config.dashboards.len() - 1);
    app.dash.selected = idx;
    if app.dash.editing {
        let mut remove_dash = false;
        let mut changed = false;
        card(ui, "Edit dashboard", |ui| {
            let d = &mut s.config.dashboards[idx];
            ui.horizontal(|ui| {
                ui.label("Name");
                changed |= ui.text_edit_singleline(&mut d.name).changed();
                ui.label("Columns");
                changed |= ui.add(egui::Slider::new(&mut d.columns, 1..=4)).changed();
                if ui.button(RichText::new("Delete dashboard").color(RED)).clicked() {
                    remove_dash = true;
                }
            });
            ui.label(RichText::new("Add widgets:").color(c_dim()));
            ui.horizontal_wrapped(|ui| {
                for w in Widget::ALL {
                    if ui.button(format!("✚ {}", w.label())).clicked() {
                        d.widgets.push(w);
                        changed = true;
                    }
                }
            });
            ui.label(RichText::new("On this dashboard — drag a widget onto another to move it there (or use the arrows):").color(c_dim()));
            let mut action: Option<(usize, i32)> = None;
            let mut dropped: Option<(usize, usize)> = None;
            ui.horizontal_wrapped(|ui| {
                for (i, w) in d.widgets.iter().enumerate() {
                    let zone = egui::Frame::none().fill(c_card_hi()).rounding(6.0).inner_margin(egui::Margin::symmetric(6.0, 2.0));
                    let (_, payload) = ui.dnd_drop_zone::<usize, ()>(zone, |ui| {
                        ui.horizontal(|ui| {
                            ui.dnd_drag_source(egui::Id::new(("dash_widget", i)), i, |ui| {
                                ui.label(RichText::new(format!("☰ {}", w.label())).color(c_text()));
                            })
                            .response
                            .on_hover_cursor(egui::CursorIcon::Grab);
                            if ui.small_button("◀").clicked() {
                                action = Some((i, -1));
                            }
                            if ui.small_button("▶").clicked() {
                                action = Some((i, 1));
                            }
                            if ui.small_button("✖").clicked() {
                                action = Some((i, 0));
                            }
                        });
                    });
                    if let Some(from) = payload {
                        dropped = Some((*from, i));
                    }
                }
            });
            if let Some((from, to)) = dropped {
                if from != to && from < d.widgets.len() {
                    let w = d.widgets.remove(from);
                    d.widgets.insert(to.min(d.widgets.len()), w);
                    changed = true;
                }
            }
            if let Some((i, dir)) = action {
                changed = true;
                if dir == 0 {
                    d.widgets.remove(i);
                } else {
                    let j = i as i32 + dir;
                    if j >= 0 && (j as usize) < d.widgets.len() {
                        d.widgets.swap(i, j as usize);
                    }
                }
            }
        });
        if changed {
            s.config_dirty = true;
        }
        if remove_dash {
            s.config.dashboards.remove(idx);
            s.config_dirty = true;
            app.dash.selected = 0;
            return;
        }
        ui.add_space(8.0);
    }
    let d = s.config.dashboards[idx].clone();
    let st: &State = &s;
    egui::ScrollArea::vertical().id_salt("custom_dash").auto_shrink([false, false]).show(ui, |ui| {
        let ncol = d.columns.max(1) as usize;
        for chunk in d.widgets.chunks(ncol) {
            ui.columns(ncol, |cols| {
                for (i, w) in chunk.iter().enumerate() {
                    widget(app, &mut cols[i], st, *w);
                }
            });
            ui.add_space(8.0);
        }
    });
}
