//! Intelligence pages: health report & recommendations, bottlenecks, behaviour,
//! leak candidates, startup analysis and correlated events.

use super::widgets::*;
use super::{App, Page};
use crate::intel::{self, Finding};
use crate::queries::{self, Rows};
use crate::util::{self, fmt_bytes, jf64, jstr, Job};
use egui::{RichText, Ui};

#[derive(Default)]
pub struct InsightsUi {
    pub boot: Job<Rows>,
    pub beh_filter: String,
    pub plan_name: Job<String>,
    /// Selected factor in the health breakdown.
    pub factor: usize,
    /// Health score history window in samples.
    pub trend_points: usize,
}

fn findings(ui: &mut Ui, list: &[Finding]) {
    for f in list {
        egui::Frame::none()
            .fill(c_card())
            .rounding(8.0)
            .stroke(egui::Stroke::new(1.0, sev_color(f.severity).gamma_multiply(0.6)))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    pill(ui, sev_label(f.severity), sev_color(f.severity));
                    pill(ui, f.area, BLUE);
                    ui.label(RichText::new(&f.title).strong().size(14.5));
                });
                if !f.detail.is_empty() {
                    ui.label(RichText::new(&f.detail).color(c_dim()));
                }
                if !f.advice.is_empty() {
                    ui.label(RichText::new(format!("➡ {}", f.advice)).color(GREEN));
                }
            });
        ui.add_space(4.0);
    }
}

pub fn write_report(app: &mut App, open: bool) {
    let startup_n = app.manage.startup.take_ok().map(|r| r.iter().filter(|x| jstr(x, "State") != "Disabled").count());
    let plan = app.insights.plan_name.take_ok();
    let html = {
        let s = app.shared.lock().unwrap();
        let recs = intel::recommendations(&s, startup_n, plan.as_deref());
        intel::report_html(&s, &recs)
    };
    let path = util::sub_dir("reports").join(format!("health-report-{}.html", util::stamp()));
    match std::fs::write(&path, html) {
        Ok(()) => {
            app.shared.lock().unwrap().log("Report", crate::collector::Severity::Info, format!("Health report saved to {}", path.display()), None);
            if open {
                crate::sys::shell_open("open", &path.to_string_lossy(), "");
            }
            app.notify("Health report saved", false);
        }
        Err(e) => app.notify(format!("Could not save the report: {e}"), true),
    }
}

/// Where an area's evidence lives: its history ring, colour, unit and the page that explains it.
fn area_evidence<'a>(s: &'a crate::collector::State, area: &str) -> Option<(&'a crate::util::Ring, egui::Color32, &'static str, Option<f32>)> {
    match area {
        "CPU" | "CPU load" => Some((&s.hist.cpu, CYAN, "%", Some(100.0))),
        "Memory" => Some((&s.hist.mem, PURPLE, "%", Some(100.0))),
        "Disk" | "Disk activity" => Some((&s.hist.disk, GREEN, "%", Some(100.0))),
        "GPU" => Some((&s.hist.gpu, PINK, "%", Some(100.0))),
        "Network" => Some((&s.hist.net_rx, ORANGE, "B/s", None)),
        "Thermal" | "Temperature" => Some((&s.hist.temp, ORANGE, "°C", None)),
        _ => None,
    }
}

fn area_page(area: &str) -> Option<(Page, Option<super::perf::PerfTab>)> {
    use super::perf::PerfTab;
    Some(match area {
        "CPU" | "CPU load" => (Page::Performance, Some(PerfTab::Cpu)),
        "Memory" => (Page::Performance, Some(PerfTab::Memory)),
        "Disk" | "Disk activity" => (Page::Performance, Some(PerfTab::Disk)),
        "GPU" => (Page::Performance, Some(PerfTab::Gpu)),
        "Network" => (Page::Performance, Some(PerfTab::Network)),
        "Thermal" | "Temperature" => (Page::Sensors, None),
        "Startup" => (Page::StartupAnalysis, None),
        "Power" => (Page::Power, None),
        "Leaks" => (Page::Leaks, None),
        "Processes" => (Page::Processes, None),
        "Free space" => (Page::DiskSpace, None),
        "Alerts" => (Page::Alerts, None),
        _ => return None,
    })
}

fn sev_rank(s: crate::collector::Severity) -> u8 {
    match s {
        crate::collector::Severity::Critical => 0,
        crate::collector::Severity::Warning => 1,
        crate::collector::Severity::Info => 2,
    }
}

pub fn health(app: &mut App, ui: &mut Ui, ctx: &egui::Context) {
    if app.insights.trend_points == 0 {
        app.insights.trend_points = 900;
    }
    app.insights.plan_name.ensure(ctx, || {
        let o = util::run_hidden("powercfg", &["/getactivescheme"])?;
        Ok(o.split('(').nth(1).map(|x| x.trim_end().trim_end_matches(')').to_string()).unwrap_or_default())
    });
    let startup_n = app.manage.startup.take_ok().map(|r| r.iter().filter(|x| jstr(x, "State") != "Disabled").count());
    app.manage.startup.ensure(ctx, queries::startup);
    let plan = app.insights.plan_name.take_ok();
    let mut save = false;
    title_bar(ui, "Health Intelligence", "One score for the whole PC, what drags it down, what changed and what to do", |ui| {
        if ui.button("📂 Reports folder").clicked() {
            util::open_path(&util::sub_dir("reports"));
        }
        if ui.button("💾 Save report and open it").on_hover_text("Writes a self-contained web page with the score, breakdown and recommendations").clicked() {
            save = true;
        }
    });
    if save {
        write_report(app, true);
    }
    let shared = app.shared.clone();
    let s = shared.lock().unwrap();
    let h = intel::health(&s);
    let mut recs = intel::recommendations(&s, startup_n, plan.as_deref());
    recs.sort_by_key(|f| sev_rank(f.severity));
    let window = app.insights.trend_points.max(60);
    let trend = intel::health_trend(&s, window);
    let anomalies = intel::correlations(&s);
    let mut go: Option<(Page, Option<super::perf::PerfTab>)> = None;
    let mut zoom: Option<TimeView> = None;
    let sel = app.insights.factor.min(h.parts.len().saturating_sub(1));
    egui::ScrollArea::vertical().id_salt("health").auto_shrink([false, false]).show(ui, |ui| {
        ui.columns(3, |cols| {
            // score
            panel(&mut cols[0], "Health score", "Weighted from seven factors", |_| {}, |ui| {
                ui.set_min_height(250.0);
                ui.vertical_centered(|ui| {
                    gauge(ui, h.score as f32, 170.0, score_color(h.score), &h.score.to_string(), score_label(h.score));
                });
                let (lo, hi) = trend.iter().fold((f32::MAX, 0.0f32), |a, v| (a.0.min(*v), a.1.max(*v)));
                if trend.len() > 2 {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        stat(ui, "Lowest in window", &format!("{lo:.0}"), ink(score_color(lo as u32)));
                        stat(ui, "Highest", &format!("{hi:.0}"), c_text());
                        stat(ui, "Factors below 80", &h.parts.iter().filter(|p| p.1 < 80).count().to_string(), c_text());
                    });
                }
            });
            // breakdown
            panel(&mut cols[1], "Breakdown", "Click a factor to see its evidence", |_| {}, |ui| {
                ui.set_min_height(250.0);
                let weights = [25, 20, 15, 15, 10, 10, 5];
                for (i, (n, sc, d)) in h.parts.iter().enumerate() {
                    let on = i == sel;
                    let r = egui::Frame::none()
                        .fill(if on { wash(score_color(*sc), 0.12) } else { egui::Color32::TRANSPARENT })
                        .rounding(6.0)
                        .inner_margin(egui::Margin::symmetric(6.0, 3.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                fixed_label(ui, 96.0, RichText::new(*n).color(if on { c_text() } else { c_dim() }));
                                track(ui, *sc as f32 / 100.0, score_color(*sc), (ui.available_width() - 76.0).max(40.0), 6.0);
                                ui.label(RichText::new(format!("{sc:>3}")).font(f_mono(11.5)).color(ink(score_color(*sc))));
                                ui.label(RichText::new(format!("{}%", weights.get(i).copied().unwrap_or(0))).size(10.0).color(c_dim())).on_hover_text("Weight in the score");
                            });
                        });
                    if r.response.interact(egui::Sense::click()).on_hover_text(d.as_str()).clicked() {
                        app.insights.factor = i;
                    }
                }
            });
            // evidence for the selected factor
            let (name, sc, detail) = h.parts.get(sel).cloned().unwrap_or(("", 100, String::new()));
            panel(&mut cols[2], &format!("Evidence — {name}"), &detail, |ui| {
                if area_page(name).is_some() && ui.small_button("Open ➡").clicked() {
                    go = area_page(name);
                }
            }, |ui| {
                ui.set_min_height(250.0);
                ui.horizontal(|ui| {
                    pill(ui, &format!("score {sc}"), score_color(sc));
                    pill(ui, score_label(sc), score_color(sc));
                });
                ui.add_space(4.0);
                if let Some((ring, color, unit, max)) = area_evidence(&s, name) {
                    let v = TimeView::live(window.min(ring.len().max(2)));
                    let series = [Series { data: v.take(ring), color, label: name }];
                    let f = move |x: f32| if unit == "%" { format!("{x:.0}%") } else if unit == "°C" { format!("{x:.0} °C") } else { util::fmt_rate(x as f64) };
                    let mut spec = ChartSpec::new(&series, 150.0, v, &f);
                    spec.max = max;
                    spec.times = Some(&s.hist.times);
                    spec.link = Some("health");
                    if let Some(a) = chart_ex(ui, &spec).clicked_ago {
                        zoom = Some(TimeView { points: 120, end_ago: a.saturating_sub(60) });
                    }
                } else if name == "Free space" {
                    for v in s.volumes.iter().filter(|v| v.total > 0 && v.kind == "Fixed") {
                        let free = v.free as f32 / v.total as f32;
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&v.root).font(f_mono(12.0)));
                            track(ui, 1.0 - free, load_color((1.0 - free) * 100.0), (ui.available_width() - 120.0).max(40.0), 6.0);
                            ui.label(RichText::new(format!("{:.0}% free", free * 100.0)).font(f_mono(11.0)));
                        });
                    }
                } else if name == "Alerts" {
                    if s.alerts.is_empty() {
                        empty_state(ui, "✔", "No alerts", "Rules raise alerts here when a threshold is crossed.");
                    }
                    for a in s.alerts.iter().rev().filter(|a| !a.acknowledged).take(6) {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("⏺").color(sev_color(a.severity)));
                            ui.label(RichText::new(util::fmt_clock(a.time)).font(f_mono(11.0)).color(c_dim()));
                            ui.add(egui::Label::new(&a.title).truncate());
                        });
                    }
                } else {
                    ui.label(RichText::new(format!("Windows has been running for {}.", util::fmt_dur(s.sys.uptime))).color(c_dim()));
                    ui.label(RichText::new("Long uptimes collect leaked memory and pending updates; the score starts dropping after 7 days.").color(c_dim()).size(11.5));
                }
            });
        });
        ui.add_space(10.0);
        // trend
        panel(
            ui,
            "Score history",
            "Recomputed for every sample from recorded CPU, memory, disk and temperature history (space, alerts and uptime as they are now)",
            |ui| {
                segmented(ui, &mut app.insights.trend_points, &[(300, "5 min"), (900, "15 min"), (3600, "1 hour")]);
            },
            |ui| {
                if trend.len() < 3 {
                    empty_state(ui, "🕘", "Collecting history", "The trend appears after a few samples.");
                } else {
                    let v = TimeView::live(trend.len());
                    let series = [Series { data: trend.clone(), color: GREEN, label: "Score" }];
                    let markers = timeline_markers(&s, v);
                    let mut spec = ChartSpec::new(&series, 150.0, v, &|x| format!("{x:.0}"));
                    spec.max = Some(100.0);
                    spec.times = Some(&s.hist.times);
                    spec.markers = &markers;
                    spec.link = Some("health");
                    if let Some(a) = chart_ex(ui, &spec).clicked_ago {
                        zoom = Some(TimeView { points: 120, end_ago: a.saturating_sub(60) });
                    }
                }
            },
        );
        ui.add_space(10.0);
        ui.columns(2, |cols| {
            // anomalies
            panel(&mut cols[0], "Anomalies", "Spikes far above normal (average + 2 standard deviations) and what happened within ±5 s", |_| {}, |ui| {
                if anomalies.is_empty() {
                    empty_state(ui, "✔", "No anomalies detected", "Nothing has spiked far above its normal level in the recorded history.");
                }
                for a in anomalies.iter().take(8) {
                    let r = egui::Frame::none().fill(c_bg()).rounding(6.0).inner_margin(egui::Margin::symmetric(8.0, 5.0)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            pill(ui, a.metric, INTEL);
                            ui.label(RichText::new(util::fmt_clock(a.time)).font(f_mono(11.5)).color(c_dim()));
                            ui.label(RichText::new(format!("{:.0}%", a.value)).font(f_mono(12.0)).color(ink(load_color(a.value))));
                            ui.label(RichText::new(if a.related.is_empty() { "no related events".to_string() } else { format!("{} related events", a.related.len()) }).size(11.0).color(c_dim()));
                        });
                        for e in a.related.iter().take(3) {
                            ui.add(egui::Label::new(RichText::new(format!("• {e}")).size(11.0).color(c_dim())).truncate());
                        }
                    });
                    if r.response.interact(egui::Sense::click()).on_hover_text("Open this moment in the Performance observatory").clicked() {
                        if let Some(ago) = ago_of(&s.hist.times, a.time) {
                            zoom = Some(TimeView { points: 120, end_ago: ago.saturating_sub(60) });
                        }
                    }
                    ui.add_space(4.0);
                }
            });
            // recommendations
            panel(&mut cols[1], "Recommendations", "Most important first, each with the evidence behind it", |_| {}, |ui| {
                for (i, f) in recs.iter().enumerate() {
                    let c = sev_color(f.severity);
                    egui::Frame::none()
                        .fill(c_bg())
                        .stroke(egui::Stroke::new(1.0, wash(c, 0.5)))
                        .rounding(6.0)
                        .inner_margin(egui::Margin::same(9.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("{}", i + 1)).font(f_mono(13.0)).color(ink(c)));
                                pill(ui, sev_label(f.severity), c);
                                pill(ui, f.area, INTEL);
                                ui.add(egui::Label::new(RichText::new(&f.title).strong()).truncate());
                                if let Some(dest) = area_page(f.area) {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("Open ➡").clicked() {
                                            go = Some(dest);
                                        }
                                    });
                                }
                            });
                            if !f.detail.is_empty() {
                                ui.label(RichText::new(format!("Evidence: {}", f.detail)).color(c_dim()).size(11.5));
                            }
                            if let Some((ring, color, _, max)) = area_evidence(&s, f.area) {
                                sparkline(ui, &ring.to_vec(300), color, egui::vec2(ui.available_width(), 28.0), max).on_hover_text("Last 5 minutes");
                            }
                            if !f.advice.is_empty() {
                                ui.label(RichText::new(format!("➡ {}", f.advice)).color(ink(GREEN)));
                            }
                        });
                    ui.add_space(4.0);
                }
            });
        });
    });
    drop(s);
    if let Some((p, tab)) = go {
        app.page = p;
        if let Some(t) = tab {
            app.perf.tab = t;
        }
    }
    if let Some(z) = zoom {
        app.perf.zoom = Some(z);
        app.page = Page::Performance;
    }
}

pub fn bottlenecks(app: &mut App, ui: &mut Ui) {
    page_header(ui, "Bottleneck detection", "Checks CPU, run queue, driver time, memory, commit, paging, each disk, free space, network links, GPU, heat and throttling.");
    let s = app.shared.lock().unwrap();
    let list = intel::bottlenecks(&s);
    let n = 120;
    egui::ScrollArea::vertical().id_salt("bn").auto_shrink([false, false]).show(ui, |ui| {
        if list.is_empty() {
            notice(ui, "✔ No bottleneck right now. Everything has headroom.", GREEN);
        }
        findings(ui, &list);
        ui.add_space(6.0);
        ui.columns(4, |cols| {
            let items: [(&str, Vec<f32>, egui::Color32); 4] = [("CPU", s.hist.cpu.to_vec(n), CYAN), ("Memory", s.hist.mem.to_vec(n), PURPLE), ("Disk", s.hist.disk.to_vec(n), GREEN), ("GPU", s.hist.gpu.to_vec(n), PINK)];
            for (i, (l, d, c)) in items.into_iter().enumerate() {
                card(&mut cols[i], l, |ui| {
                    let avg = d.iter().sum::<f32>() / d.len().max(1) as f32;
                    let mx = d.iter().cloned().fold(0.0, f32::max);
                    ui.label(format!("avg {avg:.0}%  •  peak {mx:.0}%"));
                    sparkline(ui, &d, c, egui::vec2(ui.available_width(), 50.0), Some(100.0));
                });
            }
        });
        ui.add_space(6.0);
        card(ui, "Key signals", |ui| {
            kv(
                ui,
                "sig",
                &[
                    ("Processor queue", format!("{:.0} threads waiting ({} logical processors)", s.sys.proc_queue, s.ncpu)),
                    ("Driver time (DPC + interrupts)", format!("{:.2}%", s.cpu_dpc + s.cpu_interrupt)),
                    ("Hard paging", format!("{:.0} pages/s", s.mem.pages_sec)),
                    ("Commit", format!("{} of {}", fmt_bytes(s.mem.st.commit_total as f64), fmt_bytes(s.mem.st.commit_limit as f64))),
                    ("Slowest disk response", s.disks.iter().map(|d| format!("{} {:.1} ms", d.name, d.resp_ms)).collect::<Vec<_>>().join(", ")),
                    ("CPU speed vs base", format!("{:.0}%", s.sys.perf_pct)),
                    ("Hottest sensor", if s.temps.is_empty() { "-".into() } else { format!("{:.0} °C", s.max_temp()) }),
                ],
            );
        });
    });
}

pub fn behaviour(app: &mut App, ui: &mut Ui) {
    page_header(ui, "Process behaviour analysis", "Each process classified from its recent history: CPU-bound, bursty, disk-heavy, growing memory/handles/threads, network-chatty, idle…");
    search_field(ui, &mut app.insights.beh_filter, "Filter by name or trait…", 280.0);
    let s = app.shared.lock().unwrap();
    let list = intel::behaviour(&s);
    drop(s);
    let f = app.insights.beh_filter.to_lowercase();
    let list: Vec<_> = list.into_iter().filter(|b| f.is_empty() || b.name.to_lowercase().contains(&f) || b.traits.iter().any(|t| t.to_lowercase().contains(&f))).collect();
    if list.is_empty() && f.is_empty() {
        notice(ui, "Collecting history… each process is classified after about 10 samples (10 seconds at the default speed).", BLUE);
    }
    let mut open = None;
    egui_extras::TableBuilder::new(ui)
        .id_salt("beh")
        .striped(true)
        .resizable(true)
        .auto_shrink([false, false])
        .column(egui_extras::Column::initial(180.0))
        .column(egui_extras::Column::initial(60.0))
        .column(egui_extras::Column::initial(300.0))
        .column(egui_extras::Column::initial(80.0))
        .column(egui_extras::Column::initial(110.0))
        .column(egui_extras::Column::initial(100.0))
        .column(egui_extras::Column::remainder())
        .header(20.0, |mut h| {
            for t in ["Process", "PID", "Traits", "Avg CPU", "Memory trend", "Handles/min", "Summary"] {
                h.col(|ui| {
                    ui.add(egui::Label::new(RichText::new(t).strong()).truncate());
                });
            }
        })
        .body(|body| {
            body.rows(row_h(), list.len(), |mut row| {
                let b = &list[row.index()];
                row.col(|ui| {
                    if ui.link(&b.name).clicked() {
                        open = Some(b.pid);
                    }
                });
                row.col(|ui| {
                    ui.label(b.pid.to_string());
                });
                row.col(|ui| {
                    ui.horizontal(|ui| {
                        for t in &b.traits {
                            let c = match *t {
                                "CPU-bound" | "Memory growing" | "Handles growing" | "Threads growing" => ORANGE,
                                "Bursty" | "Disk-heavy" | "Page-fault heavy" => YELLOW,
                                "Idle" | "Steady" => c_dim(),
                                "Suspended" => PURPLE,
                                _ => BLUE,
                            };
                            pill(ui, t, c);
                        }
                    });
                });
                row.col(|ui| {
                    ui.label(format!("{:.1}%", b.cpu_avg));
                });
                row.col(|ui| {
                    ui.label(RichText::new(format!("{:+.2} MB/min", b.mem_trend_mb_min)).color(if b.mem_trend_mb_min > 2.0 { ORANGE } else { c_text() }));
                });
                row.col(|ui| {
                    ui.label(format!("{:+.1}", b.handle_trend));
                });
                row.col(|ui| {
                    ui.label(RichText::new(&b.summary).color(c_dim()).size(12.0));
                });
            });
        });
    if let Some(pid) = open {
        app.procs.selected = Some(pid);
        app.procs.tab = super::processes::Tab::Performance;
        app.page = Page::Processes;
    }
}

pub fn leaks(app: &mut App, ui: &mut Ui) {
    page_header(ui, "Memory leak candidates", "Processes whose private memory, handles or threads keep rising steadily (straight-line fit over the last few minutes).");
    let s = app.shared.lock().unwrap();
    let list = intel::leak_candidates(&s);
    let samples = s.hist.cpu.len();
    ui.label(RichText::new(format!("Watching {} processes; analysis needs at least 30 samples per process ({samples} collected so far). Longer running time gives better answers.", s.procs.len())).color(c_dim()));
    let mut open = None;
    egui::ScrollArea::vertical().id_salt("leaks").auto_shrink([false, false]).show(ui, |ui| {
        if list.is_empty() {
            notice(ui, "✔ Nothing is growing steadily right now.", GREEN);
        }
        for l in &list {
            let hist: Vec<f32> = s.procs.get(&l.pid).map(|p| match l.kind {
                "Handles" => p.hist_handles.to_vec(300),
                "Threads" => p.hist_threads.to_vec(300),
                _ => p.hist_mem.to_vec(300),
            }).unwrap_or_default();
            card(ui, "", |ui| {
                ui.horizontal(|ui| {
                    pill(ui, l.kind, ORANGE);
                    if ui.link(RichText::new(format!("{} (PID {})", l.name, l.pid)).strong().size(15.0)).clicked() {
                        open = Some(l.pid);
                    }
                    let (rate, now, grown) = if l.kind == "Private memory" {
                        (format!("{:+.2} MB/min", l.growth_per_min / 1048576.0), fmt_bytes(l.now), fmt_bytes(l.grown))
                    } else {
                        (format!("{:+.1}/min", l.growth_per_min), format!("{:.0}", l.now), format!("{:.0}", l.grown))
                    };
                    ui.label(format!("grows {rate}  •  now {now}  •  +{grown} over {} samples  •  fit {:.0}%", l.samples, l.r2 * 100.0));
                });
                sparkline(ui, &hist, ORANGE, egui::vec2(ui.available_width(), 50.0), None);
            });
            ui.add_space(4.0);
        }
    });
    drop(s);
    if let Some(pid) = open {
        app.procs.selected = Some(pid);
        app.procs.tab = super::processes::Tab::History;
        app.page = Page::Processes;
    }
}

pub fn startup_analysis(app: &mut App, ui: &mut Ui, ctx: &egui::Context) {
    page_header(ui, "Startup analysis", "How much starts with Windows, its estimated cost, and how long recent boots took.");
    app.manage.startup.ensure(ctx, queries::startup);
    app.insights.boot.ensure(ctx, queries::boot_performance);
    if !job_status(ui, &app.manage.startup) {
        return;
    }
    let rows = app.manage.startup.take_ok().unwrap_or_default();
    let s = app.shared.lock().unwrap();
    let mut scored: Vec<(String, String, String, &'static str, String)> = vec![];
    for r in &rows {
        if jstr(r, "State") == "Disabled" {
            continue;
        }
        let exe = jstr(r, "Executable").to_lowercase();
        let file = exe.rsplit('\\').next().unwrap_or("").to_string();
        let running = s.procs.values().find(|p| !file.is_empty() && p.name.to_lowercase() == file);
        let size = jf64(r, "FileSize");
        let mut score = 0.0;
        if let Some(p) = running {
            score += p.private_bytes as f64 / 1048576.0 / 50.0;
            score += p.cpu_time / 30.0;
        }
        score += size / 1048576.0 / 20.0;
        if jstr(r, "Kind") == "Auto-start service" {
            score += 1.0;
        }
        let impact = if score > 4.0 { "High" } else if score > 1.5 { "Medium" } else { "Low" };
        let now = running.map(|p| format!("running: {} memory, {:.0}s CPU so far", fmt_bytes(p.private_bytes as f64), p.cpu_time)).unwrap_or_else(|| "not running now".into());
        scored.push((jstr(r, "Name"), jstr(r, "Kind"), jstr(r, "Publisher"), impact, now));
    }
    drop(s);
    let high = scored.iter().filter(|x| x.3 == "High").count();
    let med = scored.iter().filter(|x| x.3 == "Medium").count();
    ui.horizontal(|ui| {
        pill(ui, &format!("{} enabled entries", scored.len()), BLUE);
        pill(ui, &format!("{high} high impact"), if high > 0 { RED } else { GREEN });
        pill(ui, &format!("{med} medium"), YELLOW);
        if ui.link("Manage startup apps ➡").clicked() {
            app.page = Page::Startup;
        }
    });
    ui.label(RichText::new("Impact is estimated from file size and, if it's running now, its memory and CPU use since boot.").color(c_dim()).size(12.0));
    ui.columns(2, |cols| {
        card(&mut cols[0], "Startup entries by estimated impact", |ui| {
            let mut sc = scored.clone();
            sc.sort_by_key(|x| match x.3 {
                "High" => 0,
                "Medium" => 1,
                _ => 2,
            });
            egui::ScrollArea::vertical().id_salt("sa").max_height(500.0).show(ui, |ui| {
                for (n, k, p, imp, now) in sc {
                    ui.horizontal(|ui| {
                        pill(ui, imp, match imp {
                            "High" => RED,
                            "Medium" => YELLOW,
                            _ => GREEN,
                        });
                        ui.label(RichText::new(n).strong());
                        ui.label(RichText::new(format!("{k} • {p}")).color(c_dim()).size(11.5));
                    });
                    ui.label(RichText::new(now).color(c_dim()).size(11.5));
                }
            });
        });
        card(&mut cols[1], "Recent boots (Windows boot performance log)", |ui| {
            let ok = job_status(ui, &app.insights.boot);
            if ok {
                let b = app.insights.boot.take_ok().unwrap_or_default();
                if b.is_empty() {
                    ui.label(RichText::new("No boot measurements available (this log needs the Admin view).").color(c_dim()));
                }
                for e in b {
                    let total = jf64(&e, "BootMs") / 1000.0;
                    let main = jf64(&e, "MainPathMs") / 1000.0;
                    let post = jf64(&e, "PostBootMs") / 1000.0;
                    ui.horizontal(|ui| {
                        ui.label(jstr(&e, "Time"));
                        bar(ui, (total / 120.0) as f32, load_color((total / 120.0 * 100.0) as f32), &format!("{total:.0} s"), 120.0);
                        ui.label(RichText::new(format!("until desktop {main:.0}s, settling {post:.0}s")).color(c_dim()).size(11.5));
                    });
                }
            }
        });
    });
}

pub fn correlations(app: &mut App, ui: &mut Ui) {
    page_header(ui, "Correlated event detection", "Spikes in CPU, memory, disk or GPU matched with what happened within ±5 seconds (process starts, exits, automation…).");
    let s = app.shared.lock().unwrap();
    let list = intel::correlations(&s);
    drop(s);
    egui::ScrollArea::vertical().id_salt("corr").auto_shrink([false, false]).show(ui, |ui| {
        if list.is_empty() {
            notice(ui, "No unusual spikes yet. Leave the app running; spikes are found against the recent average.", BLUE);
        }
        for c in &list {
            card(ui, "", |ui| {
                ui.horizontal(|ui| {
                    pill(ui, c.metric, ORANGE);
                    ui.label(RichText::new(format!("{} spike to {:.0}% at {}", c.metric, c.value, util::fmt_time(c.time))).strong());
                });
                if c.related.is_empty() {
                    ui.label(RichText::new("Nothing else happened at the same moment — likely work inside an already running app.").color(c_dim()));
                } else {
                    for r in &c.related {
                        ui.label(RichText::new(format!("⏵ {r}")).color(CYAN));
                    }
                }
            });
            ui.add_space(4.0);
        }
    });
}
