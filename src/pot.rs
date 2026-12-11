//! The glass pot (20 x 20 grid, y up), used for the app icon, the tray icon and the flyout. Drawn with tiny-skia.

use tiny_skia::*;

pub type Rgba = (u8, u8, u8, u8);

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Path {
    let k = 0.5523 * r;
    let mut b = PathBuilder::new();
    b.move_to(x + r, y);
    b.line_to(x + w - r, y);
    b.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    b.line_to(x + w, y + h - r);
    b.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    b.line_to(x + r, y + h);
    b.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    b.line_to(x, y + r);
    b.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    b.close();
    b.finish().unwrap()
}

fn body() -> Path {
    let mut b = PathBuilder::new();
    b.move_to(3.6, 11.0);
    b.line_to(3.6, 4.6);
    b.cubic_to(3.6, 2.7, 4.8, 1.4, 6.6, 1.4);
    b.line_to(13.4, 1.4);
    b.cubic_to(15.2, 1.4, 16.4, 2.7, 16.4, 4.6);
    b.line_to(16.4, 11.0);
    b.close();
    b.finish().unwrap()
}

fn mix(a: Rgba, b: Rgba, f: f32) -> Rgba {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * f).round() as u8;
    (l(a.0, b.0), l(a.1, b.1), l(a.2, b.2), l(a.3, b.3))
}

/// The glass pot: a translucent body with liquid in it (layers bottom to top, fractions adding up to 1),
/// a rim, handles and, while an agent runs, steam. `t` is seconds, for the waves and the steam; a negative
/// `t` draws a still picture (icons, previews). `size` is the square it is drawn in, in pixels.
pub fn draw_glass(pm: &mut PixmapMut, x: f32, y: f32, size: f32, layers: &[(Rgba, f64)], t: f32, steam: bool, ink: Rgba, glass: Rgba, steam_ink: Rgba) {
    use crate::gfx;
    let k = size / 20.0;
    let tr = Transform::from_row(k, 0.0, 0.0, -k, x, y + 20.0 * k);
    let body = body();
    let still = t < 0.0;
    let t = if still { 0.0 } else { t };

    // glass body
    pm.fill_path(&body, &gfx::shaded(gfx::vgrad(11.0, gfx::alpha(glass, glass.3 as f32 / 255.0 * 1.4), 1.4, gfx::alpha(glass, glass.3 as f32 / 255.0 * 0.5))), FillRule::Winding, tr, None);

    // liquid
    let total: f32 = layers.iter().map(|l| l.1 as f32).sum();
    if total > 0.0 {
        let mut mask = Mask::new(pm.width(), pm.height()).unwrap();
        mask.fill_path(&body, FillRule::Winding, true, tr);
        let n = layers.len();
        let mut cum = Vec::with_capacity(n);
        let mut acc = 0.0f32;
        for (_, f) in layers {
            acc += *f as f32 / total;
            cum.push(acc);
        }
        // paint the tallest first so each lower layer sits in front of it
        for i in (0..n).rev() {
            if layers[i].1 <= 0.0 {
                continue;
            }
            let top = 1.4 + 7.6 * cum[i];
            let amp = if i == n - 1 { 0.26 } else { 0.18 };
            let phase = t * 2.1 + i as f32 * 1.3 + if still { 0.6 } else { 0.0 };
            let mut b = PathBuilder::new();
            b.move_to(3.0, 0.8);
            let steps = 40;
            for s in 0..=steps {
                let px = 3.0 + 14.0 * s as f32 / steps as f32;
                let wy = top + amp * ((px - 3.6) * std::f32::consts::TAU / 12.8 + phase).sin();
                b.line_to(px, wy);
            }
            b.line_to(17.0, 0.8);
            b.close();
            let base = layers[i].0;
            let paint = gfx::shaded(gfx::vgrad(top + 0.4, mix(base, (255, 255, 255, base.3), 0.28), 1.4, mix(base, (0, 0, 0, base.3), 0.18)));
            pm.fill_path(&b.finish().unwrap(), &paint, FillRule::Winding, tr, Some(&mask));
            // bright meniscus line
            let mut m = PathBuilder::new();
            for s in 0..=steps {
                let px = 3.6 + 12.8 * s as f32 / steps as f32;
                let wy = top + amp * ((px - 3.6) * std::f32::consts::TAU / 12.8 + phase).sin();
                if s == 0 { m.move_to(px, wy) } else { m.line_to(px, wy) }
            }
            let stroke = Stroke { width: 0.28, ..Stroke::default() };
            pm.stroke_path(&m.finish().unwrap(), &gfx::solid((255, 255, 255, 90)), &stroke, tr, Some(&mask));
        }
    }

    // glass highlights and outline
    let outline = Stroke { width: 0.75, ..Stroke::default() };
    pm.stroke_path(&body, &gfx::solid(gfx::alpha(ink, 0.55)), &outline, tr, None);
    let mut hl = PathBuilder::new();
    hl.move_to(4.9, 9.8);
    hl.line_to(4.9, 5.2);
    let hs = Stroke { width: 0.7, line_cap: LineCap::Round, ..Stroke::default() };
    pm.stroke_path(&hl.finish().unwrap(), &gfx::solid((255, 255, 255, 70)), &hs, tr, None);

    // rim and handles
    let rim = gfx::shaded(gfx::vgrad(12.8, gfx::alpha(ink, 0.95), 11.0, gfx::alpha(ink, 0.62)));
    pm.fill_path(&rounded_rect(2.2, 11.0, 15.6, 1.8, 0.9), &rim, FillRule::Winding, tr, None);
    let hp = gfx::solid(gfx::alpha(ink, 0.8));
    pm.fill_path(&rounded_rect(0.4, 7.8, 3.4, 1.6, 0.8), &hp, FillRule::Winding, tr, None);
    pm.fill_path(&rounded_rect(16.2, 7.8, 3.4, 1.6, 0.8), &hp, FillRule::Winding, tr, None);

    // steam
    if steam {
        for (i, sx) in [6.6f32, 10.0, 13.4].into_iter().enumerate() {
            let (u, a, sway) = if still {
                (0.25, 0.95, 0.0)
            } else {
                let u = (t * 0.42 + i as f32 * 0.33) % 1.0;
                (u, (u * std::f32::consts::PI).sin().powf(0.7), (t * 1.3 + i as f32 * 1.9).sin() * 0.8)
            };
            let rise = u * 1.4;
            let mut b = PathBuilder::new();
            b.move_to(sx, 13.9 + rise * 0.5);
            b.cubic_to(sx + 1.7 + sway, 15.7 + rise, sx - 1.7 + sway, 17.5 + rise, sx + sway * 0.4, 19.2 + rise * 0.6);
            let path = b.finish().unwrap();
            let glow = Stroke { width: 1.9, line_cap: LineCap::Round, ..Stroke::default() };
            pm.stroke_path(&path, &gfx::solid(gfx::alpha(steam_ink, 0.16 * a)), &glow, tr, None);
            let st = Stroke { width: 0.8, line_cap: LineCap::Round, ..Stroke::default() };
            pm.stroke_path(&path, &gfx::solid(gfx::alpha(steam_ink, a)), &st, tr, None);
        }
    }
}

/// The app icon: a glass tile, a soft orange glow, and the glass pot with its steam.
pub fn app_icon(px: u32) -> Pixmap {
    icon(px, true, false)
}

/// The tray icon: the same glass tile, filled edge to edge so it stays legible at 16-32 px. Steam only while an agent runs.
pub fn tray_icon(px: u32, steam: bool) -> Pixmap {
    icon(px, steam, true)
}

fn icon(px: u32, steam: bool, tight: bool) -> Pixmap {
    use crate::gfx;
    let mut pm = Pixmap::new(px, px).unwrap();
    let s = px as f32;
    // margin around the tile, and the pot's share of it
    let (m0, pot_at, pot_size) = if tight { (0.02, 0.12, 0.76) } else { (0.06, 0.2, 0.6) };
    let side = 1.0 - 2.0 * m0;
    let radius = side * 0.24;
    {
        let mut m = pm.as_mut();
        let tile = gfx::rrect(s * m0, s * m0, s * side, s * side, s * radius);
        let mask = gfx::mask_for(px, px, &tile);
        gfx::fill(&mut m, &tile, &gfx::shaded(gfx::vgrad(s * m0, (44, 40, 70, 255), s * (1.0 - m0), (12, 12, 22, 255))));
        gfx::glow(&mut m, s * 0.5, s * 0.78, s * 0.55, (255, 150, 30, 120), Some(&mask));
        gfx::glow(&mut m, s * 0.18, s * 0.96, s * 0.6, (140, 100, 255, 70), Some(&mask));
        // glass sheen across the top
        let sheen = gfx::rrect(s * m0, s * m0, s * side, s * side * 0.5, s * radius);
        gfx::fill_masked(&mut m, &sheen, &gfx::shaded(gfx::vgrad(s * m0, (255, 255, 255, 46), s * 0.5, (255, 255, 255, 0))), &mask);
        gfx::stroke(&mut m, &tile, &gfx::shaded(gfx::vgrad(s * m0, (255, 255, 255, 90), s * (1.0 - m0), (255, 255, 255, 18))), (s * 0.012).max(1.0));
        let layers = [((255, 159, 10, 255), 1.0)];
        draw_glass(&mut m, s * pot_at, s * pot_at, s * pot_size, &layers, -1.0, steam, (255, 255, 255, 255), (255, 255, 255, 40), (255, 190, 80, 255));
    }
    pm
}
