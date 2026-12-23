//! Project cleaner page (like `kondo`): scan folders for software projects and reclaim the
//! space their build output and downloaded dependencies take.

use super::widgets::*;
use super::{App, Confirm};
use crate::projects::{self, Artifact, Clean, Project, Scan, KINDS};
use crate::util::{self, fmt_bytes};
use egui::{RichText, Sense, Ui};
use egui_extras::{Column, TableBuilder};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub struct ProjUi {
    pub roots: Vec<String>,
    pub input: String,
    pub scan: Option<Arc<Scan>>,
    pub results: Vec<Project>,
    pub error: Option<String>,
    /// Selected artifact folders (full paths).
    pub selected: HashSet<String>,
    pub hidden_kinds: Vec<&'static str>,
    pub older_days: u32,
    pub min_mb: u64,
    pub search: String,
    pub sort: u8,
    pub clean: Option<Arc<Clean>>,
    pub expanded: HashSet<String>,
    pub auto_started: bool,
}

impl Default for ProjUi {
    fn default() -> Self {
        Self {
            roots: projects::suggested_roots().iter().take(2).map(|p| p.to_string_lossy().to_string()).collect(),
            input: String::new(),
            scan: None,
            results: vec![],
            error: None,
            selected: HashSet::new(),
            hidden_kinds: vec![],
            older_days: 0,
            min_mb: 0,
            search: String::new(),
            sort: 0,
            clean: None,
            expanded: HashSet::new(),
            auto_started: false,
        }
    }
}

fn kind_color(k: &str) -> egui::Color32 {
    match k {
        "Rust" => ORANGE,
        "Node.js" => GREEN,
        "Python" => YELLOW,
        ".NET" | "Unity" => PURPLE,
        "Unreal Engine" | "Godot" => BLUE,
        "Maven" | "Gradle" | "SBT" => PINK,
        _ => TEAL,
    }
}

fn age(t: i64) -> String {
    if t <= 0 {
        return "-".into();
    }
    let d = (util::now_unix() - t).max(0) / 86400;
    match d {
        0 => "today".into(),
        1 => "yesterday".into(),
        2..=13 => format!("{d} days ago"),
        14..=59 => format!("{} weeks ago", d / 7),
        60..=729 => format!("{} months ago", d / 30),
        _ => format!("{} years ago", d / 365),
    }
}

/// Projects that pass the filters.
fn visible(u: &ProjUi) -> Vec<&Project> {
    let now = util::now_unix();
    let f = u.search.trim().to_lowercase();
    let mut v: Vec<&Project> = u
        .results
        .iter()
        .filter(|p| p.kinds.iter().any(|k| !u.hidden_kinds.contains(k)))
        .filter(|p| u.older_days == 0 || (p.modified > 0 && now - p.modified >= u.older_days as i64 * 86400))
        .filter(|p| p.bytes >= u.min_mb * 1_048_576)
        .filter(|p| f.is_empty() || p.path.to_string_lossy().to_lowercase().contains(&f) || p.kinds.iter().any(|k| k.to_lowercase().contains(&f)))
        .collect();
    match u.sort {
        1 => v.sort_by_key(|p| p.modified),
        2 => v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        _ => v.sort_by(|a, b| b.bytes.cmp(&a.bytes)),
    }
    v
}

fn arts_of<'a>(u: &ProjUi, p: &'a Project) -> impl Iterator<Item = &'a Artifact> {
    let hidden = u.hidden_kinds.clone();
    let kinds = p.kinds.clone();
    p.artifacts.iter().filter(move |a| {
        // an artifact belongs to at least one visible kind of this project
        kinds.iter().filter(|k| !hidden.contains(k)).any(|k| KINDS.iter().find(|x| x.name == *k).map(|x| x.artifacts.iter().any(|n| n.eq_ignore_ascii_case(&a.name))).unwrap_or(false))
    })
}

pub fn page(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    // finished scan → results
    if let Some(st) = app.proj.scan.clone() {
        if st.done.load(Ordering::SeqCst) {
            match st.result.lock().unwrap().take() {
                Some(Ok(v)) => {
                    app.proj.results = v;
                    app.proj.error = None;
                }
                Some(Err(e)) => app.proj.error = Some(e),
                None => {}
            }
            app.proj.scan = None;
            app.proj.selected.clear();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
    // finished clean-up → report and rescan the same folders
    if let Some(c) = app.proj.clean.clone() {
        if c.finished.load(Ordering::SeqCst) {
            let errs = c.errors.lock().unwrap().clone();
            let freed = c.freed.load(Ordering::SeqCst);
            app.proj.clean = None;
            if errs.is_empty() {
                app.notify(format!("Cleaned — {} freed", fmt_bytes(freed as f64)), false);
            } else {
                app.notify(format!("{} freed; {} folder(s) could not be removed: {}", fmt_bytes(freed as f64), errs.len(), errs.iter().take(2).cloned().collect::<Vec<_>>().join("; ")), true);
            }
            start_scan(app, &ctx);
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
    // first visit: search the suggested folders straight away
    if !app.proj.auto_started {
        app.proj.auto_started = true;
        if !app.proj.roots.is_empty() && app.proj.results.is_empty() {
            start_scan(app, &ctx);
        }
    }
    let busy = app.proj.scan.is_some() || app.proj.clean.is_some();
    title_bar(ui, "Project cleaner", "Find software projects and reclaim the space of their build output and downloaded dependencies (like kondo)", |_| {});
    // dropped folders become roots
    let dropped: Vec<String> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.as_ref()).filter(|p| p.is_dir()).map(|p| p.to_string_lossy().to_string()).collect());
    for d in dropped {
        if !app.proj.roots.contains(&d) {
            app.proj.roots.push(d);
        }
    }
    panel(ui, "Folders to search", "Projects are found anywhere below these folders. Drop a folder on the window to add it.", |_| {}, |ui| {
        ui.horizontal_wrapped(|ui| {
            let mut remove = None;
            for (i, r) in app.proj.roots.iter().enumerate() {
                egui::Frame::none().fill(c_card_hi()).rounding(6.0).inner_margin(egui::Margin::symmetric(8.0, 3.0)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(r).font(f_mono(11.5)));
                        if ui.small_button("✖").on_hover_text("Remove").clicked() {
                            remove = Some(i);
                        }
                    });
                });
            }
            if let Some(i) = remove {
                app.proj.roots.remove(i);
            }
            if app.proj.roots.is_empty() {
                ui.label(RichText::new("No folder chosen yet").color(c_dim()));
            }
        });
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut app.proj.input).hint_text("Add a folder, e.g. D:\\dev").desired_width(320.0));
            let add = (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) || ui.button("✚ Add").clicked();
            if add {
                let p = app.proj.input.trim().trim_matches('"').to_string();
                if std::path::Path::new(&p).is_dir() {
                    if !app.proj.roots.contains(&p) {
                        app.proj.roots.push(p);
                    }
                    app.proj.input.clear();
                } else if !p.is_empty() {
                    app.notify(format!("Folder not found: {p}"), true);
                }
            }
            ui.menu_button("Suggestions ⏷", |ui| {
                for s in projects::suggested_roots() {
                    let s = s.to_string_lossy().to_string();
                    if ui.button(&s).clicked() {
                        if !app.proj.roots.contains(&s) {
                            app.proj.roots.push(s);
                        }
                        ui.close_menu();
                    }
                }
                ui.separator();
                for v in crate::sys::volumes().iter().filter(|v| v.kind == "Fixed") {
                    if ui.button(format!("Whole drive {}", v.root)).on_hover_text("Searches the whole drive; skips Windows, Program Files and AppData").clicked() {
                        if !app.proj.roots.contains(&v.root) {
                            app.proj.roots.push(v.root.clone());
                        }
                        ui.close_menu();
                    }
                }
            });
            ui.add_space(10.0);
            if let Some(st) = &app.proj.scan {
                if ui.button("⏹ Stop").clicked() {
                    st.cancel.store(true, Ordering::SeqCst);
                }
            } else if ui.add_enabled(!busy && !app.proj.roots.is_empty(), egui::Button::new(RichText::new("🔍 Scan").strong())).clicked() {
                start_scan(app, &ctx);
            }
        });
        if let Some(st) = &app.proj.scan {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(format!("{} folders searched · {} projects · {} found so far", st.dirs.load(Ordering::Relaxed), st.found.load(Ordering::Relaxed), fmt_bytes(st.bytes.load(Ordering::Relaxed) as f64))).font(f_mono(11.5)));
            });
            ui.add(egui::Label::new(RichText::new(st.current.lock().unwrap().clone()).color(c_dim()).size(11.0)).truncate());
        }
    });
    if let Some(e) = &app.proj.error {
        notice(ui, e, RED);
    }
    if let Some(c) = &app.proj.clean {
        let total = c.total.load(Ordering::SeqCst).max(1);
        let done = c.done_items.load(Ordering::SeqCst);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("Cleaning {done} of {total} · {} freed", fmt_bytes(c.freed.load(Ordering::SeqCst) as f64)));
            track(ui, done as f32 / total as f32, GREEN, 200.0, 6.0);
        });
        ui.add(egui::Label::new(RichText::new(c.current.lock().unwrap().clone()).color(c_dim()).size(11.0)).truncate());
    }
    ui.add_space(8.0);
    if app.proj.results.is_empty() {
        if app.proj.scan.is_none() {
            empty_state(ui, "🗑", "No scan yet", "Choose folders above and press Scan. Supported: Rust, Node.js, Python, .NET, Unity, Unreal, Godot, Maven, Gradle, SBT, CMake, Haskell, PHP Composer, Dart/Flutter, Elixir, Swift, Zig, Terraform and Jupyter.");
        }
        return;
    }
    // filters
    let kinds_found: Vec<&'static str> = {
        let mut v: Vec<&'static str> = app.proj.results.iter().flat_map(|p| p.kinds.iter().copied()).collect();
        v.sort();
        v.dedup();
        v
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        search_field(ui, &mut app.proj.search, "🔍 Path or type…", 200.0);
        for k in &kinds_found {
            let n = app.proj.results.iter().filter(|p| p.kinds.contains(k)).count();
            let on = !app.proj.hidden_kinds.contains(k);
            if chip(ui, &format!("{k} {n}"), kind_color(k), on) {
                if on {
                    app.proj.hidden_kinds.push(k);
                } else {
                    app.proj.hidden_kinds.retain(|x| x != k);
                }
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Not changed for").color(c_dim()));
        segmented(ui, &mut app.proj.older_days, &[(0, "Any time"), (7, "1 week"), (30, "1 month"), (90, "3 months"), (180, "6 months"), (365, "1 year")]);
        ui.label(RichText::new("At least").color(c_dim()));
        segmented(ui, &mut app.proj.min_mb, &[(0, "Any size"), (10, "10 MB"), (100, "100 MB"), (1024, "1 GB")]);
        ui.label(RichText::new("Sort").color(c_dim()));
        segmented(ui, &mut app.proj.sort, &[(0, "Size"), (1, "Oldest"), (2, "Name")]);
    });
    let vis: Vec<Project> = visible(&app.proj).into_iter().cloned().collect();
    let shown_bytes: u64 = vis.iter().map(|p| arts_of(&app.proj, p).map(|a| a.bytes).sum::<u64>()).sum();
    let sel_items: Vec<(PathBuf, Artifact)> = vis
        .iter()
        .flat_map(|p| arts_of(&app.proj, p).filter(|a| app.proj.selected.contains(&a.path.to_string_lossy().to_string())).map(|a| (p.path.clone(), a.clone())).collect::<Vec<_>>())
        .collect();
    let sel_bytes: u64 = sel_items.iter().map(|x| x.1.bytes).sum();
    ui.add_space(4.0);
    ui.columns(3, |cols| {
        let total: u64 = app.proj.results.iter().map(|p| p.bytes).sum();
        for (i, (l, v, c)) in [
            ("Projects shown", format!("{} of {}", vis.len(), app.proj.results.len()), CYAN),
            ("Reclaimable (shown)", format!("{} of {}", fmt_bytes(shown_bytes as f64), fmt_bytes(total as f64)), PURPLE),
            ("Selected to clean", format!("{} in {} folders", fmt_bytes(sel_bytes as f64), sel_items.len()), GREEN),
        ]
        .into_iter()
        .enumerate()
        {
            egui::Frame::none().fill(c_card()).stroke(egui::Stroke::new(1.0, c_border())).rounding(look().rounding).inner_margin(egui::Margin::same(10.0)).show(&mut cols[i], |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(l).size(11.5).color(c_dim()));
                ui.label(RichText::new(v).font(f_mono(17.0)).color(ink(c)));
            });
        }
    });
    ui.add_space(4.0);
    let mut ask: Option<bool> = None;
    ui.horizontal(|ui| {
        if ui.button("Select all shown").clicked() {
            for p in &vis {
                for a in arts_of(&app.proj, p) {
                    app.proj.selected.insert(a.path.to_string_lossy().to_string());
                }
            }
        }
        if ui.button("Select none").clicked() {
            app.proj.selected.clear();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let can = !sel_items.is_empty() && !busy;
            if ui.add_enabled(can, egui::Button::new(RichText::new("Delete permanently…").color(ink(RED)))).on_hover_text("Faster, and frees the space at once. Cannot be undone.").clicked() {
                ask = Some(true);
            }
            if ui.add_enabled(can, egui::Button::new(RichText::new(format!("🗑 Clean {} to Recycle Bin", fmt_bytes(sel_bytes as f64))).strong())).clicked() {
                ask = Some(false);
            }
        });
    });
    if let Some(permanent) = ask {
        let n_proj: HashSet<&PathBuf> = sel_items.iter().map(|x| &x.0).collect();
        let text = format!(
            "{} {} build and dependency folder(s) from {} project(s), {} in total?\n\nThese are recreated by the project's tools (cargo build, npm install, dotnet build, …) the next time you build. Source code and settings are not touched.{}",
            if permanent { "Permanently delete" } else { "Move to the Recycle Bin" },
            sel_items.len(),
            n_proj.len(),
            fmt_bytes(sel_bytes as f64),
            if permanent { "\n\nThis cannot be undone." } else { "\n\nFolders too big for the Recycle Bin are deleted permanently by Windows." }
        );
        app.confirm = Some(Confirm::Projects(text, permanent));
    }
    ui.add_space(4.0);
    let mut open: Option<String> = None;
    let mut toggle: Vec<(String, bool)> = vec![];
    let mut expand: Option<String> = None;
    TableBuilder::new(ui)
        .id_salt("proj_table")
        .striped(true)
        .resizable(true)
        .sense(Sense::click())
        .auto_shrink([false, false])
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::exact(26.0))
        .column(Column::initial(210.0).clip(true))
        .column(Column::initial(160.0).clip(true))
        .column(Column::initial(90.0))
        .column(Column::initial(110.0))
        .column(Column::initial(220.0).clip(true))
        .column(Column::remainder().clip(true))
        .header(22.0, |mut h| {
            for t in ["", "Project", "Type", "Size", "Last change", "Folders to clean", "Location"] {
                h.col(|ui| {
                    ui.label(RichText::new(t).size(12.0).color(c_dim()));
                });
            }
        })
        .body(|body| {
            body.rows(row_h(), vis.len(), |mut row| {
                let p = &vis[row.index()];
                let arts: Vec<&Artifact> = arts_of(&app.proj, p).collect();
                let keys: Vec<String> = arts.iter().map(|a| a.path.to_string_lossy().to_string()).collect();
                let n_sel = keys.iter().filter(|k| app.proj.selected.contains(*k)).count();
                let bytes: u64 = arts.iter().map(|a| a.bytes).sum();
                row.set_selected(n_sel > 0);
                row.col(|ui| {
                    let mut on = n_sel == keys.len() && !keys.is_empty();
                    let cb = egui::Checkbox::new(&mut on, "").indeterminate(n_sel > 0 && n_sel < keys.len());
                    if ui.add(cb).changed() {
                        for k in &keys {
                            toggle.push((k.clone(), on));
                        }
                    }
                });
                row.col(|ui| {
                    ui.add(egui::Label::new(RichText::new(&p.name).color(c_text())).truncate());
                });
                row.col(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    for k in &p.kinds {
                        pill(ui, k, kind_color(k));
                    }
                });
                row.col(|ui| {
                    ui.label(RichText::new(fmt_bytes(bytes as f64)).font(f_mono(12.0)).color(ink(if bytes >= 1 << 30 { RED } else if bytes >= 100 << 20 { YELLOW } else { c_text() })));
                });
                row.col(|ui| {
                    ui.label(RichText::new(age(p.modified)).color(c_dim())).on_hover_text(if p.modified > 0 { util::fmt_time(p.modified) } else { String::new() });
                });
                row.col(|ui| {
                    let names = arts.iter().map(|a| format!("{} ({})", a.name, fmt_bytes(a.bytes as f64))).collect::<Vec<_>>().join(", ");
                    ui.add(egui::Label::new(RichText::new(names).font(f_mono(11.0))).truncate());
                });
                row.col(|ui| {
                    ui.add(egui::Label::new(RichText::new(p.path.to_string_lossy()).color(c_dim()).size(11.5)).truncate());
                });
                let r = row.response();
                if r.clicked() {
                    expand = Some(p.path.to_string_lossy().to_string());
                }
                r.context_menu(|ui| {
                    ui.label(RichText::new(&p.name).strong());
                    ui.separator();
                    for a in &arts {
                        let k = a.path.to_string_lossy().to_string();
                        let mut on = app.proj.selected.contains(&k);
                        if ui.checkbox(&mut on, format!("{}  {} · {} files", a.name, fmt_bytes(a.bytes as f64), a.files)).changed() {
                            toggle.push((k, on));
                        }
                    }
                    ui.separator();
                    if ui.button("📂 Open project folder").clicked() {
                        open = Some(p.path.to_string_lossy().to_string());
                        ui.close_menu();
                    }
                });
            });
        });
    for (k, on) in toggle {
        if on {
            app.proj.selected.insert(k);
        } else {
            app.proj.selected.remove(&k);
        }
    }
    if let Some(e) = expand {
        // a click toggles the whole project
        if let Some(p) = vis.iter().find(|p| p.path.to_string_lossy() == e) {
            let keys: Vec<String> = arts_of(&app.proj, p).map(|a| a.path.to_string_lossy().to_string()).collect();
            let all = keys.iter().all(|k| app.proj.selected.contains(k));
            for k in keys {
                if all {
                    app.proj.selected.remove(&k);
                } else {
                    app.proj.selected.insert(k);
                }
            }
        }
    }
    if let Some(p) = open {
        util::open_path(std::path::Path::new(&p));
    }
}

fn start_scan(app: &mut App, ctx: &egui::Context) {
    let roots: Vec<PathBuf> = app.proj.roots.iter().map(PathBuf::from).collect();
    app.proj.error = None;
    app.proj.scan = Some(projects::start_scan(roots, ctx.clone()));
}

/// Run the confirmed clean-up of the selected folders.
pub fn run_clean(app: &mut App, ctx: &egui::Context, permanent: bool) {
    let vis: Vec<Project> = visible(&app.proj).into_iter().cloned().collect();
    let items: Vec<(PathBuf, Artifact)> = vis
        .iter()
        .flat_map(|p| arts_of(&app.proj, p).filter(|a| app.proj.selected.contains(&a.path.to_string_lossy().to_string())).map(|a| (p.path.clone(), a.clone())).collect::<Vec<_>>())
        .collect();
    if items.is_empty() {
        return;
    }
    app.proj.clean = Some(projects::start_clean(items, permanent, ctx.clone()));
}
