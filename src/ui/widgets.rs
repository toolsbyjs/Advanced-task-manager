//! Component library of the "Graphite + Aurora" design system: panels, metric cards,
//! gauges, segmented controls, chips, stacked bars, key/value lists and JSON tables.
//! Tokens (colours, fonts) are in `theme.rs`, charts in `charts.rs`; both are re-exported
//! here so pages only need `use super::widgets::*`.

pub use super::charts::*;
pub use super::theme::*;
use crate::util::{self, json_str, Ring};
use egui::{Align2, Color32, CursorIcon, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2};
use serde_json::Value;

// ------------------------------------------------------------ surfaces

/// The frame of a floating panel: card fill, hairline border, soft shadow ("glass").
pub fn panel_frame() -> egui::Frame {
    let l = look();
    let mut f = egui::Frame::none().fill(l.card).rounding(l.rounding).stroke(Stroke::new(1.0, l.border)).inner_margin(egui::Margin::same(12.0));
    if l.glass {
        f = f.shadow(egui::Shadow { offset: Vec2::new(0.0, 3.0), blur: 14.0, spread: 0.0, color: Color32::from_black_alpha(if l.light { 14 } else { 70 }) });
    }
    f
}

/// Faint top highlight that gives panels their glassy edge.
fn sheen(ui: &Ui, rect: Rect) {
    let l = look();
    if !l.glass || l.contrast {
        return;
    }
    let r = l.rounding;
    let a = Pos2::new(rect.left() + r, rect.top() + 0.5);
    let b = Pos2::new(rect.right() - r, rect.top() + 0.5);
    let c = if l.light { Color32::from_white_alpha(200) } else { Color32::from_white_alpha(14) };
    ui.painter().line_segment([a, b], Stroke::new(1.0, c));
}

pub fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let r = panel_frame().show(ui, |ui| {
        if !title.is_empty() {
            ui.label(RichText::new(title).font(f_title(13.5)).color(c_text()));
            ui.add_space(4.0);
        }
        add(ui)
    });
    sheen(ui, r.response.rect);
    r.inner
}

/// A panel with a title, an optional subtitle and actions on the right of its header.
pub fn panel<R>(ui: &mut Ui, title: &str, subtitle: &str, actions: impl FnOnce(&mut Ui), add: impl FnOnce(&mut Ui) -> R) -> R {
    let r = panel_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).font(f_title(13.5)).color(c_text()));
                if !subtitle.is_empty() {
                    ui.label(RichText::new(subtitle).color(c_dim()).size(11.0));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
        });
        ui.add_space(6.0);
        add(ui)
    });
    sheen(ui, r.response.rect);
    r.inner
}

/// A left-aligned label in a fixed-width slot, truncated with … when too long.
pub fn fixed_label(ui: &mut Ui, width: f32, text: RichText) -> egui::Response {
    ui.allocate_ui_with_layout(Vec2::new(width, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_width(width);
        ui.add(egui::Label::new(text).truncate())
    })
    .inner
}

/// Small upper-case group label ("LIVE TELEMETRY").
pub fn section_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).size(10.5).color(c_dim()).extra_letter_spacing(0.8));
}

pub fn page_header(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).font(f_title(22.0)).color(c_text()));
    if !subtitle.is_empty() {
        ui.label(RichText::new(subtitle).color(c_dim()));
    }
    ui.add_space(6.0);
}

/// Page title with controls on the right (time range, actions).
pub fn title_bar(ui: &mut Ui, title: &str, subtitle: &str, right: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(f_title(22.0)).color(c_text()));
        if !subtitle.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(subtitle).color(c_dim()));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
    ui.add_space(6.0);
}

pub fn pill(ui: &mut Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(wash(color, 0.16))
        .stroke(Stroke::new(1.0, wash(color, 0.35)))
        .rounding(9.0)
        .inner_margin(egui::Margin::symmetric(7.0, 1.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(ink(color)).size(11.0).strong());
        });
}

/// A filter chip that can be toggled; returns true when clicked.
pub fn chip(ui: &mut Ui, text: &str, color: Color32, on: bool) -> bool {
    let fill = if on { wash(color, 0.22) } else { Color32::TRANSPARENT };
    let stroke = if on { wash(color, 0.7) } else { c_border() };
    let r = egui::Frame::none()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .rounding(10.0)
        .inner_margin(egui::Margin::symmetric(8.0, 2.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new("⏺").size(9.0).color(if on { color } else { c_dim() }));
                ui.label(RichText::new(text).size(11.5).color(if on { c_text() } else { c_dim() }));
            });
        });
    r.response.interact(Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub fn notice(ui: &mut Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(wash(color, 0.10))
        .stroke(Stroke::new(1.0, wash(color, 0.45)))
        .rounding(look().rounding * 0.8)
        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).color(ink(color)));
        });
}

/// An empty or "nothing to show" message, centred in its space.
pub fn empty_state(ui: &mut Ui, icon: &str, title: &str, text: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(10.0);
        ui.label(RichText::new(icon).size(26.0).color(c_dim()));
        ui.label(RichText::new(title).font(f_title(14.0)).color(c_text()));
        if !text.is_empty() {
            ui.label(RichText::new(text).color(c_dim()).size(12.0));
        }
        ui.add_space(10.0);
    });
}

/// Horizontal usage bar with the value written on it.
pub fn bar(ui: &mut Ui, frac: f32, color: Color32, text: &str, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 16.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, c_bg());
    let mut fill = rect;
    fill.set_width(rect.width() * frac.clamp(0.0, 1.0));
    p.rect_filled(fill, 4.0, color.gamma_multiply(if look().light { 0.55 } else { 0.7 }));
    p.text(rect.center(), Align2::CENTER_CENTER, text, f_mono(10.5), c_text());
}

/// Thin progress track (no text).
pub fn track(ui: &mut Ui, frac: f32, color: Color32, width: f32, height: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, height / 2.0, c_card_hi());
    let mut fill = rect;
    fill.set_width(rect.width() * frac.clamp(0.0, 1.0));
    if fill.width() > 0.5 {
        p.rect_filled(fill, height / 2.0, color);
    }
    resp
}

/// A small coloured status dot.
pub fn status_dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
    ui.painter().circle_stroke(rect.center(), 4.0 + 2.0, Stroke::new(2.0, color.gamma_multiply(0.25)));
}

// ------------------------------------------------------------ metrics

/// One big number with label, unit, caption, status and a sparkline.
pub struct MetricCard<'a> {
    pub icon: &'a str,
    pub label: &'a str,
    pub value: String,
    pub unit: &'a str,
    pub sub: String,
    pub color: Color32,
    pub data: &'a [f32],
    pub max: Option<f32>,
    pub selected: bool,
    /// Status colour shown as a dot (green / amber / red); None hides it.
    pub status: Option<Color32>,
}

pub fn metric_card(ui: &mut Ui, m: &MetricCard) -> egui::Response {
    let w = ui.available_width();
    let l = look();
    let id = ui.next_auto_id();
    let hovered = ui.ctx().data(|d| d.get_temp::<bool>(id.with("hov"))).unwrap_or(false);
    let fill = if m.selected { l.card_hi } else if hovered { l.card.lerp_to_gamma(l.card_hi, 0.6) } else { l.card };
    let stroke = if m.selected { Stroke::new(1.5, m.color.gamma_multiply(0.9)) } else if hovered { Stroke::new(1.0, m.color.gamma_multiply(0.5)) } else { Stroke::new(1.0, l.border) };
    let mut frame = panel_frame().fill(fill).stroke(stroke).inner_margin(egui::Margin::same(11.0));
    if m.selected {
        frame = frame.shadow(egui::Shadow { offset: Vec2::ZERO, blur: 16.0, spread: 0.0, color: m.color.gamma_multiply(if l.light { 0.18 } else { 0.22 }) });
    }
    let r = frame.show(ui, |ui| {
        ui.set_width((w - 24.0).max(60.0));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            if !m.icon.is_empty() {
                ui.label(RichText::new(m.icon).size(12.0).color(m.color));
            }
            ui.label(RichText::new(m.label).size(12.0).color(c_dim()));
            if let Some(sc) = m.status {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| status_dot(ui, sc));
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.label(RichText::new(&m.value).font(f_mono(22.0)).color(c_text()));
            if !m.unit.is_empty() {
                ui.label(RichText::new(m.unit).font(f_mono(12.0)).color(c_dim()));
            }
        });
        ui.add(egui::Label::new(RichText::new(&m.sub).size(11.0).color(c_dim())).truncate());
        ui.add_space(2.0);
        sparkline(ui, m.data, m.color, Vec2::new(ui.available_width(), 34.0), m.max);
    });
    sheen(ui, r.response.rect);
    let resp = r.response.interact(Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    ui.ctx().data_mut(|d| d.insert_temp(id.with("hov"), resp.hovered()));
    resp
}

/// Big tile with a value, a caption and a sparkline (compact metric card).
pub fn tile(ui: &mut Ui, title: &str, value: &str, sub: &str, color: Color32, data: &[f32], max: Option<f32>, selected: bool) -> egui::Response {
    metric_card(ui, &MetricCard { icon: "", label: title, value: value.to_string(), unit: "", sub: sub.to_string(), color, data, max, selected, status: None })
}

/// Label above a monospaced value.
pub fn stat(ui: &mut Ui, label: &str, value: &str, color: Color32) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(RichText::new(label).size(10.5).color(c_dim()));
        ui.label(RichText::new(value).font(f_mono(14.0)).color(color));
    });
}

/// A row of stats, spread over the available width.
pub fn stat_row(ui: &mut Ui, stats: &[(&str, String, Color32)]) {
    if stats.is_empty() {
        return;
    }
    ui.columns(stats.len(), |cols| {
        for (i, (l, v, c)) in stats.iter().enumerate() {
            stat(&mut cols[i], l, v, *c);
        }
    });
}

/// Segmented control; returns true when the value changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    let l = look();
    egui::Frame::none().fill(l.bg).stroke(Stroke::new(1.0, l.border)).rounding(l.rounding * 0.8).inner_margin(egui::Margin::same(2.0)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // In a right-to-left toolbar the options are laid out from the right: reverse them
            // so they still read left to right.
            let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
            let ordered: Vec<&(T, &str)> = if rtl { options.iter().rev().collect() } else { options.iter().collect() };
            for (v, label) in ordered {
                let on = *value == *v;
                let txt = RichText::new(*label).size(12.0).color(if on { c_text() } else { c_dim() });
                let b = egui::Button::new(txt).fill(if on { l.card_hi } else { Color32::TRANSPARENT }).stroke(if on { Stroke::new(1.0, accent().gamma_multiply(0.6)) } else { Stroke::NONE }).rounding(l.rounding * 0.6);
                if ui.add(b).clicked() && !on {
                    *value = *v;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Ring gauge for a 0–100 score; returns its response (clickable).
pub fn gauge(ui: &mut Ui, value: f32, size: f32, color: Color32, center: &str, caption: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let p = ui.painter();
    let c = rect.center();
    let rad = size * 0.42;
    let width = (size * 0.075).max(5.0);
    let start = std::f32::consts::PI * 0.75;
    let sweep = std::f32::consts::PI * 1.5;
    let arc = |frac: f32| -> Vec<Pos2> {
        let n = (64.0 * frac).max(2.0) as usize;
        (0..=n).map(|i| {
            let a = start + sweep * frac * i as f32 / n as f32;
            Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin())
        }).collect()
    };
    p.add(Shape::line(arc(1.0), Stroke::new(width, c_card_hi())));
    let frac = (value / 100.0).clamp(0.0, 1.0);
    if frac > 0.005 {
        // soft glow under the value arc
        p.add(Shape::line(arc(frac), Stroke::new(width * 2.2, color.gamma_multiply(0.12))));
        p.add(Shape::line(arc(frac), Stroke::new(width, color)));
    }
    p.text(c - Vec2::new(0.0, size * 0.04), Align2::CENTER_CENTER, center, f_mono(size * 0.27), c_text());
    if !caption.is_empty() {
        p.text(c + Vec2::new(0.0, size * 0.2), Align2::CENTER_CENTER, caption, f_body((size * 0.085).max(10.0)), ink(color));
    }
    resp
}

/// One horizontal bar split into labelled parts with a legend and per-part tooltips.
pub fn stacked_bar(ui: &mut Ui, parts: &[(&str, f32, Color32)], total: f32, height: f32, fmt: &dyn Fn(f32) -> String) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, c_bg());
    let total = total.max(1e-6);
    let mut x = rect.left();
    let mut hover: Option<usize> = None;
    for (i, (_, v, c)) in parts.iter().enumerate() {
        let w = rect.width() * (v / total).clamp(0.0, 1.0);
        let r = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(w, rect.height()));
        p.rect_filled(r.shrink2(Vec2::new(0.5, 0.0)), 3.0, c.gamma_multiply(if look().light { 0.75 } else { 0.85 }));
        if w > 60.0 {
            p.text(r.left_center() + Vec2::new(6.0, 0.0), Align2::LEFT_CENTER, fmt(*v), f_mono(10.5), Color32::from_black_alpha(220));
        }
        if resp.hover_pos().map(|h| r.contains(h)).unwrap_or(false) {
            hover = Some(i);
        }
        x += w;
    }
    if let Some(i) = hover {
        let (l, v, _) = parts[i];
        resp.on_hover_text(format!("{l}: {} ({:.1}%)", fmt(v), v / total * 100.0));
    }
    ui.horizontal_wrapped(|ui| {
        for (l, v, c) in parts {
            ui.label(RichText::new("■").color(*c));
            ui.label(RichText::new(*l).color(c_dim()).size(11.5));
            ui.label(RichText::new(fmt(*v)).font(f_mono(11.5)));
            ui.add_space(8.0);
        }
    });
}

// ------------------------------------------------------------ formatting

pub fn pct(v: f32) -> String {
    format!("{v:.0}%")
}

pub fn rate(v: f32) -> String {
    util::fmt_rate(v as f64)
}

pub fn bytes(v: f32) -> String {
    util::fmt_bytes(v as f64)
}

pub fn ring_vec(r: &Ring, n: usize) -> Vec<f32> {
    r.to_vec(n)
}

pub fn kv(ui: &mut Ui, id: &str, rows: &[(&str, String)]) {
    egui::Grid::new(id).num_columns(2).spacing([16.0, 4.0]).striped(true).show(ui, |ui| {
        for (k, v) in rows {
            ui.label(RichText::new(*k).color(c_dim()));
            ui.add(egui::Label::new(RichText::new(v.as_str()).color(c_text())).wrap());
            ui.end_row();
        }
    });
}

pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(width))
}

// ------------------------------------------------------------ JSON tables

#[derive(Default)]
pub struct TableState {
    pub filter: String,
    pub sort_col: Option<usize>,
    pub asc: bool,
    pub selected: Option<usize>,
}

pub struct Col {
    pub key: std::borrow::Cow<'static, str>,
    pub label: std::borrow::Cow<'static, str>,
    pub width: f32,
}

pub fn col(key: &'static str, label: &'static str, width: f32) -> Col {
    Col { key: key.into(), label: label.into(), width }
}

fn cmp_json(a: &Value, b: &Value) -> std::cmp::Ordering {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        _ => json_str(a).to_lowercase().cmp(&json_str(b).to_lowercase()),
    }
}

/// Filterable, sortable table of JSON objects. Returns the index (into `rows`) of the selected row.
pub fn json_table(
    ui: &mut Ui,
    id: &str,
    rows: &[Value],
    cols: &[Col],
    st: &mut TableState,
    tint: &dyn Fn(&Value) -> Option<Color32>,
    height: f32,
) -> Option<usize> {
    let f = st.filter.to_lowercase();
    let mut idx: Vec<usize> = (0..rows.len())
        .filter(|&i| {
            f.is_empty()
                || cols.iter().any(|c| json_str(util::jget(&rows[i], &c.key)).to_lowercase().contains(&f))
        })
        .collect();
    if let Some(sc) = st.sort_col {
        if let Some(c) = cols.get(sc) {
            idx.sort_by(|&a, &b| {
                let o = cmp_json(util::jget(&rows[a], &c.key), util::jget(&rows[b], &c.key));
                if st.asc {
                    o
                } else {
                    o.reverse()
                }
            });
        }
    }
    ui.label(RichText::new(format!("{} of {} items", idx.len(), rows.len())).color(c_dim()).size(11.0));
    let mut table = egui_extras::TableBuilder::new(ui)
        .id_salt(id)
        .striped(true)
        .resizable(true)
        .sense(Sense::click())
        .max_scroll_height(height)
        .min_scrolled_height(height.min(200.0))
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
    for (i, c) in cols.iter().enumerate() {
        table = if i + 1 == cols.len() {
            table.column(egui_extras::Column::remainder().at_least(c.width.min(120.0)).clip(true))
        } else {
            table.column(egui_extras::Column::initial(c.width).at_least(30.0).clip(true))
        };
    }
    let mut clicked_header = None;
    let mut new_sel = st.selected;
    table
        .header(22.0, |mut h| {
            for (i, c) in cols.iter().enumerate() {
                h.col(|ui| {
                    let arrow = if st.sort_col == Some(i) { if st.asc { " 🔼" } else { " 🔽" } } else { "" };
                    if ui.add(egui::Label::new(RichText::new(format!("{}{arrow}", c.label)).strong()).sense(Sense::click())).clicked() {
                        clicked_header = Some(i);
                    }
                });
            }
        })
        .body(|body| {
            body.rows(row_h(), idx.len(), |mut row| {
                let ri = idx[row.index()];
                let r = &rows[ri];
                row.set_selected(st.selected == Some(ri));
                let tc = tint(r);
                for c in cols {
                    row.col(|ui| {
                        let s = json_str(util::jget(r, &c.key));
                        let t = RichText::new(s.replace('\n', " ")).size(12.5);
                        let t = if let Some(tc) = tc { t.color(tc) } else { t };
                        ui.add(egui::Label::new(t).truncate());
                    });
                }
                if row.response().clicked() {
                    new_sel = Some(ri);
                }
            });
        });
    if let Some(i) = clicked_header {
        if st.sort_col == Some(i) {
            st.asc = !st.asc;
        } else {
            st.sort_col = Some(i);
            st.asc = true;
        }
    }
    st.selected = new_sel;
    st.selected.filter(|&i| i < rows.len())
}

/// Spinner or error text for a job; returns true when the data is ready.
pub fn job_status<T>(ui: &mut Ui, job: &util::Job<T>) -> bool {
    job.with(|r| match r {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Reading from Windows…").color(c_dim()));
            });
            false
        }
        Some(Err(e)) => {
            notice(ui, &format!("Could not read this: {e}"), RED);
            false
        }
        Some(Ok(_)) => true,
    })
}

pub fn value_rows(v: &Value) -> Vec<(String, String)> {
    match v {
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), json_str(v))).collect(),
        _ => vec![],
    }
}

pub fn value_list(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.clone(),
        Value::Null => vec![],
        o => vec![o.clone()],
    }
}

/// Table of all keys found in a list of objects (for ad-hoc data).
pub fn auto_table(ui: &mut Ui, id: &str, rows: &[Value], st: &mut TableState, height: f32) -> Option<usize> {
    let mut keys: Vec<String> = vec![];
    for r in rows.iter().take(50) {
        if let Value::Object(o) = r {
            for k in o.keys() {
                if !keys.iter().any(|x| x == k) {
                    keys.push(k.clone());
                }
            }
        }
    }
    let cols: Vec<Col> = keys.into_iter().map(|k| Col { key: k.clone().into(), label: k.into(), width: 140.0 }).collect();
    json_table(ui, id, rows, &cols, st, &|_| None, height)
}
