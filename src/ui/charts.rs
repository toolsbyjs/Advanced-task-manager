//! Chart engine: time-series charts with a shared time window, synchronized crosshairs,
//! event markers from the diagnostics timeline, drag-to-zoom drill-down and comparison with
//! the previous period. Every value drawn comes from the sampler's history rings.

use super::theme::*;
use crate::collector::{Severity, State};
use crate::util::{self, Ring};
use egui::{Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use std::collections::VecDeque;

pub struct Series<'a> {
    pub data: Vec<f32>,
    pub color: Color32,
    pub label: &'a str,
}

/// A window of samples: `points` samples ending `end_ago` samples before the newest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeView {
    pub points: usize,
    pub end_ago: usize,
}

impl Default for TimeView {
    fn default() -> Self {
        TimeView { points: 60, end_ago: 0 }
    }
}

impl TimeView {
    pub fn live(points: usize) -> Self {
        TimeView { points, end_ago: 0 }
    }
    pub fn zoomed(&self) -> bool {
        self.end_ago > 0
    }
    /// The samples of a ring inside this window (oldest first).
    pub fn take(&self, r: &Ring) -> Vec<f32> {
        window(r, self.points, self.end_ago)
    }
    /// The same-length window just before this one (for "compare with previous period").
    pub fn previous(&self, r: &Ring) -> Vec<f32> {
        window(r, self.points, self.end_ago + self.points)
    }
}

/// `n` samples of a ring ending `end_ago` samples before the newest.
pub fn window(r: &Ring, n: usize, end_ago: usize) -> Vec<f32> {
    let len = r.data.len();
    let end = len.saturating_sub(end_ago);
    let start = end.saturating_sub(n);
    r.data.range(start..end).copied().collect()
}

/// A point of interest on the time axis (an alert, spike, automation run...).
#[derive(Clone, Debug)]
pub struct Marker {
    /// Samples before the newest sample.
    pub ago: f32,
    pub color: Color32,
    pub label: String,
}

/// Timeline events inside a time window, as chart markers. Process starts/exits are only
/// shown when they are warnings, so charts stay readable.
pub fn timeline_markers(s: &State, view: TimeView) -> Vec<Marker> {
    let times = &s.hist.times;
    if times.len() < 2 {
        return vec![];
    }
    let t_lo = times[times.len().saturating_sub(view.end_ago + view.points).min(times.len() - 1)];
    let t_hi = times[times.len() - 1 - view.end_ago.min(times.len() - 1)];
    let mut out = vec![];
    for e in s.timeline.iter().rev() {
        if e.time < t_lo {
            break;
        }
        if e.time > t_hi {
            continue;
        }
        if e.category == "Process" && e.severity == Severity::Info {
            continue;
        }
        let Some(ago) = ago_of(times, e.time) else { continue };
        out.push(Marker { ago: ago as f32, color: sev_color(e.severity), label: format!("{} · {} · {}", util::fmt_clock(e.time), e.category, e.text) });
        if out.len() >= 200 {
            break;
        }
    }
    out
}

/// Samples before the newest at which time `t` was recorded.
pub fn ago_of(times: &VecDeque<i64>, t: i64) -> Option<usize> {
    if times.is_empty() {
        return None;
    }
    let idx = times.partition_point(|&x| x < t).min(times.len() - 1);
    Some(times.len() - 1 - idx)
}

/// What the person did on a chart this frame.
#[derive(Default, Clone, Copy, Debug)]
pub struct ChartOut {
    /// Dragged across a range: zoom to (points, end_ago).
    pub zoom: Option<TimeView>,
    /// Double-clicked: back to the live window.
    pub reset: bool,
    /// Clicked at this many samples before the newest.
    pub clicked_ago: Option<usize>,
}

pub struct ChartSpec<'a> {
    pub series: &'a [Series<'a>],
    pub height: f32,
    pub max: Option<f32>,
    pub view: TimeView,
    pub fmt: &'a dyn Fn(f32) -> String,
    /// Charts with the same link share their crosshair.
    pub link: Option<&'a str>,
    pub markers: &'a [Marker],
    /// The previous period of each series (drawn faint and dashed).
    pub compare: &'a [Series<'a>],
    /// Sample times (newest last) for the time axis and read-outs.
    pub times: Option<&'a VecDeque<i64>>,
    /// Allow drag-to-zoom.
    pub zoomable: bool,
}

impl<'a> ChartSpec<'a> {
    pub fn new(series: &'a [Series<'a>], height: f32, view: TimeView, fmt: &'a dyn Fn(f32) -> String) -> Self {
        ChartSpec { series, height, max: None, view, fmt, link: None, markers: &[], compare: &[], times: None, zoomable: false }
    }
}

/// Line chart with grid, legend and hover read-out (simple form used across the app).
pub fn chart(ui: &mut Ui, series: &[Series], height: f32, fixed_max: Option<f32>, points: usize, fmt: &dyn Fn(f32) -> String) {
    let view = TimeView::live(points);
    // Callers pass at least `points` newest samples; trim to the window.
    let sliced: Vec<Series> = series
        .iter()
        .map(|s| Series { data: if s.data.len() > points { s.data[s.data.len() - points..].to_vec() } else { s.data.clone() }, color: s.color, label: s.label })
        .collect();
    let mut spec = ChartSpec::new(&sliced, height, view, fmt);
    spec.max = fixed_max;
    chart_ex(ui, &spec);
}

#[derive(Clone, Copy, Default)]
struct HoverShare {
    ago: f32,
    frame: u64,
}

/// The full chart: series are windows already cut to `view` (oldest first, newest last).
pub fn chart_ex(ui: &mut Ui, spec: &ChartSpec) -> ChartOut {
    let mut out = ChartOut::default();
    let width = ui.available_width().max(100.0);
    let axis_h = if spec.times.is_some() { 14.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, spec.height + axis_h), if spec.zoomable { Sense::click_and_drag() } else { Sense::click() });
    let p = ui.painter_at(rect.expand(2.0));
    let l = look();
    p.rect_filled(rect, (l.rounding * 0.6).max(2.0), c_bg().gamma_multiply(if l.light { 1.0 } else { 0.9 }));
    let points = spec.view.points.max(2);
    let max = spec.max.unwrap_or_else(|| {
        let m = spec.series.iter().chain(spec.compare.iter()).flat_map(|s| s.data.iter().cloned()).fold(0.0, f32::max);
        nice_max(m)
    });
    let plot = Rect::from_min_max(Pos2::new(rect.left() + 6.0, rect.top() + 20.0), Pos2::new(rect.right() - 6.0, rect.bottom() - 4.0 - axis_h));
    let step = plot.width() / (points - 1) as f32;
    let x_of_ago = |ago: f32| plot.right() - ago * step;
    // grid
    if l.grid {
        for i in 0..=4 {
            let y = plot.top() + plot.height() * i as f32 / 4.0;
            let a = if i == 4 { 0.7 } else { 0.35 };
            p.line_segment([Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)], Stroke::new(1.0, c_border().gamma_multiply(a)));
        }
        for i in 1..8 {
            let x = plot.left() + plot.width() * i as f32 / 8.0;
            p.line_segment([Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())], Stroke::new(1.0, c_border().gamma_multiply(0.18)));
        }
    }
    // previous period
    for s in spec.compare {
        dashed_series(&p, plot, &s.data, s.color.gamma_multiply(0.55), max, points);
    }
    for s in spec.series {
        draw_series(&p, plot, &s.data, s.color, max, true, points);
    }
    // scale labels
    p.text(Pos2::new(plot.right() - 2.0, plot.top() - 2.0), Align2::RIGHT_BOTTOM, (spec.fmt)(max), f_mono(10.0), c_dim());
    p.text(Pos2::new(plot.right() - 2.0, plot.center().y - 1.0), Align2::RIGHT_BOTTOM, (spec.fmt)(max / 2.0), f_mono(9.5), c_dim().gamma_multiply(0.8));
    // legend
    let mut x = plot.left();
    for s in spec.series {
        if s.label.is_empty() {
            continue;
        }
        let last = s.data.last().copied().unwrap_or(0.0);
        p.rect_filled(Rect::from_center_size(Pos2::new(x + 5.0, rect.top() + 10.0), Vec2::new(10.0, 3.0)), 1.5, s.color);
        let r1 = p.text(Pos2::new(x + 14.0, rect.top() + 10.0), Align2::LEFT_CENTER, s.label, f_body(11.0), c_dim());
        let r2 = p.text(Pos2::new(r1.right() + 5.0, rect.top() + 10.0), Align2::LEFT_CENTER, (spec.fmt)(last), f_mono(11.0), c_text());
        x = r2.right() + 14.0;
    }
    if !spec.compare.is_empty() {
        let r = p.text(Pos2::new(x, rect.top() + 10.0), Align2::LEFT_CENTER, "- - previous period", f_body(10.5), c_dim());
        x = r.right() + 12.0;
    }
    let _ = x;
    // time axis
    if let Some(times) = spec.times {
        for i in 0..=4 {
            let ago = (points - 1) as f32 * (1.0 - i as f32 / 4.0) + spec.view.end_ago as f32;
            let k = ago.round() as usize;
            if k < times.len() {
                let t = times[times.len() - 1 - k];
                let xx = plot.left() + plot.width() * i as f32 / 4.0;
                let align = if i == 0 { Align2::LEFT_TOP } else if i == 4 { Align2::RIGHT_TOP } else { Align2::CENTER_TOP };
                p.text(Pos2::new(xx, plot.bottom() + 3.0), align, util::fmt_clock(t), f_mono(9.5), c_dim());
            }
        }
    }
    // markers (ago relative to the newest sample; shift into this window)
    let mut marker_hits: Vec<(f32, &Marker)> = vec![];
    for m in spec.markers {
        let a = m.ago - spec.view.end_ago as f32;
        if a < 0.0 || a > (points - 1) as f32 {
            continue;
        }
        let mx = x_of_ago(a);
        p.line_segment([Pos2::new(mx, plot.top()), Pos2::new(mx, plot.bottom())], Stroke::new(1.0, m.color.gamma_multiply(0.35)));
        let tri = vec![Pos2::new(mx - 4.0, plot.top() - 1.0), Pos2::new(mx + 4.0, plot.top() - 1.0), Pos2::new(mx, plot.top() + 5.0)];
        p.add(Shape::convex_polygon(tri, m.color, Stroke::NONE));
        marker_hits.push((mx, m));
    }
    // shared crosshair
    let frame = ui.ctx().cumulative_pass_nr();
    let link_id = spec.link.map(|k| egui::Id::new(("chart_link", k)));
    let mut cursor_ago: Option<f32> = None;
    if let Some(pos) = resp.hover_pos() {
        if plot.expand2(Vec2::new(0.0, 20.0)).contains(pos) {
            let a = ((plot.right() - pos.x) / step).clamp(0.0, (points - 1) as f32);
            cursor_ago = Some(a);
            if let Some(id) = link_id {
                ui.ctx().data_mut(|d| d.insert_temp(id, HoverShare { ago: a, frame }));
            }
        }
    } else if let Some(id) = link_id {
        let h: Option<HoverShare> = ui.ctx().data(|d| d.get_temp(id));
        if let Some(h) = h {
            if h.frame + 1 >= frame {
                cursor_ago = Some(h.ago);
            }
        }
    }
    // drag-to-zoom
    let drag_id = resp.id.with("drag_from");
    if spec.zoomable {
        if resp.drag_started() {
            if let Some(pos) = resp.interact_pointer_pos() {
                ui.ctx().data_mut(|d| d.insert_temp(drag_id, pos.x));
            }
        }
        let from: Option<f32> = ui.ctx().data(|d| d.get_temp(drag_id));
        if let (Some(fx), Some(pos)) = (from, resp.interact_pointer_pos()) {
            if resp.dragged() || resp.drag_stopped() {
                let (a, b) = (fx.min(pos.x).max(plot.left()), fx.max(pos.x).min(plot.right()));
                p.rect_filled(Rect::from_min_max(Pos2::new(a, plot.top()), Pos2::new(b, plot.bottom())), 2.0, accent().gamma_multiply(0.16));
                p.line_segment([Pos2::new(a, plot.top()), Pos2::new(a, plot.bottom())], Stroke::new(1.0, accent()));
                p.line_segment([Pos2::new(b, plot.top()), Pos2::new(b, plot.bottom())], Stroke::new(1.0, accent()));
                if resp.drag_stopped() {
                    ui.ctx().data_mut(|d| d.remove::<f32>(drag_id));
                    let ago_hi = ((plot.right() - a) / step).round() as usize;
                    let ago_lo = ((plot.right() - b) / step).round() as usize;
                    if ago_hi > ago_lo + 4 {
                        out.zoom = Some(TimeView { points: ago_hi - ago_lo + 1, end_ago: spec.view.end_ago + ago_lo });
                    }
                }
            }
        }
    }
    if resp.double_clicked() {
        out.reset = true;
    } else if resp.clicked() {
        out.clicked_ago = cursor_ago.map(|a| a.round() as usize + spec.view.end_ago);
    }
    if let Some(a) = cursor_ago {
        let cx = x_of_ago(a.round());
        p.line_segment([Pos2::new(cx, plot.top()), Pos2::new(cx, plot.bottom())], Stroke::new(1.0, c_text().gamma_multiply(0.45)));
        let idx_from_right = a.round() as usize;
        for s in spec.series {
            if idx_from_right < s.data.len() {
                let v = s.data[s.data.len() - 1 - idx_from_right];
                let y = plot.bottom() - (v / max.max(1e-6)).clamp(0.0, 1.0) * plot.height();
                p.circle(Pos2::new(cx, y), 3.5, c_bg(), Stroke::new(2.0, s.color));
            }
        }
        if resp.hovered() {
            let abs_ago = idx_from_right + spec.view.end_ago;
            let when = spec.times.and_then(|t| if abs_ago < t.len() { Some(util::fmt_clock(t[t.len() - 1 - abs_ago])) } else { None });
            let near: Vec<&Marker> = marker_hits.iter().filter(|(mx, _)| (mx - cx).abs() <= step.max(4.0) * 1.5).map(|x| x.1).collect();
            let tip_id = egui::Id::new("chart_tip").with(rect.min.x as i32).with(rect.min.y as i32);
            egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), tip_id, |ui| {
                ui.label(egui::RichText::new(when.unwrap_or_else(|| format!("{abs_ago} samples ago"))).font(f_mono(11.0)).color(c_dim()));
                for s in spec.series {
                    if idx_from_right < s.data.len() {
                        let v = s.data[s.data.len() - 1 - idx_from_right];
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("⏺").color(s.color));
                            ui.label(if s.label.is_empty() { "value" } else { s.label });
                            ui.label(egui::RichText::new((spec.fmt)(v)).font(f_mono(12.0)).color(c_text()));
                        });
                    }
                }
                for s in spec.compare {
                    if idx_from_right < s.data.len() {
                        let v = s.data[s.data.len() - 1 - idx_from_right];
                        ui.label(egui::RichText::new(format!("previous {}: {}", s.label, (spec.fmt)(v))).color(c_dim()).size(11.0));
                    }
                }
                for m in near.iter().take(5) {
                    ui.label(egui::RichText::new(format!("🔼 {}", m.label)).color(ink(m.color)).size(11.5));
                }
                if spec.zoomable {
                    ui.label(egui::RichText::new("Drag to zoom · double-click for live").color(c_dim()).size(10.5));
                }
            });
        }
    }
    if spec.view.zoomed() {
        p.text(Pos2::new(plot.left() + 2.0, plot.bottom() - 2.0), Align2::LEFT_BOTTOM, "⏸ zoomed", f_body(10.0), accent());
    }
    out
}

pub(crate) fn draw_series(p: &egui::Painter, rect: Rect, data: &[f32], color: Color32, max: f32, fill: bool, points: usize) {
    if data.len() < 2 {
        return;
    }
    let max = max.max(1e-6);
    let step = rect.width() / (points.max(2) - 1) as f32;
    let offset = points.saturating_sub(data.len());
    // Long windows: keep at most ~2 points per pixel column.
    let stride = ((data.len() as f32 / (rect.width() * 1.5).max(1.0)).ceil() as usize).max(1);
    let pts: Vec<Pos2> = data
        .iter()
        .enumerate()
        .filter(|(i, _)| stride == 1 || i % stride == 0 || *i == data.len() - 1)
        .map(|(i, &v)| {
            let x = rect.left() + (i + offset) as f32 * step;
            let y = rect.bottom() - (v / max).clamp(0.0, 1.0) * rect.height();
            Pos2::new(x, y)
        })
        .collect();
    let pts = if look().smooth { smooth(&pts) } else { pts };
    if fill && look().fill {
        let mut mesh = egui::Mesh::default();
        let top = color.gamma_multiply(if look().light { 0.28 } else { 0.32 });
        let bot = color.gamma_multiply(0.02);
        for w in pts.windows(2) {
            let i = mesh.vertices.len() as u32;
            mesh.colored_vertex(w[0], top);
            mesh.colored_vertex(w[1], top);
            mesh.colored_vertex(Pos2::new(w[1].x, rect.bottom()), bot);
            mesh.colored_vertex(Pos2::new(w[0].x, rect.bottom()), bot);
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i, i + 2, i + 3);
        }
        p.add(Shape::mesh(mesh));
    }
    if let Some(&last) = pts.last() {
        p.circle_filled(last, 2.5, color);
    }
    p.add(Shape::line(pts, Stroke::new(look().line, color)));
}

fn dashed_series(p: &egui::Painter, rect: Rect, data: &[f32], color: Color32, max: f32, points: usize) {
    if data.len() < 2 {
        return;
    }
    let max = max.max(1e-6);
    let step = rect.width() / (points.max(2) - 1) as f32;
    let offset = points.saturating_sub(data.len());
    let pts: Vec<Pos2> = data
        .iter()
        .enumerate()
        .map(|(i, &v)| Pos2::new(rect.left() + (i + offset) as f32 * step, rect.bottom() - (v / max).clamp(0.0, 1.0) * rect.height()))
        .collect();
    p.extend(Shape::dashed_line(&pts, Stroke::new(1.2, color), 5.0, 4.0));
}

/// Light smoothing (3-point average) for chart lines.
fn smooth(pts: &[Pos2]) -> Vec<Pos2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(pts.len());
    out.push(pts[0]);
    for w in pts.windows(3) {
        out.push(Pos2::new(w[1].x, (w[0].y + w[1].y * 2.0 + w[2].y) / 4.0));
    }
    out.push(pts[pts.len() - 1]);
    out
}

pub fn nice_max(m: f32) -> f32 {
    if m <= 0.0 {
        return 1.0;
    }
    let exp = m.log10().floor();
    let base = 10f32.powf(exp);
    let n = m / base;
    let nice = if n <= 1.0 {
        1.0
    } else if n <= 2.0 {
        2.0
    } else if n <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * base
}

pub fn sparkline(ui: &mut Ui, data: &[f32], color: Color32, size: Vec2, max: Option<f32>) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    draw_series(ui.painter(), rect, data, color, max.unwrap_or_else(|| data.iter().cloned().fold(1e-6, f32::max)), true, data.len().max(2));
    resp
}

/// Utilisation heatmap: one row per series (e.g. per CPU core), time left ➡ right.
/// Returns the hovered (row, samples-ago).
pub fn heatmap(ui: &mut Ui, rows: &[(String, Vec<f32>)], points: usize, row_h: f32) -> Option<(usize, usize)> {
    if rows.is_empty() {
        return None;
    }
    let label_w = 54.0;
    let width = ui.available_width().max(120.0);
    let h = rows.len() as f32 * row_h;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
    let p = ui.painter_at(rect);
    let grid = Rect::from_min_max(Pos2::new(rect.left() + label_w, rect.top()), rect.max);
    let cols = points.max(1);
    // Aggregate columns so cells stay at least 2 px wide.
    let bucket = ((cols as f32 * 2.0 / grid.width().max(1.0)).ceil() as usize).max(1);
    let ncell = cols.div_ceil(bucket);
    let cw = grid.width() / ncell as f32;
    for (ri, (name, data)) in rows.iter().enumerate() {
        let y = rect.top() + ri as f32 * row_h;
        if row_h >= 9.0 {
            p.text(Pos2::new(rect.left(), y + row_h / 2.0), Align2::LEFT_CENTER, name, f_mono((row_h - 2.0).clamp(8.0, 10.5)), c_dim());
        }
        let offset = cols.saturating_sub(data.len());
        for c in 0..ncell {
            let lo = c * bucket;
            let hi = ((c + 1) * bucket).min(cols);
            let mut sum = 0.0;
            let mut n = 0;
            for k in lo..hi {
                if k >= offset {
                    if let Some(v) = data.get(k - offset) {
                        sum += *v;
                        n += 1;
                    }
                }
            }
            if n == 0 {
                continue;
            }
            let v = sum / n as f32;
            let r = Rect::from_min_size(Pos2::new(grid.left() + c as f32 * cw, y + 0.5), Vec2::new(cw.max(1.0) - 0.3, row_h - 1.0));
            p.rect_filled(r, 0.0, heatmap_color(v));
        }
    }
    let pos = resp.hover_pos()?;
    if !grid.contains(pos) {
        return None;
    }
    let ri = ((pos.y - rect.top()) / row_h) as usize;
    let c = ((pos.x - grid.left()) / cw) as usize;
    let ago = cols.saturating_sub((c * bucket + bucket / 2).min(cols - 1) + 1);
    let x = grid.left() + c as f32 * cw;
    p.rect_stroke(Rect::from_min_size(Pos2::new(x, rect.top() + ri as f32 * row_h), Vec2::new(cw.max(2.0), row_h)), 0.0, Stroke::new(1.0, c_text()));
    Some((ri.min(rows.len() - 1), ago))
}
