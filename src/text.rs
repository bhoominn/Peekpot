//! Text with real per-pixel alpha, so it sits cleanly on a glass window. Uses the Segoe UI fonts that
//! ship with Windows (read from the Fonts folder; nothing is embedded).

use crate::pot::Rgba;
use ab_glyph::{point, Font, FontVec, GlyphId, PxScale, ScaleFont};
use std::sync::OnceLock;
use tiny_skia::PixmapMut;

#[derive(Clone, Copy)]
pub enum Weight {
    Light,
    Regular,
    Semibold,
}

struct Fonts {
    light: FontVec,
    regular: FontVec,
    semibold: FontVec,
}

fn load(names: &[&str]) -> Option<FontVec> {
    let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    names.iter().find_map(|n| std::fs::read(dir.join(n)).ok().and_then(|d| FontVec::try_from_vec(d).ok()))
}

fn fonts() -> &'static Fonts {
    static F: OnceLock<Fonts> = OnceLock::new();
    F.get_or_init(|| {
        let fallback = ["segoeui.ttf", "arial.ttf", "tahoma.ttf", "calibri.ttf"];
        let regular = || load(&fallback).expect("no usable font in the Windows Fonts folder");
        Fonts {
            light: load(&["segoeuil.ttf", "segoeuisl.ttf"]).unwrap_or_else(regular),
            regular: regular(),
            semibold: load(&["seguisb.ttf", "segoeuib.ttf"]).unwrap_or_else(regular),
        }
    })
}

fn font(w: Weight) -> &'static FontVec {
    let f = fonts();
    match w {
        Weight::Light => &f.light,
        Weight::Regular => &f.regular,
        Weight::Semibold => &f.semibold,
    }
}

/// `size` is the em size in pixels, like CSS font-size.
fn scale(font: &FontVec, size: f32) -> PxScale {
    let em = font.units_per_em().unwrap_or(1000.0);
    PxScale::from(size * font.height_unscaled() / em)
}

pub fn measure(w: Weight, size: f32, s: &str, spacing: f32) -> f32 {
    let f = font(w);
    let sc = f.as_scaled(scale(f, size));
    let mut x = 0.0;
    let mut prev: Option<GlyphId> = None;
    for ch in s.chars() {
        let id = sc.glyph_id(ch);
        if let Some(p) = prev {
            x += sc.kern(p, id);
        }
        x += sc.h_advance(id) + spacing;
        prev = Some(id);
    }
    x
}

/// Draws `s` with its baseline at `y`, left edge at `x`. `fill` gives the colour at each pixel
/// (so text can carry a gradient). Returns the advance width.
pub fn draw(pm: &mut PixmapMut, w: Weight, size: f32, s: &str, x: f32, y: f32, spacing: f32, fill: &dyn Fn(f32, f32) -> Rgba) -> f32 {
    let f = font(w);
    let sc = f.as_scaled(scale(f, size));
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    let mut caret = x;
    let mut prev: Option<GlyphId> = None;
    for ch in s.chars() {
        let id = sc.glyph_id(ch);
        if let Some(p) = prev {
            caret += sc.kern(p, id);
        }
        let glyph = id.with_scale_and_position(sc.scale(), point(caret, y));
        if let Some(o) = f.outline_glyph(glyph) {
            let b = o.px_bounds();
            let (bx, by) = (b.min.x.floor() as i32, b.min.y.floor() as i32);
            o.draw(|gx, gy, cov| {
                let (px, py) = (bx + gx as i32, by + gy as i32);
                if px < 0 || py < 0 || px >= pw || py >= ph || cov <= 0.0 {
                    return;
                }
                let c = fill(px as f32, py as f32);
                let a = (cov.min(1.0).powf(0.85)) * (c.3 as f32 / 255.0);
                let i = ((py * pw + px) * 4) as usize;
                let inv = 1.0 - a;
                data[i] = (c.0 as f32 * a + data[i] as f32 * inv).round() as u8;
                data[i + 1] = (c.1 as f32 * a + data[i + 1] as f32 * inv).round() as u8;
                data[i + 2] = (c.2 as f32 * a + data[i + 2] as f32 * inv).round() as u8;
                data[i + 3] = (255.0 * a + data[i + 3] as f32 * inv).round() as u8;
            });
        }
        caret += sc.h_advance(id) + spacing;
        prev = Some(id);
    }
    caret - x
}

pub fn solid(c: Rgba) -> impl Fn(f32, f32) -> Rgba {
    move |_, _| c
}
