//! Small drawing helpers on top of tiny-skia: rounded rectangles, gradients, glows.

use crate::pot::Rgba;
use tiny_skia::*;

pub fn color(c: Rgba) -> Color {
    Color::from_rgba8(c.0, c.1, c.2, c.3)
}

pub fn alpha(c: Rgba, a: f32) -> Rgba {
    (c.0, c.1, c.2, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn solid(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.0, c.1, c.2, c.3);
    p.anti_alias = true;
    p
}

pub fn shaded(shader: Shader<'static>) -> Paint<'static> {
    Paint { shader, anti_alias: true, ..Paint::default() }
}

pub fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Path {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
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
    b.finish().unwrap_or_else(|| PathBuilder::from_rect(Rect::from_xywh(x, y, w.max(1.0), h.max(1.0)).unwrap()))
}

pub fn circle(cx: f32, cy: f32, r: f32) -> Path {
    let mut b = PathBuilder::new();
    b.push_circle(cx, cy, r);
    b.finish().unwrap()
}

pub fn fill(pm: &mut PixmapMut, path: &Path, paint: &Paint) {
    pm.fill_path(path, paint, FillRule::Winding, Transform::identity(), None);
}

pub fn fill_masked(pm: &mut PixmapMut, path: &Path, paint: &Paint, mask: &Mask) {
    pm.fill_path(path, paint, FillRule::Winding, Transform::identity(), Some(mask));
}

pub fn stroke(pm: &mut PixmapMut, path: &Path, paint: &Paint, width: f32) {
    let s = Stroke { width, ..Stroke::default() };
    pm.stroke_path(path, paint, &s, Transform::identity(), None);
}

/// Vertical gradient between two colours over y0..y1.
pub fn vgrad(y0: f32, c0: Rgba, y1: f32, c1: Rgba) -> Shader<'static> {
    LinearGradient::new(
        Point::from_xy(0.0, y0),
        Point::from_xy(0.0, y1.max(y0 + 0.01)),
        vec![GradientStop::new(0.0, color(c0)), GradientStop::new(1.0, color(c1))],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap_or(Shader::SolidColor(color(c0)))
}

pub fn hgrad(x0: f32, c0: Rgba, x1: f32, c1: Rgba) -> Shader<'static> {
    LinearGradient::new(
        Point::from_xy(x0, 0.0),
        Point::from_xy(x1.max(x0 + 0.01), 0.0),
        vec![GradientStop::new(0.0, color(c0)), GradientStop::new(1.0, color(c1))],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap_or(Shader::SolidColor(color(c0)))
}

/// A soft round glow: `c` at the centre fading to nothing at `r`.
pub fn glow(pm: &mut PixmapMut, cx: f32, cy: f32, r: f32, c: Rgba, mask: Option<&Mask>) {
    let shader = RadialGradient::new(
        Point::from_xy(cx, cy),
        0.0,
        Point::from_xy(cx, cy),
        r,
        vec![
            GradientStop::new(0.0, color(c)),
            GradientStop::new(0.45, color(alpha(c, c.3 as f32 / 255.0 * 0.45))),
            GradientStop::new(1.0, color(alpha(c, 0.0))),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    );
    if let Some(sh) = shader {
        let p = shaded(sh);
        pm.fill_path(&circle(cx, cy, r), &p, FillRule::Winding, Transform::identity(), mask);
    }
}

pub fn mask_for(w: u32, h: u32, path: &Path) -> Mask {
    let mut m = Mask::new(w, h).unwrap();
    m.fill_path(path, FillRule::Winding, true, Transform::identity());
    m
}
