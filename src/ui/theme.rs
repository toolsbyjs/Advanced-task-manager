//! Design tokens of the "Graphite + Aurora" design language: palettes, semantic colours,
//! typography (system fonts loaded at run time, no bundled files) and egui visuals.
//!
//! Everything visual reads from here; pages never hard-code greys. Components live in
//! `widgets.rs`, charts in `charts.rs`.

use crate::collector::Severity;
use crate::util;
use egui::{Color32, FontFamily, FontId, Rounding, Stroke, Vec2};

// ------------------------------------------------------------ semantic colours

/// Telemetry (live measurements).
pub const CYAN: Color32 = Color32::from_rgb(34, 211, 238);
pub const TEAL: Color32 = Color32::from_rgb(45, 212, 191);
pub const BLUE: Color32 = Color32::from_rgb(96, 165, 250);
/// Intelligence and diagnostics.
pub const PURPLE: Color32 = Color32::from_rgb(167, 139, 250);
pub const PINK: Color32 = Color32::from_rgb(244, 114, 182);
/// Status: healthy / attention / problem.
pub const GREEN: Color32 = Color32::from_rgb(52, 211, 153);
pub const YELLOW: Color32 = Color32::from_rgb(251, 191, 36);
pub const ORANGE: Color32 = Color32::from_rgb(251, 146, 60);
pub const RED: Color32 = Color32::from_rgb(248, 113, 113);

pub const TELEMETRY: Color32 = CYAN;
pub const INTEL: Color32 = PURPLE;
pub const OK: Color32 = GREEN;
pub const WARN: Color32 = YELLOW;
pub const CRIT: Color32 = RED;

// ------------------------------------------------------------ live look

/// The look currently in use (colours, chart style, density); changed from Settings.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub card_hi: Color32,
    pub border: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub light: bool,
    pub contrast: bool,
    pub glass: bool,
    pub fill: bool,
    pub grid: bool,
    pub smooth: bool,
    pub line: f32,
    pub row_h: f32,
    pub rounding: f32,
    pub heat: bool,
    pub row_colors: bool,
    pub net_bits: bool,
    pub animations: bool,
}

impl Look {
    pub const DEFAULT: Look = Look {
        bg: Color32::from_rgb(10, 12, 16),
        panel: Color32::from_rgb(15, 18, 23),
        card: Color32::from_rgb(21, 25, 31),
        card_hi: Color32::from_rgb(29, 34, 42),
        border: Color32::from_rgb(40, 46, 56),
        text: Color32::from_rgb(226, 232, 240),
        dim: Color32::from_rgb(136, 146, 162),
        accent: CYAN,
        light: false,
        contrast: false,
        glass: true,
        fill: true,
        grid: true,
        smooth: true,
        line: 1.6,
        row_h: 21.0,
        rounding: 8.0,
        heat: true,
        row_colors: true,
        net_bits: true,
        animations: true,
    };
}

static LOOK: std::sync::RwLock<Look> = std::sync::RwLock::new(Look::DEFAULT);

pub fn look() -> Look {
    *LOOK.read().unwrap()
}
pub fn c_bg() -> Color32 {
    look().bg
}
pub fn c_panel() -> Color32 {
    look().panel
}
pub fn c_card() -> Color32 {
    look().card
}
pub fn c_card_hi() -> Color32 {
    look().card_hi
}
pub fn c_border() -> Color32 {
    look().border
}
pub fn c_text() -> Color32 {
    look().text
}
pub fn c_dim() -> Color32 {
    look().dim
}
pub fn accent() -> Color32 {
    look().accent
}
pub fn row_h() -> f32 {
    look().row_h
}

/// A semantic colour made readable as text on the current background: bright on dark
/// themes, deepened on light ones, pure on high contrast.
pub fn ink(c: Color32) -> Color32 {
    let l = look();
    if l.light {
        c.lerp_to_gamma(Color32::BLACK, 0.38)
    } else {
        c
    }
}

/// A translucent wash of a colour for backgrounds (chips, selections, highlights).
pub fn wash(c: Color32, strength: f32) -> Color32 {
    let l = look();
    let k = if l.light { strength * 0.8 } else { strength };
    c.gamma_multiply(k.clamp(0.0, 1.0))
}

pub const THEMES: [&str; 8] = ["Aurora", "Aurora Light", "High contrast", "Midnight", "Graphite", "Ocean", "Forest", "Light"];
pub const ACCENTS: [(&str, [u8; 3]); 8] = [
    ("Aurora cyan", [34, 211, 238]),
    ("Teal", [45, 212, 191]),
    ("Violet", [167, 139, 250]),
    ("Sky", [56, 189, 248]),
    ("Emerald", [52, 211, 153]),
    ("Amber", [251, 191, 36]),
    ("Rose", [251, 113, 133]),
    ("Indigo", [129, 140, 248]),
];
pub const DENSITIES: [&str; 3] = ["Compact", "Comfortable", "Spacious"];
pub const TYPEFACES: [&str; 2] = ["Modern", "Classic"];

/// The theme name matching `name` (any case; `-` or `_` for spaces), e.g. "aurora-light".
pub fn theme_named(name: &str) -> Option<&'static str> {
    let n = name.trim().to_lowercase().replace(['-', '_'], " ");
    THEMES.iter().copied().find(|t| t.to_lowercase() == n)
}

pub fn is_light(theme: &str) -> bool {
    theme == "Light" || theme == "Aurora Light"
}

/// [bg, panel, card, card_hi, border, text, dim]
pub fn palette(theme: &str) -> [Color32; 7] {
    let c = Color32::from_rgb;
    match theme {
        "Aurora" => [c(10, 12, 16), c(15, 18, 23), c(21, 25, 31), c(29, 34, 42), c(40, 46, 56), c(226, 232, 240), c(136, 146, 162)],
        "Aurora Light" => [c(236, 239, 244), c(246, 248, 251), c(255, 255, 255), c(235, 240, 246), c(212, 219, 229), c(15, 23, 36), c(84, 96, 114)],
        "Graphite" => [c(18, 18, 20), c(26, 26, 29), c(33, 33, 37), c(44, 44, 49), c(58, 58, 64), c(230, 230, 232), c(150, 150, 158)],
        "Ocean" => [c(7, 18, 28), c(11, 27, 41), c(15, 35, 53), c(22, 48, 70), c(34, 66, 92), c(214, 232, 245), c(128, 160, 184)],
        "Forest" => [c(10, 20, 15), c(15, 28, 21), c(20, 37, 28), c(28, 50, 38), c(42, 70, 54), c(220, 236, 226), c(138, 168, 150)],
        "Light" => [c(234, 238, 244), c(247, 248, 251), c(255, 255, 255), c(229, 236, 246), c(208, 214, 224), c(26, 32, 40), c(96, 106, 122)],
        "High contrast" => [c(0, 0, 0), c(6, 6, 6), c(12, 12, 12), c(40, 40, 40), c(220, 220, 220), c(255, 255, 255), c(225, 225, 225)],
        // Midnight (the original default)
        _ => [c(13, 17, 23), c(22, 27, 34), c(28, 34, 43), c(36, 44, 56), c(48, 56, 68), c(220, 226, 235), c(139, 150, 165)],
    }
}

// ------------------------------------------------------------ typography

/// Font family for headings and emphasised values (semibold when a semibold face exists).
pub fn strong_family() -> FontFamily {
    FontFamily::Name("ui-strong".into())
}
/// Heading / title font.
pub fn f_title(size: f32) -> FontId {
    FontId::new(size, strong_family())
}
/// Monospaced figures (values, counters, addresses).
pub fn f_mono(size: f32) -> FontId {
    FontId::monospace(size)
}
pub fn f_body(size: f32) -> FontId {
    FontId::proportional(size)
}

static FONTS_SET: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn font_dirs() -> Vec<std::path::PathBuf> {
    let mut v = vec![];
    if let Ok(w) = std::env::var("WINDIR") {
        v.push(std::path::Path::new(&w).join("Fonts"));
    } else {
        v.push("C:\\Windows\\Fonts".into());
    }
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        v.push(std::path::Path::new(&l).join("Microsoft\\Windows\\Fonts"));
    }
    v
}

/// The first installed font file among `names` (Inter / Geist / JetBrains Mono are used when
/// the person has installed them, otherwise the Windows system faces).
fn find_font(names: &[&str]) -> Option<(String, Vec<u8>)> {
    for d in font_dirs() {
        for n in names {
            let p = d.join(n);
            if let Ok(b) = std::fs::read(&p) {
                if b.len() > 1000 {
                    return Some((n.to_string(), b));
                }
            }
        }
    }
    None
}

const SANS: &[&str] = &["Inter-Regular.ttf", "InterVariable.ttf", "Inter.ttf", "Geist-Regular.ttf", "Geist-Regular.otf", "segoeui.ttf"];
const SEMIBOLD: &[&str] = &["Inter-SemiBold.ttf", "Inter-Medium.ttf", "Geist-SemiBold.ttf", "Geist-SemiBold.otf", "seguisb.ttf"];
const MONO: &[&str] = &["JetBrainsMono-Regular.ttf", "JetBrainsMonoNL-Regular.ttf", "JetBrainsMono[wght].ttf", "CascadiaMono.ttf", "consola.ttf"];

/// Which faces are in use, for Settings ("Inter, JetBrains Mono" or "built-in").
fn typeface_summary() -> String {
    FONTS_SET.lock().unwrap().clone().unwrap_or_else(|| "built-in".into())
}

/// Install fonts. "Modern" loads system faces (sans, semibold, mono) in front of egui's own
/// fonts, which stay as fallbacks for symbols and emoji. "Classic" uses egui's fonts only.
fn install_fonts(ctx: &egui::Context, typeface: &str) {
    let key = typeface.to_string();
    {
        let g = FONTS_SET.lock().unwrap();
        if g.as_deref().map(|s| s.starts_with(&format!("{key}:"))).unwrap_or(false) {
            return;
        }
    }
    let mut defs = egui::FontDefinitions::default();
    let mut used = vec![];
    let prop_fallback = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mono_fallback = defs.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let mut strong = prop_fallback.clone();
    if typeface != "Classic" {
        if let Some((n, b)) = find_font(SANS) {
            defs.font_data.insert("ui-sans".into(), egui::FontData::from_owned(b));
            defs.families.entry(FontFamily::Proportional).or_default().insert(0, "ui-sans".into());
            strong.insert(0, "ui-sans".into());
            used.push(n);
        }
        if let Some((n, b)) = find_font(SEMIBOLD) {
            defs.font_data.insert("ui-semibold".into(), egui::FontData::from_owned(b));
            strong.insert(0, "ui-semibold".into());
            used.push(n);
        }
        if let Some((n, b)) = find_font(MONO) {
            defs.font_data.insert("ui-mono".into(), egui::FontData::from_owned(b));
            defs.families.entry(FontFamily::Monospace).or_default().insert(0, "ui-mono".into());
            used.push(n);
        }
    }
    let _ = mono_fallback;
    defs.families.insert(strong_family(), strong);
    ctx.set_fonts(defs);
    let summary = if used.is_empty() { "built-in".to_string() } else { used.join(", ") };
    *FONTS_SET.lock().unwrap() = Some(format!("{key}:{summary}"));
}

/// Faces in use without the internal key prefix.
pub fn fonts_in_use() -> String {
    let s = typeface_summary();
    s.split_once(':').map(|x| x.1.to_string()).unwrap_or(s)
}

// ------------------------------------------------------------ apply

/// Apply the person's appearance preferences to egui and to the live look.
pub fn apply_prefs(ctx: &egui::Context, p: &crate::config::UiPrefs) {
    let [bg, panel, card, card_hi, border, text, dim] = palette(&p.theme);
    let light = is_light(&p.theme);
    let contrast = p.theme == "High contrast";
    let accent = Color32::from_rgb(p.accent[0], p.accent[1], p.accent[2]);
    let (row_h, spacing_y, pad) = match p.density.as_str() {
        "Compact" => (18.0, 3.0, Vec2::new(7.0, 2.0)),
        "Spacious" => (26.0, 9.0, Vec2::new(12.0, 6.0)),
        _ => (21.0, 6.0, Vec2::new(10.0, 4.0)),
    };
    *LOOK.write().unwrap() = Look {
        bg,
        panel,
        card,
        card_hi,
        border,
        text,
        dim,
        accent,
        light,
        contrast,
        glass: p.glass && !contrast,
        fill: p.chart_fill,
        grid: p.chart_grid,
        smooth: p.chart_smooth,
        line: p.line_width.clamp(0.5, 4.0),
        row_h,
        rounding: p.rounding.clamp(0.0, 16.0),
        heat: p.heat_colors,
        row_colors: p.row_colors,
        net_bits: p.net_bits,
        animations: p.animations,
    };
    install_fonts(ctx, &p.typeface);
    ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
    let mut v = if light { egui::Visuals::light() } else { egui::Visuals::dark() };
    let strong = if light { Color32::BLACK } else { Color32::WHITE };
    let r = Rounding::same((p.rounding * 0.6).clamp(0.0, 10.0));
    v.panel_fill = panel;
    v.window_fill = card;
    v.window_stroke = Stroke::new(1.0, border);
    v.extreme_bg_color = bg;
    v.faint_bg_color = card_hi.gamma_multiply(if light { 0.6 } else { 0.5 });
    v.code_bg_color = card_hi;
    v.override_text_color = None;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, text);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, text);
    v.widgets.hovered.fg_stroke = Stroke::new(1.5, strong);
    v.widgets.active.fg_stroke = Stroke::new(2.0, strong);
    v.widgets.open.fg_stroke = Stroke::new(1.0, strong);
    v.selection.bg_fill = accent.gamma_multiply(if light { 0.30 } else { 0.38 });
    v.selection.stroke = Stroke::new(1.0, if light { accent.lerp_to_gamma(Color32::BLACK, 0.4) } else { accent });
    v.hyperlink_color = if light { accent.lerp_to_gamma(Color32::BLACK, 0.4) } else { accent };
    v.window_rounding = Rounding::same(p.rounding.clamp(0.0, 16.0));
    v.menu_rounding = Rounding::same((p.rounding * 0.8).clamp(0.0, 12.0));
    v.widgets.noninteractive.bg_fill = card;
    v.widgets.noninteractive.weak_bg_fill = card;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border);
    v.widgets.noninteractive.rounding = r;
    v.widgets.inactive.bg_fill = card_hi;
    v.widgets.inactive.weak_bg_fill = card_hi;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, if contrast { border } else { border.gamma_multiply(0.8) });
    v.widgets.inactive.rounding = r;
    v.widgets.hovered.bg_fill = card_hi.lerp_to_gamma(accent, 0.22);
    v.widgets.hovered.weak_bg_fill = card_hi.lerp_to_gamma(accent, 0.22);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, accent.gamma_multiply(0.7));
    v.widgets.hovered.rounding = r;
    v.widgets.active.bg_fill = accent.gamma_multiply(0.55);
    v.widgets.active.weak_bg_fill = accent.gamma_multiply(0.55);
    v.widgets.active.rounding = r;
    v.widgets.open.rounding = r;
    v.widgets.open.weak_bg_fill = card_hi;
    v.window_shadow = egui::Shadow { offset: Vec2::new(0.0, 10.0), blur: 28.0, spread: 0.0, color: Color32::from_black_alpha(if light { 36 } else { 150 }) };
    v.popup_shadow = egui::Shadow { offset: Vec2::new(0.0, 6.0), blur: 18.0, spread: 0.0, color: Color32::from_black_alpha(if light { 30 } else { 120 }) };
    v.striped = true;
    v.slider_trailing_fill = true;
    ctx.set_visuals(v);
    let mut style = (*ctx.style()).clone();
    let fs = p.font_size.clamp(10.0, 20.0);
    style.spacing.item_spacing = Vec2::new(8.0, spacing_y);
    style.spacing.button_padding = pad;
    style.spacing.interact_size.y = (row_h + 1.0).max(18.0);
    style.spacing.menu_margin = egui::Margin::same(8.0);
    style.animation_time = if p.animations { 0.14 } else { 0.0 };
    style.text_styles.insert(egui::TextStyle::Body, FontId::proportional(fs));
    style.text_styles.insert(egui::TextStyle::Button, FontId::proportional(fs));
    style.text_styles.insert(egui::TextStyle::Small, FontId::proportional((fs - 2.5).max(9.0)));
    style.text_styles.insert(egui::TextStyle::Heading, FontId::new(fs + 6.5, strong_family()));
    style.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(fs - 1.0));
    ctx.set_style(style);
    if (ctx.zoom_factor() - p.zoom).abs() > 0.001 {
        ctx.set_zoom_factor(p.zoom.clamp(0.6, 2.5));
    }
}

// ------------------------------------------------------------ semantic helpers

/// Network speed in the unit the person picked (bits or bytes per second).
pub fn net_rate(bytes_per_sec: f64) -> String {
    if look().net_bits {
        util::fmt_bits(bytes_per_sec)
    } else {
        util::fmt_rate(bytes_per_sec)
    }
}
pub fn sev_color(s: Severity) -> Color32 {
    match s {
        Severity::Info => BLUE,
        Severity::Warning => YELLOW,
        Severity::Critical => RED,
    }
}

pub fn sev_label(s: Severity) -> &'static str {
    match s {
        Severity::Info => "Info",
        Severity::Warning => "Warning",
        Severity::Critical => "Critical",
    }
}

pub fn load_color(pct: f32) -> Color32 {
    if pct >= 90.0 {
        RED
    } else if pct >= 70.0 {
        ORANGE
    } else if pct >= 40.0 {
        YELLOW
    } else {
        GREEN
    }
}

/// Colour of a diagnostics-timeline category.
pub fn cat_color(cat: &str) -> Color32 {
    match cat {
        "Process" => BLUE,
        "Spike" => ORANGE,
        "Alert" => RED,
        "Automation" | "ETW" => PURPLE,
        "Schedule" | "Report" | "Snapshot" => TEAL,
        "Disk" => GREEN,
        "Dump" => PINK,
        "Recording" => CYAN,
        "Windows log" => YELLOW,
        _ => CYAN,
    }
}

/// Status colour of a 0–100 score where higher is better.
pub fn score_color(score: u32) -> Color32 {
    if score >= 80 {
        GREEN
    } else if score >= 60 {
        YELLOW
    } else {
        RED
    }
}

pub fn score_label(score: u32) -> &'static str {
    if score >= 80 {
        "Healthy"
    } else if score >= 60 {
        "Needs attention"
    } else {
        "Struggling"
    }
}

/// Heat tint for table cells (amber ➡ orange ➡ red).
pub fn heat(pct: f32) -> Color32 {
    let p = (pct / 100.0).clamp(0.0, 1.0);
    if p < 0.04 {
        return Color32::TRANSPARENT;
    }
    let a = (18.0 + p * 140.0) as u8;
    if p < 0.5 {
        Color32::from_rgba_unmultiplied(251, 191, 36, a)
    } else if p < 0.8 {
        Color32::from_rgba_unmultiplied(251, 146, 60, a)
    } else {
        Color32::from_rgba_unmultiplied(248, 113, 113, a)
    }
}

/// Colour for one cell of a utilisation heatmap (cool teal ➡ amber ➡ red).
pub fn heatmap_color(pct: f32) -> Color32 {
    let p = (pct / 100.0).clamp(0.0, 1.0);
    let base = c_bg();
    if p < 0.02 {
        return base.lerp_to_gamma(c_card_hi(), 0.6);
    }
    let c = if p < 0.5 {
        TEAL.lerp_to_gamma(YELLOW, p * 2.0)
    } else {
        YELLOW.lerp_to_gamma(RED, (p - 0.5) * 2.0)
    };
    base.lerp_to_gamma(c, 0.25 + p * 0.75)
}
