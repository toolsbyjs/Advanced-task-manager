//! Performance Observatory: CPU, memory, disk, network and GPU with large live charts that
//! share one time window, synchronized crosshairs, timeline event markers, drag-to-zoom
//! drill-down and comparison with the previous period. All series come from the sampler.

use super::widgets::*;
use super::{App, Page};
use crate::collector::State;
use crate::util::{self, fmt_bytes, fmt_num, Ring};
use egui::{Color32, RichText, Ui};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum PerfTab {
    #[default]
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
}

pub struct PerfUi {
    pub tab: PerfTab,
    /// Live window length in samples (60 = 1 minute at the default rate).
    pub points: usize,
    pub disk: usize,
    pub net: usize,
    /// A zoomed (drilled-down) window; None follows live data.
    pub zoom: Option<TimeView>,
    /// Overlay the previous period of the same length.
    pub compare: bool,
    pub show_cores: bool,
}

impl Default for PerfUi {
    fn default() -> Self {
        Self { tab: PerfTab::Cpu, points: 60, disk: 0, net: 0, zoom: None, compare: false, show_cores: false }
    }
}

impl PerfUi {
    pub fn view(&self) -> TimeView {
        self.zoom.unwrap_or(TimeView::live(self.points))
    }
}

/// What the charts on this page asked for this frame.
#[derive(Default)]
struct Out {
    zoom: Option<TimeView>,
    reset: bool,
    open_pid: Option<u32>,
    /// Memory tool picked on the memory page: 1 trim working sets, 2 flush modified, 3 clear standby.
    mem_tool: Option<u8>,
}

impl Out {
    fn take(&mut self, o: ChartOut) {
        if o.zoom.is_some() {
            self.zoom = o.zoom;
        }
        self.reset |= o.reset;
    }
}

/// Everything a chart needs from the page (window, markers, comparison).
struct Ctx<'a> {
    s: &'a State,
    view: TimeView,
    markers: Vec<Marker>,
    compare: bool,
}

impl<'a> Ctx<'a> {
    /// A linked, zoomable chart of rings; returns what the person did.
    fn chart(&self, ui: &mut Ui, rings: &[(&Ring, Color32, &str)], height: f32, max: Option<f32>, fmt: &dyn Fn(f32) -> String) -> ChartOut {
        let series: Vec<Series> = rings.iter().map(|(r, c, l)| Series { data: self.view.take(r), color: *c, label: l }).collect();
        let prev: Vec<Series> = if self.compare { rings.iter().map(|(r, c, l)| Series { data: self.view.previous(r), color: *c, label: l }).filter(|s| !s.data.is_empty()).collect() } else { vec![] };
        let mut spec = ChartSpec::new(&series, height, self.view, fmt);
        spec.max = max;
        spec.link = Some("perf");
        spec.markers = &self.markers;
        spec.compare = &prev;
        spec.times = Some(&self.s.hist.times);
        spec.zoomable = true;
        chart_ex(ui, &spec)
    }
    /// avg / peak in the window, and the change of the average versus the previous window.
    fn stats(&self, r: &Ring) -> (f32, f32, Option<f32>) {
        let d = self.view.take(r);
        let avg = d.iter().sum::<f32>() / d.len().max(1) as f32;
        let peak = d.iter().cloned().fold(0.0, f32::max);
        let p = self.view.previous(r);
        let delta = if p.len() >= d.len() / 2 && !p.is_empty() { Some(avg - p.iter().sum::<f32>() / p.len() as f32) } else { None };
        (avg, peak, delta)
    }
}

fn window_label(s: &State, v: TimeView) -> String {
    let t = &s.hist.times;
    if t.is_empty() {
        return String::new();
    }
    let hi = t[t.len() - 1 - v.end_ago.min(t.len() - 1)];
    let lo = t[t.len().saturating_sub(v.end_ago + v.points).min(t.len() - 1)];
    format!("{} – {}", util::fmt_clock(lo), util::fmt_clock(hi))
}

pub fn page(app: &mut App, ui: &mut Ui) {
    let shared = app.shared.clone();
    let s = shared.lock().unwrap();
    let view = app.perf.view();
    let mut points = app.perf.points;
    let mut compare = app.perf.compare;
    let mut markers_on = app.prefs.chart_markers;
    let mut back_live = false;
    title_bar(ui, "Performance Observatory", "", |ui| {
        if segmented(ui, &mut points, &[(60, "1 min"), (300, "5 min"), (900, "15 min"), (3600, "1 hour")]) {
            back_live = true;
        }
        ui.toggle_value(&mut compare, "📉 Compare").on_hover_text("Overlay the previous period of the same length (dashed)");
        ui.toggle_value(&mut markers_on, "🔼 Events").on_hover_text("Show alerts, spikes and automation from the timeline on every chart");
        if view.zoomed() || app.perf.zoom.is_some() {
            if ui.button("⏵ Back to live").clicked() {
                back_live = true;
            }
            pill(ui, &format!("Zoomed {}", window_label(&s, view)), accent());
        } else {
            ui.label(RichText::new(format!("Live · {}", window_label(&s, view))).font(f_mono(11.0)).color(c_dim()));
        }
    });
    app.perf.points = points;
    app.perf.compare = compare;
    app.prefs.chart_markers = markers_on;
    let cx = Ctx { s: &s, view, markers: if markers_on { timeline_markers(&s, view) } else { vec![] }, compare };
    let mut out = Out::default();
    egui::SidePanel::left("perf_tiles").resizable(false).exact_width(250.0).frame(egui::Frame::none().inner_margin(egui::Margin { right: 10.0, ..Default::default() })).show_inside(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("perf_tiles_s").show(ui, |ui| rail(app, ui, &s));
    });
    egui::ScrollArea::vertical().id_salt("perf_main").auto_shrink([false, false]).show(ui, |ui| {
        match app.perf.tab {
            PerfTab::Cpu => cpu_page(ui, &cx, &mut out, &mut app.perf.show_cores),
            PerfTab::Memory => memory_page(ui, &cx, &mut out),
            PerfTab::Disk => disk_page(ui, &cx, &mut out, app.perf.disk),
            PerfTab::Network => network_page(ui, &cx, &mut out, app.perf.net),
            PerfTab::Gpu => gpu_page(ui, &cx, &mut out),
        }
    });
    drop(cx);
    drop(s);
    if back_live || out.reset {
        app.perf.zoom = None;
    }
    if let Some(z) = out.zoom {
        app.perf.zoom = Some(z);
    }
    if let Some(pid) = out.open_pid {
        app.procs.selected = Some(pid);
        app.page = Page::Processes;
    }
    if let Some(t) = out.mem_tool {
        run_mem_tool(app, t);
    }
}

/// Run a memory tool and report how much memory became available (measured before and after).
fn run_mem_tool(app: &mut App, t: u8) {
    let before = crate::sys::mem_status().avail;
    let r = match t {
        1 => {
            let pids: Vec<u32> = app.shared.lock().unwrap().procs.keys().copied().collect();
            let (ok, skipped) = crate::tools::trim_working_sets(&pids);
            Ok(format!("Trimmed {ok} processes ({skipped} skipped — {})", if app.admin() { "protected" } else { "other users' processes need the Admin view" }))
        }
        2 => crate::tools::memory_command(crate::tools::MemCommand::FlushModified).map(|_| "Modified pages written to disk".to_string()),
        _ => crate::tools::memory_command(crate::tools::MemCommand::PurgeStandby).map(|_| "Standby cache cleared".to_string()),
    };
    std::thread::sleep(std::time::Duration::from_millis(300));
    let after = crate::sys::mem_status().avail;
    let diff = after as i64 - before as i64;
    app.result(r.map(|m| format!("{m}. Available memory {} {}", if diff >= 0 { "+" } else { "−" }, fmt_bytes(diff.unsigned_abs() as f64))));
}

/// Resource cards on the left: pick what the main area shows.
fn rail(app: &mut App, ui: &mut Ui, s: &State) {
    let used = s.mem.st.total.saturating_sub(s.mem.st.avail);
    section_label(ui, "Resources");
    let mut cards: Vec<(PerfTab, usize, String, String, String, Color32, Vec<f32>, Option<f32>)> = vec![
        (PerfTab::Cpu, 0, "CPU".into(), format!("{:.0}%", s.cpu_total), format!("{} MHz avg · {} logical", avg_mhz(s), s.ncpu), CYAN, s.hist.cpu.to_vec(60), Some(100.0)),
        (PerfTab::Memory, 0, "Memory".into(), format!("{:.0}%", s.mem_used_pct()), format!("{} / {}", fmt_bytes(used as f64), fmt_bytes(s.mem.st.total as f64)), PURPLE, s.hist.mem.to_vec(60), Some(100.0)),
    ];
    for (i, d) in s.disks.iter().enumerate() {
        cards.push((PerfTab::Disk, i, format!("Disk {}", d.name), format!("{:.0}%", d.active), format!("R {} · W {} · {:.0} IOPS", util::fmt_rate(d.read as f64), util::fmt_rate(d.write as f64), d.iops), GREEN, d.hist_active.to_vec(60), Some(100.0)));
    }
    for (i, nf) in s.nets.iter().enumerate().take(6) {
        let data: Vec<f32> = nf.hist_rx.to_vec(60).iter().zip(nf.hist_tx.to_vec(60).iter()).map(|(a, b)| a + b).collect();
        cards.push((PerfTab::Network, i, nf.row.alias.clone(), net_rate((nf.rx + nf.tx) as f64), format!("⬇ {} ⬆ {}", util::fmt_rate(nf.rx as f64), util::fmt_rate(nf.tx as f64)), ORANGE, data, None));
    }
    cards.push((PerfTab::Gpu, 0, "GPU".into(), format!("{:.0}%", s.gpu.total), format!("{} dedicated in use", fmt_bytes(s.gpu.dedicated_used as f64)), PINK, s.hist.gpu.to_vec(60), Some(100.0)));
    for (tab, idx, title, val, sub, color, data, max) in cards {
        let sel = app.perf.tab == tab && (tab != PerfTab::Disk || app.perf.disk == idx) && (tab != PerfTab::Network || app.perf.net == idx);
        if tile(ui, &title, &val, &sub, color, &data, max, sel).clicked() {
            app.perf.tab = tab;
            if tab == PerfTab::Disk {
                app.perf.disk = idx;
            }
            if tab == PerfTab::Network {
                app.perf.net = idx;
            }
        }
        ui.add_space(6.0);
    }
}

fn avg_mhz(s: &State) -> u32 {
    if s.cores.is_empty() {
        return 0;
    }
    (s.cores.iter().map(|c| c.mhz as u64).sum::<u64>() / s.cores.len() as u64) as u32
}

fn delta_txt(d: Option<f32>, unit: &str) -> String {
    match d {
        Some(d) if d.abs() >= 0.05 => format!("{}{:.1}{unit} vs previous", if d > 0.0 { "+" } else { "" }, d),
        Some(_) => "same as previous".into(),
        None => "no earlier data".into(),
    }
}

/// Clickable list of processes with a value bar; returns the clicked pid.
fn proc_bars(ui: &mut Ui, rows: &[(u32, String, String, f32, String)], color: Color32) -> Option<u32> {
    let mut clicked = None;
    for (pid, name, val, frac, extra) in rows {
        let r = ui.horizontal(|ui| {
            fixed_label(ui, 150.0, RichText::new(name).color(c_text()));
            track(ui, *frac, color, (ui.available_width() - 150.0).max(30.0), 5.0);
            ui.label(RichText::new(val).font(f_mono(11.5)).color(c_text()));
            if !extra.is_empty() {
                ui.label(RichText::new(extra).size(10.5).color(c_dim()));
            }
        });
        if r.response.interact(egui::Sense::click()).on_hover_text(format!("PID {pid} · click to inspect")).clicked() {
            clicked = Some(*pid);
        }
    }
    clicked
}

// ------------------------------------------------------------ CPU

fn cpu_page(ui: &mut Ui, cx: &Ctx, out: &mut Out, show_cores: &mut bool) {
    let s = cx.s;
    let (avg, peak, d) = cx.stats(&s.hist.cpu);
    panel(ui, "CPU utilisation", &s.cpu_name, |_| {}, |ui| {
        stat_row(
            ui,
            &[
                ("Now", format!("{:.1}%", s.cpu_total), ink(CYAN)),
                ("Window average", format!("{avg:.1}%"), c_text()),
                ("Window peak", format!("{peak:.1}%"), ink(load_color(peak))),
                ("Change", delta_txt(d, " pts"), c_dim()),
                ("Kernel", format!("{:.1}%", s.cpu_kernel), ink(BLUE)),
                ("Speed", format!("{} MHz", avg_mhz(s)), c_text()),
            ],
        );
        ui.add_space(6.0);
        out.take(cx.chart(ui, &[(&s.hist.cpu, CYAN, "Total"), (&s.hist.cpu_kernel, BLUE, "Kernel")], 220.0, Some(100.0), &pct));
    });
    ui.add_space(8.0);
    // per-core heatmap over the same window
    let rows: Vec<(String, Vec<f32>)> = s.cores.iter().enumerate().map(|(i, c)| (format!("CPU {i}"), cx.view.take(&c.hist))).collect();
    let mut hovered = None;
    let mut toggle = *show_cores;
    panel(ui, &format!("Logical processors ({}) — heatmap", s.cores.len()), "Each row is one logical processor over the selected window; brighter is busier", |ui| {
        ui.toggle_value(&mut toggle, "Per-core graphs");
    }, |ui| {
        let row_h = if s.cores.len() > 32 { 7.0 } else { 11.0 };
        hovered = heatmap(ui, &rows, cx.view.points, row_h);
        if let Some((ri, ago)) = hovered {
            let v = rows[ri].1.len().checked_sub(1 + ago).and_then(|k| rows[ri].1.get(k)).copied();
            let abs = ago + cx.view.end_ago;
            let when = if abs < s.hist.times.len() { util::fmt_clock(s.hist.times[s.hist.times.len() - 1 - abs]) } else { String::new() };
            if let Some(v) = v {
                egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), egui::Id::new("heat_tip"), |ui| {
                    ui.label(RichText::new(format!("{}  {when}", rows[ri].0)).font(f_mono(11.0)));
                    ui.label(RichText::new(format!("{v:.0}% busy")).font(f_mono(13.0)).color(ink(load_color(v))));
                });
            }
        }
        if *show_cores {
            ui.add_space(8.0);
            core_grid(ui, s);
        }
    });
    *show_cores = toggle;
    ui.add_space(8.0);
    ui.columns(2, |cols| {
        card(&mut cols[0], "Right now", |ui| {
            let max_mhz = s.cores.first().map(|c| c.max_mhz).unwrap_or(0);
            kv(
                ui,
                "cpu_now",
                &[
                    ("Utilization", format!("{:.1}%", s.cpu_total)),
                    ("User / kernel", format!("{:.1}% / {:.1}%", s.cpu_user, s.cpu_kernel)),
                    ("Interrupt time", format!("{:.2}%", s.cpu_interrupt)),
                    ("DPC time", format!("{:.2}%", s.cpu_dpc)),
                    ("Speed (avg core)", format!("{} MHz (base {} MHz)", avg_mhz(s), max_mhz)),
                    ("Performance vs base", format!("{:.0}%", s.sys.perf_pct)),
                    ("Logical processors", s.ncpu.to_string()),
                    ("Processes / threads / handles", format!("{} / {} / {}", s.procs.len(), fmt_num(s.mem.st.threads as u64), fmt_num(s.mem.st.handles as u64))),
                    ("Context switches/s", fmt_num(s.sys.ctx_switches as u64)),
                    ("System calls/s", fmt_num(s.sys.syscalls as u64)),
                    ("Interrupts/s", fmt_num(s.sys.interrupts as u64)),
                    ("Exceptions/s", fmt_num(s.sys.exceptions as u64)),
                    ("Processor queue", format!("{:.0} waiting threads", s.sys.proc_queue)),
                    ("Up time", util::fmt_dur(s.sys.uptime)),
                ],
            );
        });
        card(&mut cols[1], "Top processes by CPU", |ui| {
            let mut ps: Vec<_> = s.procs.values().filter(|p| p.pid != 0).collect();
            ps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
            let rows: Vec<_> = ps.iter().take(14).map(|p| (p.pid, p.name.clone(), format!("{:.1}%", p.cpu), p.cpu / 100.0, format!("kernel {:.1}%", p.cpu_kernel))).collect();
            if let Some(pid) = proc_bars(ui, &rows, CYAN) {
                out.open_pid = Some(pid);
            }
        });
    });
}

pub fn core_grid(ui: &mut Ui, s: &State) {
    card(ui, &format!("Logical processors ({})", s.cores.len()), |ui| {
        let w = ui.available_width();
        let per_row = ((w / 150.0).floor() as usize).clamp(2, 16);
        let cw = w / per_row as f32 - 8.0;
        egui::Grid::new("cores").spacing([8.0, 8.0]).show(ui, |ui| {
            for (i, c) in s.cores.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(cw);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("CPU {i}")).size(11.0).color(c_dim()));
                        ui.label(RichText::new(format!("{:.0}%", c.usage)).font(f_mono(11.0)).color(ink(load_color(c.usage))));
                        ui.label(RichText::new(format!("{} MHz", c.mhz)).font(f_mono(10.0)).color(c_dim()));
                    });
                    sparkline(ui, &c.hist.to_vec(60), load_color(c.usage), egui::vec2(cw, 34.0), Some(100.0))
                        .on_hover_text(format!("Kernel {:.1}%  DPC {:.1}%  Interrupt {:.1}%  {:.0} interrupts/s", c.kernel, c.dpc, c.interrupt, c.interrupts_sec));
                });
                if (i + 1) % per_row == 0 {
                    ui.end_row();
                }
            }
        });
    });
}

// ------------------------------------------------------------ memory

fn memory_page(ui: &mut Ui, cx: &Ctx, out: &mut Out) {
    let s = cx.s;
    let m = &s.mem;
    let used = m.st.total.saturating_sub(m.st.avail);
    let commit_pct = if m.st.commit_limit > 0 { m.st.commit_total as f32 / m.st.commit_limit as f32 * 100.0 } else { 0.0 };
    let avail_pct = if m.st.total > 0 { m.st.avail as f32 / m.st.total as f32 * 100.0 } else { 0.0 };
    // Pressure from real counters: little available memory, a nearly full commit limit or heavy hard paging.
    let (pressure, pcolor, why) = if avail_pct < 8.0 || commit_pct > 92.0 || m.pages_sec > 2000.0 {
        ("High", RED, "Windows is short of memory and is paging to disk.")
    } else if avail_pct < 18.0 || commit_pct > 80.0 || m.pages_sec > 500.0 {
        ("Elevated", YELLOW, "Memory is getting tight; standby cache is being reused.")
    } else {
        ("Low", GREEN, "Plenty of memory is available.")
    };
    let (avg, peak, d) = cx.stats(&s.hist.mem);
    panel(ui, "Memory", &format!("{} installed", fmt_bytes(m.st.total as f64)), |_| {}, |ui| {
        stat_row(
            ui,
            &[
                ("In use", format!("{} ({:.0}%)", fmt_bytes(used as f64), s.mem_used_pct()), ink(PURPLE)),
                ("Available", fmt_bytes(m.st.avail as f64), c_text()),
                ("Window average", format!("{avg:.1}%"), c_text()),
                ("Window peak", format!("{peak:.1}%"), c_text()),
                ("Change", delta_txt(d, " pts"), c_dim()),
                ("Commit", format!("{commit_pct:.0}% of limit"), ink(PINK)),
            ],
        );
        ui.add_space(6.0);
        out.take(cx.chart(ui, &[(&s.hist.mem, PURPLE, "In use"), (&s.hist.commit, PINK, "Commit of limit")], 220.0, Some(100.0), &pct));
    });
    ui.add_space(8.0);
    ui.columns(2, |cols| {
        panel(&mut cols[0], "Composition", "How physical memory is used right now", |_| {}, |ui| {
            let in_use = used.saturating_sub(m.modified) as f32;
            let parts = [("In use", in_use, PURPLE), ("Modified", m.modified as f32, ORANGE), ("Standby (cache)", m.standby as f32, BLUE), ("Free", m.free_zero as f32, GREEN)];
            stacked_bar(ui, &parts, m.st.total as f32, 28.0, &bytes);
            ui.add_space(6.0);
            ui.label(RichText::new(format!("Compressed in memory: {} · System cache: {}", fmt_bytes(m.compressed as f64), fmt_bytes(m.st.cache as f64))).color(c_dim()).size(11.5));
        });
        panel(&mut cols[1], "Pressure", why, |_| {}, |ui| {
            ui.horizontal(|ui| {
                status_dot(ui, pcolor);
                ui.label(RichText::new(pressure).font(f_title(18.0)).color(ink(pcolor)));
            });
            ui.add_space(4.0);
            for (l, v, c, txt) in [
                ("Commit charge", commit_pct, load_color(commit_pct), format!("{} of {}", fmt_bytes(m.st.commit_total as f64), fmt_bytes(m.st.commit_limit as f64))),
                ("Physical in use", s.mem_used_pct(), load_color(s.mem_used_pct()), format!("{:.0}% of RAM", s.mem_used_pct())),
                ("Hard paging", (m.pages_sec / 20.0).min(100.0), load_color((m.pages_sec / 20.0).min(100.0)), format!("{:.0} pages/s", m.pages_sec)),
            ] {
                ui.horizontal(|ui| {
                    fixed_label(ui, 110.0, RichText::new(l).color(c_dim()).size(11.5));
                    track(ui, v / 100.0, c, (ui.available_width() - 140.0).max(40.0), 6.0);
                    ui.label(RichText::new(txt).font(f_mono(11.0)));
                });
            }
            ui.add_space(6.0);
            section_label(ui, "Memory tools");
            ui.horizontal_wrapped(|ui| {
                if ui.button("Trim working sets").on_hover_text("Asks every process to hand back memory it isn't using right now. Programs take it back as they need it, so the effect is temporary.").clicked() {
                    out.mem_tool = Some(1);
                }
                if ui.button("Flush modified list").on_hover_text("Writes changed pages waiting in memory to disk (Admin view).").clicked() {
                    out.mem_tool = Some(2);
                }
                if ui.button("Clear standby cache").on_hover_text("Drops cached file data. It frees memory at once but files are read from disk again — only useful for testing or a stuck cache (Admin view).").clicked() {
                    out.mem_tool = Some(3);
                }
            });
        });
    });
    ui.add_space(8.0);
    ui.columns(2, |cols| {
        card(&mut cols[0], "Details", |ui| {
            kv(
                ui,
                "mem_kv",
                &[
                    ("In use", format!("{} ({:.1}%)", fmt_bytes(used as f64), s.mem_used_pct())),
                    ("Available", fmt_bytes(m.st.avail as f64)),
                    ("Compressed (Memory Compression)", fmt_bytes(m.compressed as f64)),
                    ("Committed", format!("{} of {} (peak {})", fmt_bytes(m.st.commit_total as f64), fmt_bytes(m.st.commit_limit as f64), fmt_bytes(m.st.commit_peak as f64))),
                    ("System cache", fmt_bytes(m.st.cache as f64)),
                    ("Standby list", fmt_bytes(m.standby as f64)),
                    ("Modified list", fmt_bytes(m.modified as f64)),
                    ("Free + zero list", fmt_bytes(m.free_zero as f64)),
                    ("Kernel paged pool", fmt_bytes(m.pool_paged as f64)),
                    ("Kernel non-paged pool", fmt_bytes(m.pool_nonpaged as f64)),
                    ("Kernel total", fmt_bytes(m.st.kernel_total as f64)),
                    ("Page faults/s", fmt_num(m.faults_sec as u64)),
                    ("Hard paging (pages/s)", format!("{:.0}", m.pages_sec)),
                    ("Page size", fmt_bytes(m.st.page_size as f64)),
                ],
            );
        });
        card(&mut cols[1], "Top processes by memory", |ui| {
            let mut ps: Vec<_> = s.procs.values().collect();
            ps.sort_by(|a, b| b.private_bytes.cmp(&a.private_bytes));
            let maxv = ps.first().map(|p| p.private_bytes).unwrap_or(1).max(1) as f32;
            let rows: Vec<_> = ps.iter().take(14).map(|p| (p.pid, p.name.clone(), fmt_bytes(p.private_bytes as f64), p.private_bytes as f32 / maxv, format!("WS {}", fmt_bytes(p.ws as f64)))).collect();
            if let Some(pid) = proc_bars(ui, &rows, PURPLE) {
                out.open_pid = Some(pid);
            }
        });
    });
}

// ------------------------------------------------------------ disk

fn disk_page(ui: &mut Ui, cx: &Ctx, out: &mut Out, idx: usize) {
    let s = cx.s;
    if let Some(d) = s.disks.get(idx) {
        let (avg, peak, delta) = cx.stats(&d.hist_active);
        panel(ui, &format!("Disk {}", d.name), "Active time, throughput, operations, latency and queue on one time axis", |_| {}, |ui| {
            stat_row(
                ui,
                &[
                    ("Active now", format!("{:.1}%", d.active), ink(GREEN)),
                    ("Window avg / peak", format!("{avg:.0}% / {peak:.0}%"), c_text()),
                    ("Change", delta_txt(delta, " pts"), c_dim()),
                    ("Read / write", format!("{} / {}", util::fmt_rate(d.read as f64), util::fmt_rate(d.write as f64)), c_text()),
                    ("IOPS", format!("{:.0}", d.iops), c_text()),
                    ("Latency", format!("{:.2} ms", d.resp_ms), ink(if d.resp_ms > 50.0 { RED } else if d.resp_ms > 15.0 { YELLOW } else { GREEN })),
                    ("Queue", format!("{:.0}", d.queue), c_text()),
                ],
            );
            ui.add_space(6.0);
            out.take(cx.chart(ui, &[(&d.hist_active, GREEN, "Active time")], 150.0, Some(100.0), &pct));
        });
        ui.add_space(8.0);
        ui.columns(2, |cols| {
            panel(&mut cols[0], "Throughput", "Bytes per second", |_| {}, |ui| {
                out.take(cx.chart(ui, &[(&d.hist_read, TEAL, "Read"), (&d.hist_write, ORANGE, "Write")], 130.0, None, &rate));
            });
            panel(&mut cols[1], "Operations (IOPS)", "Reads and writes per second", |_| {}, |ui| {
                out.take(cx.chart(ui, &[(&d.hist_iops, CYAN, "IOPS")], 130.0, None, &|v| format!("{v:.0}")));
            });
        });
        ui.add_space(8.0);
        ui.columns(2, |cols| {
            panel(&mut cols[0], "Latency", "Average time per transfer", |_| {}, |ui| {
                out.take(cx.chart(ui, &[(&d.hist_resp, YELLOW, "Response")], 130.0, None, &|v| format!("{v:.1} ms")));
            });
            panel(&mut cols[1], "Queue length", "Requests waiting for the disk", |_| {}, |ui| {
                out.take(cx.chart(ui, &[(&d.hist_queue, PURPLE, "Queue")], 130.0, None, &|v| format!("{v:.1}")));
            });
        });
        ui.add_space(8.0);
        card(ui, "Top processes by disk", |ui| {
            let mut ps: Vec<_> = s.procs.values().collect();
            ps.sort_by(|a, b| (b.io_read_rate + b.io_write_rate).total_cmp(&(a.io_read_rate + a.io_write_rate)));
            let top = ps.first().map(|p| p.io_read_rate + p.io_write_rate).unwrap_or(1.0).max(1.0);
            let rows: Vec<_> = ps
                .iter()
                .take(10)
                .map(|p| (p.pid, p.name.clone(), util::fmt_rate((p.io_read_rate + p.io_write_rate) as f64), (p.io_read_rate + p.io_write_rate) / top, format!("R {} W {}", util::fmt_rate(p.io_read_rate as f64), util::fmt_rate(p.io_write_rate as f64))))
                .collect();
            if let Some(pid) = proc_bars(ui, &rows, GREEN) {
                out.open_pid = Some(pid);
            }
        });
    } else {
        empty_state(ui, "🖴", "No physical disk counters", "Windows reported no PhysicalDisk performance counters.");
    }
    ui.add_space(8.0);
    volumes_card(ui, s);
}

pub fn volumes_card(ui: &mut Ui, s: &State) {
    card(ui, "Drives", |ui| {
        for v in &s.volumes {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&v.root).font(f_mono(12.5)).color(c_text()));
                ui.label(RichText::new(format!("{} {} {}", v.label, v.fs, v.kind)).color(c_dim()).size(11.5));
                if v.total > 0 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("{} free of {}", fmt_bytes(v.free as f64), fmt_bytes(v.total as f64))).font(f_mono(11.0)).color(c_dim()));
                    });
                }
            });
            if v.total > 0 {
                let used = v.total - v.free;
                let f = used as f32 / v.total as f32;
                track(ui, f, load_color(f * 100.0), ui.available_width(), 6.0).on_hover_text(format!("{:.0}% used", f * 100.0));
            }
            ui.add_space(4.0);
        }
    });
}

// ------------------------------------------------------------ network

fn network_page(ui: &mut Ui, cx: &Ctx, out: &mut Out, idx: usize) {
    let s = cx.s;
    let Some(nf) = s.nets.get(idx) else {
        empty_state(ui, "🌐", "No network adapters", "No adapter reported traffic counters.");
        return;
    };
    let (rx_avg, rx_peak, _) = cx.stats(&nf.hist_rx);
    let (tx_avg, tx_peak, _) = cx.stats(&nf.hist_tx);
    panel(ui, &nf.row.alias, &nf.row.description, |_| {}, |ui| {
        stat_row(
            ui,
            &[
                ("Receive", net_rate(nf.rx as f64), ink(ORANGE)),
                ("Send", net_rate(nf.tx as f64), ink(CYAN)),
                ("Receive avg / peak", format!("{} / {}", util::fmt_rate(rx_avg as f64), util::fmt_rate(rx_peak as f64)), c_text()),
                ("Send avg / peak", format!("{} / {}", util::fmt_rate(tx_avg as f64), util::fmt_rate(tx_peak as f64)), c_text()),
                ("Link", if nf.row.speed > 0 { util::fmt_bits(nf.row.speed as f64 / 8.0) } else { "-".into() }, c_dim()),
            ],
        );
        ui.add_space(6.0);
        out.take(cx.chart(ui, &[(&nf.hist_rx, ORANGE, "Receive"), (&nf.hist_tx, CYAN, "Send")], 220.0, None, &rate));
    });
    ui.add_space(8.0);
    ui.columns(2, |cols| {
        card(&mut cols[0], "Adapter", |ui| {
            let r = &nf.row;
            kv(
                ui,
                "net_kv",
                &[
                    ("Type", crate::sys::if_type_name(r.if_type).to_string()),
                    ("Status", if r.up { "Connected".into() } else { "Disconnected".into() }),
                    ("Link speed", if r.speed > 0 { util::fmt_bits(r.speed as f64 / 8.0) } else { "-".into() }),
                    ("MAC address", r.mac.clone()),
                    ("MTU", r.mtu.to_string()),
                    ("Receive", format!("{} ({})", util::fmt_rate(nf.rx as f64), util::fmt_bits(nf.rx as f64))),
                    ("Send", format!("{} ({})", util::fmt_rate(nf.tx as f64), util::fmt_bits(nf.tx as f64))),
                    ("Received total", format!("{} in {} packets", fmt_bytes(r.in_octets as f64), fmt_num(r.in_pkts))),
                    ("Sent total", format!("{} in {} packets", fmt_bytes(r.out_octets as f64), fmt_num(r.out_pkts))),
                    ("Errors in / out", format!("{} / {}", r.in_errors, r.out_errors)),
                    ("Discards in / out", format!("{} / {}", r.in_discards, r.out_discards)),
                    ("Physical adapter", if r.hardware { "Yes".into() } else { "No (virtual)".into() }),
                ],
            );
        });
        card(&mut cols[1], "Processes with most connections", |ui| {
            let mut ps: Vec<_> = s.procs.values().filter(|p| p.connections > 0).collect();
            ps.sort_by(|a, b| b.connections.cmp(&a.connections));
            let top = ps.first().map(|p| p.connections).unwrap_or(1).max(1) as f32;
            let rows: Vec<_> = ps.iter().take(12).map(|p| (p.pid, p.name.clone(), format!("{}", p.connections), p.connections as f32 / top, String::new())).collect();
            if let Some(pid) = proc_bars(ui, &rows, ORANGE) {
                out.open_pid = Some(pid);
            }
            ui.label(RichText::new("See the Network monitor page for traffic per process and connection.").color(c_dim()).size(11.0));
        });
    });
}

// ------------------------------------------------------------ GPU

fn gpu_page(ui: &mut Ui, cx: &Ctx, out: &mut Out) {
    let s = cx.s;
    let (avg, peak, d) = cx.stats(&s.hist.gpu);
    panel(ui, "GPU", "Busiest engine over the selected window", |_| {}, |ui| {
        stat_row(
            ui,
            &[
                ("Now", format!("{:.0}%", s.gpu.total), ink(PINK)),
                ("Window avg / peak", format!("{avg:.0}% / {peak:.0}%"), c_text()),
                ("Change", delta_txt(d, " pts"), c_dim()),
                ("Dedicated memory", fmt_bytes(s.gpu.dedicated_used as f64), c_text()),
                ("Shared memory", fmt_bytes(s.gpu.shared_used as f64), c_text()),
            ],
        );
        ui.add_space(6.0);
        out.take(cx.chart(ui, &[(&s.hist.gpu, PINK, "Busiest engine")], 200.0, Some(100.0), &pct));
    });
    ui.add_space(8.0);
    card(ui, "Engines", |ui| {
        let w = ui.available_width();
        let per_row = ((w / 260.0).floor() as usize).clamp(1, 4);
        let cw = w / per_row as f32 - 10.0;
        egui::Grid::new("gpu_eng").spacing([10.0, 10.0]).show(ui, |ui| {
            for (i, (name, v)) in s.gpu.engines.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(cw);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).color(c_dim()).size(11.5));
                        ui.label(RichText::new(format!("{v:.0}%")).font(f_mono(11.5)).color(ink(load_color(*v))));
                    });
                    let h = s.gpu.engine_hist.get(name).map(|r| cx.view.take(r)).unwrap_or_default();
                    sparkline(ui, &h, PINK, egui::vec2(cw, 50.0), Some(100.0));
                });
                if (i + 1) % per_row == 0 {
                    ui.end_row();
                }
            }
        });
        if s.gpu.engines.is_empty() {
            empty_state(ui, "🎮", "No GPU engine counters", "Windows reported no GPU engine counters.");
        }
    });
    ui.add_space(8.0);
    card(ui, "Top processes by GPU", |ui| {
        let mut ps: Vec<_> = s.procs.values().filter(|p| p.gpu > 0.0 || p.gpu_dedicated > 0).collect();
        ps.sort_by(|a, b| b.gpu.total_cmp(&a.gpu).then(b.gpu_dedicated.cmp(&a.gpu_dedicated)));
        let rows: Vec<_> = ps.iter().take(10).map(|p| (p.pid, p.name.clone(), format!("{:.1}%", p.gpu), p.gpu / 100.0, fmt_bytes(p.gpu_dedicated as f64))).collect();
        if let Some(pid) = proc_bars(ui, &rows, PINK) {
            out.open_pid = Some(pid);
        }
    });
}
