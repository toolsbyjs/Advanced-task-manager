//! Renders the application icon ("Graphite + Aurora" style) and writes
//! `assets/icon.ico` (16–256 px) plus `assets/icon-256.png` and `assets/icon-512.png`.
//!
//!     cargo run --example make_icon
//!
//! Drawn with signed-distance shapes at high resolution and filtered down, so every size is
//! smooth. Small sizes (≤ 32 px) use a simplified drawing with a thicker line so they stay
//! readable in the taskbar and Explorer.

use image::{imageops, ImageBuffer, Rgba};
use std::io::Write;

type Px = [f32; 4]; // premultiplied RGBA, 0..1

struct Canvas {
    n: usize,
    px: Vec<Px>,
}

impl Canvas {
    fn new(n: usize) -> Self {
        Canvas { n, px: vec![[0.0; 4]; n * n] }
    }
    /// Blend a straight-alpha colour over pixel (x, y).
    fn over(&mut self, x: usize, y: usize, c: [f32; 3], a: f32) {
        let a = a.clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        let p = &mut self.px[y * self.n + x];
        for i in 0..3 {
            p[i] = c[i] * a + p[i] * (1.0 - a);
        }
        p[3] = a + p[3] * (1.0 - a);
    }
}

fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}
fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Signed distance to a rounded rectangle (negative inside).
fn rrect(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (x - cx).abs() - hw + r;
    let qy = (y - cy).abs() - hh + r;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}
fn seg_dist(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let (wx, wy) = (px - a.0, py - a.1);
    let t = ((wx * vx + wy * vy) / (vx * vx + vy * vy).max(1e-9)).clamp(0.0, 1.0);
    let (dx, dy) = (px - (a.0 + vx * t), py - (a.1 + vy * t));
    ((dx * dx + dy * dy).sqrt(), t)
}

const CYAN: (u8, u8, u8) = (34, 211, 238);
const TEAL: (u8, u8, u8) = (45, 212, 191);
const VIOLET: (u8, u8, u8) = (167, 139, 250);

fn aurora(t: f32) -> [f32; 3] {
    let c = rgb(CYAN.0, CYAN.1, CYAN.2);
    let te = rgb(TEAL.0, TEAL.1, TEAL.2);
    let v = rgb(VIOLET.0, VIOLET.1, VIOLET.2);
    if t < 0.5 {
        mix(c, te, t * 2.0)
    } else {
        mix(te, v, (t - 0.5) * 2.0)
    }
}

/// Catmull-Rom spline through the points, sampled densely.
fn spline(pts: &[(f32, f32)], per: usize) -> Vec<(f32, f32)> {
    let mut out = vec![];
    for i in 0..pts.len() - 1 {
        let p0 = pts[i.saturating_sub(1)];
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = pts[(i + 2).min(pts.len() - 1)];
        for k in 0..per {
            let t = k as f32 / per as f32;
            let (t2, t3) = (t * t, t * t * t);
            let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
            out.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1)));
        }
    }
    out.push(*pts.last().unwrap());
    out
}

/// Draw the icon at `n`×`n` pixels. `simple` drops fine detail for tiny sizes.
fn render(n: usize, simple: bool) -> Canvas {
    let mut cv = Canvas::new(n);
    let s = n as f32;
    let aa = 1.2 / s; // edge softness in normalized units
    // tile geometry (normalized 0..1)
    let (tcx, tcy, thw, thh, tr) = if simple { (0.5, 0.5, 0.47, 0.47, 0.16) } else { (0.5, 0.485, 0.405, 0.405, 0.115) };
    // screen geometry
    let (scx, scy, shw, shh, sr) = if simple { (0.5, 0.52, 0.36, 0.30, 0.07) } else { (0.5, 0.505, 0.305, 0.255, 0.04) };
    let (sl, sri, st, sb) = (scx - shw, scx + shw, scy - shh, scy + shh);
    // telemetry line (x across the screen, y as share of screen height from the bottom)
    let ys: [f32; 16] = [0.26, 0.31, 0.28, 0.36, 0.33, 0.41, 0.38, 0.55, 0.86, 0.47, 0.56, 0.50, 0.60, 0.68, 0.62, 0.74];
    let margin = if simple { 0.06 } else { 0.035 };
    let raw: Vec<(f32, f32)> = ys
        .iter()
        .enumerate()
        .map(|(i, y)| {
            let x = sl + margin + (sri - sl - 2.0 * margin) * i as f32 / (ys.len() - 1) as f32;
            (x, sb - margin - (sb - st - 2.0 * margin) * y)
        })
        .collect();
    let line = spline(&raw, if simple { 4 } else { 14 });
    let lw = if simple { 0.045 } else { 0.0145 };
    let bars: [f32; 7] = [0.32, 0.55, 0.40, 0.72, 0.48, 0.62, 0.36];

    for yi in 0..n {
        for xi in 0..n {
            let x = (xi as f32 + 0.5) / s;
            let y = (yi as f32 + 0.5) / s;
            // 1. soft drop shadow
            if !simple {
                let d = rrect(x, y, tcx, tcy + 0.03, thw, thh, tr);
                let a = if d < 0.0 { 0.38 } else { 0.38 * (-(d / 0.032).powi(2)).exp() };
                cv.over(xi, yi, [0.0, 0.0, 0.0], a);
            }
            // 2. tile body
            let dt = rrect(x, y, tcx, tcy, thw, thh, tr);
            let cov = smooth(aa, -aa, dt);
            if cov <= 0.0 {
                continue;
            }
            let v = ((y - (tcy - thh)) / (2.0 * thh)).clamp(0.0, 1.0);
            let mut col = mix(rgb(46, 55, 70), rgb(11, 14, 19), v.powf(0.9));
            // aurora glows in the tile
            let g1 = (-(((x - 0.12).powi(2) + (y - 1.0).powi(2)) / 0.22)).exp() * 0.30;
            let g2 = (-(((x - 0.95).powi(2) + (y - 0.05).powi(2)) / 0.20)).exp() * 0.34;
            col = mix(col, rgb(CYAN.0, CYAN.1, CYAN.2), g1);
            col = mix(col, rgb(VIOLET.0, VIOLET.1, VIOLET.2), g2);
            cv.over(xi, yi, col, cov);
            // 3. bevel rim: light on top, dark at the bottom
            let rim_w = if simple { 0.03 } else { 0.016 };
            if dt > -rim_w {
                let k = smooth(-rim_w, 0.0, dt) * cov;
                let top = 1.0 - v;
                cv.over(xi, yi, [1.0, 1.0, 1.0], k * 0.30 * top.powf(1.5));
                cv.over(xi, yi, [0.0, 0.0, 0.0], k * 0.35 * v.powf(2.0));
            }
            // 4. screen
            let ds = rrect(x, y, scx, scy, shw, shh, sr);
            let in_s = smooth(aa, -aa, ds);
            if in_s > 0.0 {
                let sv = ((y - st) / (sb - st)).clamp(0.0, 1.0);
                cv.over(xi, yi, mix(rgb(5, 8, 12), rgb(10, 14, 20), sv), in_s * 0.96);
                // inner shadow along the top edge of the recess
                cv.over(xi, yi, [0.0, 0.0, 0.0], in_s * 0.55 * (1.0 - smooth(0.0, 0.06, y - st)));
                if !simple {
                    // grid
                    for i in 1..4 {
                        let gy = st + (sb - st) * i as f32 / 4.0;
                        let a = smooth(0.0035, 0.0015, (y - gy).abs());
                        cv.over(xi, yi, rgb(70, 82, 100), in_s * a * 0.35);
                    }
                    for i in 1..6 {
                        let gx = sl + (sri - sl) * i as f32 / 6.0;
                        let a = smooth(0.0035, 0.0015, (x - gx).abs());
                        cv.over(xi, yi, rgb(70, 82, 100), in_s * a * 0.22);
                    }
                    // core bars in the background
                    let bw = (sri - sl - 2.0 * margin) / bars.len() as f32;
                    for (i, h) in bars.iter().enumerate() {
                        let bx0 = sl + margin + bw * i as f32 + bw * 0.18;
                        let bx1 = bx0 + bw * 0.64;
                        let top = sb - 0.012 - (sb - st) * 0.42 * h;
                        if x > bx0 && x < bx1 && y > top && y < sb - 0.012 {
                            let t = (y - top) / (sb - 0.012 - top);
                            cv.over(xi, yi, rgb(TEAL.0, TEAL.1, TEAL.2), in_s * (0.20 - 0.14 * t));
                        }
                    }
                }
                // area under the line
                if let Some(ly) = line_y_at(&line, x) {
                    if y > ly {
                        let t = ((y - ly) / (sb - ly).max(1e-3)).clamp(0.0, 1.0);
                        let tx = ((x - sl) / (sri - sl)).clamp(0.0, 1.0);
                        cv.over(xi, yi, aurora(tx), in_s * 0.38 * (1.0 - t).powf(1.6));
                    }
                }
                // line glow and line
                let mut best = (f32::MAX, 0.0);
                for w in line.windows(2) {
                    let (d, _) = seg_dist(x, y, w[0], w[1]);
                    if d < best.0 {
                        best = (d, w[0].0);
                    }
                }
                let tx = ((best.1 - sl) / (sri - sl)).clamp(0.0, 1.0);
                let lc = aurora(tx);
                let glow = if simple { 0.05 } else { 0.035 };
                cv.over(xi, yi, lc, in_s * 0.55 * (-(best.0 / glow).powi(2)).exp());
                cv.over(xi, yi, lc, in_s * smooth(lw / 2.0 + aa, lw / 2.0 - aa, best.0));
                // bright core of the line
                cv.over(xi, yi, mix(lc, [1.0, 1.0, 1.0], 0.55), in_s * 0.6 * smooth(lw * 0.22 + aa, lw * 0.22 - aa, best.0));
                // live dot at the newest point
                let end = *line.last().unwrap();
                let de = ((x - end.0).powi(2) + (y - end.1).powi(2)).sqrt();
                let dr = if simple { 0.06 } else { 0.026 };
                cv.over(xi, yi, rgb(CYAN.0, CYAN.1, CYAN.2), in_s.max(0.0) * 0.6 * (-(de / (dr * 2.2)).powi(2)).exp());
                cv.over(xi, yi, aurora(1.0), smooth(dr + aa, dr - aa, de));
                cv.over(xi, yi, [1.0, 1.0, 1.0], smooth(dr * 0.5 + aa, dr * 0.5 - aa, de));
            }
            // screen bezel line
            if !simple {
                let a = smooth(0.004, 0.0015, ds.abs());
                cv.over(xi, yi, rgb(80, 94, 116), a * 0.55 * cov);
            }
            // 5. status LED top-right of the tile
            if !simple {
                let (lx, ly, lr) = (0.775, 0.175, 0.022);
                let d = ((x - lx).powi(2) + (y - ly).powi(2)).sqrt();
                cv.over(xi, yi, rgb(52, 211, 153), 0.5 * (-(d / (lr * 2.4)).powi(2)).exp() * cov);
                cv.over(xi, yi, rgb(52, 211, 153), smooth(lr + aa, lr - aa, d));
                cv.over(xi, yi, [1.0, 1.0, 1.0], 0.7 * smooth(lr * 0.45 + aa, lr * 0.45 - aa, ((x - lx + lr * 0.25).powi(2) + (y - ly + lr * 0.25).powi(2)).sqrt()));
                // two small "window" dots to the left
                for (i, c) in [(0usize, rgb(90, 102, 122)), (1, rgb(90, 102, 122))] {
                    let dx = lx - 0.065 * (i as f32 + 1.0);
                    let d = ((x - dx).powi(2) + (y - ly).powi(2)).sqrt();
                    cv.over(xi, yi, c, 0.8 * smooth(lr * 0.8 + aa, lr * 0.8 - aa, d));
                }
            }
            // 6. glass highlight over the upper part of the tile
            let curve = tcy - thh * 0.15 + 0.10 * ((x - 0.5) * 2.0).powi(2);
            if y < curve {
                let t = ((y - (tcy - thh)) / (curve - (tcy - thh))).clamp(0.0, 1.0);
                cv.over(xi, yi, [1.0, 1.0, 1.0], cov * (if simple { 0.07 } else { 0.10 }) * (1.0 - t));
            }
        }
    }
    cv
}

/// The line's y at x (screen space), by linear interpolation of the sampled spline.
fn line_y_at(line: &[(f32, f32)], x: f32) -> Option<f32> {
    for w in line.windows(2) {
        if x >= w[0].0 && x <= w[1].0 {
            let t = (x - w[0].0) / (w[1].0 - w[0].0).max(1e-9);
            return Some(w[0].1 + (w[1].1 - w[0].1) * t);
        }
    }
    None
}

/// Filter a premultiplied canvas down to `size` and return straight-alpha RGBA8.
fn downsample(cv: &Canvas, size: u32) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let n = cv.n as u32;
    let src: ImageBuffer<Rgba<f32>, Vec<f32>> = ImageBuffer::from_fn(n, n, |x, y| Rgba(cv.px[(y * n + x) as usize]));
    let small = if size == n { src } else { imageops::resize(&src, size, size, imageops::FilterType::CatmullRom) };
    ImageBuffer::from_fn(size, size, |x, y| {
        let p = small.get_pixel(x, y).0;
        let a = p[3].clamp(0.0, 1.0);
        let un = |c: f32| if a > 1e-4 { (c / a).clamp(0.0, 1.0) } else { 0.0 };
        Rgba([(un(p[0]) * 255.0).round() as u8, (un(p[1]) * 255.0).round() as u8, (un(p[2]) * 255.0).round() as u8, (a * 255.0).round() as u8])
    })
}

fn png_bytes(img: &ImageBuffer<Rgba<u8>, Vec<u8>>) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).expect("png");
    out.into_inner()
}

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    std::fs::create_dir_all(&root).unwrap();
    println!("Rendering detailed icon…");
    let big = render(1024, false);
    println!("Rendering simplified icon for small sizes…");
    let small = render(512, true);
    let sizes: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];
    let mut entries: Vec<(u32, Vec<u8>)> = vec![];
    for &sz in &sizes {
        let img = if sz <= 32 { downsample(&small, sz) } else { downsample(&big, sz) };
        entries.push((sz, png_bytes(&img)));
        // previews of every size (build output, not committed)
        let prev = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("icon-preview");
        std::fs::create_dir_all(&prev).ok();
        img.save(prev.join(format!("icon-{sz}.png"))).ok();
    }
    std::fs::write(root.join("icon-256.png"), &entries.last().unwrap().1).unwrap();
    std::fs::write(root.join("icon-512.png"), png_bytes(&downsample(&big, 512))).unwrap();
    // ICO with PNG-compressed images (Windows Vista and later)
    let mut ico = vec![];
    ico.write_all(&[0, 0, 1, 0]).unwrap();
    ico.write_all(&(entries.len() as u16).to_le_bytes()).unwrap();
    let mut offset = 6 + 16 * entries.len() as u32;
    for (sz, data) in &entries {
        let b = if *sz >= 256 { 0u8 } else { *sz as u8 };
        ico.write_all(&[b, b, 0, 0]).unwrap();
        ico.write_all(&1u16.to_le_bytes()).unwrap();
        ico.write_all(&32u16.to_le_bytes()).unwrap();
        ico.write_all(&(data.len() as u32).to_le_bytes()).unwrap();
        ico.write_all(&offset.to_le_bytes()).unwrap();
        offset += data.len() as u32;
    }
    for (_, data) in &entries {
        ico.write_all(data).unwrap();
    }
    std::fs::write(root.join("icon.ico"), &ico).unwrap();
    println!("Wrote {} ({} sizes), icon-256.png and icon-512.png", root.join("icon.ico").display(), entries.len());
}
