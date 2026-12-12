//! `--preview <dir> [--demo]`: renders the flyout over a made-up wallpaper, with the glass blur simulated,
//! so the design can be checked (and screenshotted) without opening the tray. `--demo` uses sample data.

use crate::gfx;
use crate::render::{self, UiState, View};
use crate::rule::Bucket;
use crate::store::{self, File, Store};
use chrono::{Duration, Local, Utc};
use std::collections::BTreeMap;
use tiny_skia::*;

fn demo_view() -> View {
    let now = Local::now();
    let today = store::day_of(now);
    // watching, waiting, alongside, solo, away, agents (seconds)
    let data: [[i64; 6]; 7] = [
        [3600, 300, 5400, 9000, 3000, 9000],
        [5400, 420, 6600, 7200, 2400, 12000],
        [2700, 180, 4800, 11000, 3600, 7000],
        [6300, 600, 7200, 6000, 2400, 14000],
        [4500, 240, 5400, 8400, 3000, 10500],
        [7200, 720, 6000, 5400, 2400, 15000],
        [4440, 300, 5400, 9000, 3600, 8400],
    ];
    let mut days = BTreeMap::new();
    for (i, d) in data.iter().enumerate() {
        let key = (today + Duration::days(i as i64 - 6)).format("%Y-%m-%d").to_string();
        let mut m = BTreeMap::new();
        for (k, v) in ["watching", "waiting", "alongside", "solo", "away", "agents"].iter().zip(d) {
            m.insert(k.to_string(), *v);
        }
        days.insert(key, m);
    }
    let store = Store { file: File { first_seen: Utc::now() - Duration::days(20), days } };
    View {
        status: "Claude Code is running · you’re watching".into(),
        paused: false,
        running: true,
        waiting: false,
        bucket: Some(Bucket::Watching),
        today: store.totals(&today.format("%Y-%m-%d").to_string()),
        week: store::last_seven_days(&store, now),
    }
}

fn real_view() -> View {
    let mut logs = crate::logs::AgentLogs::new();
    let sample = crate::sample::Sample::take(&mut logs, crate::rule::now(), false);
    let store = Store::load();
    let now = store::local(crate::rule::now());
    View {
        status: sample.status(),
        paused: false,
        running: !sample.running().is_empty(),
        waiting: !sample.waiting().is_empty(),
        bucket: (!sample.turns.is_empty()).then_some(sample.bucket),
        today: store.totals(&store::day_key(now)),
        week: store::last_seven_days(&store, now),
    }
}

fn wallpaper(w: u32, h: u32, dark: bool) -> Pixmap {
    let mut pm = Pixmap::new(w, h).unwrap();
    let (wf, hf) = (w as f32, h as f32);
    let (a, b) = if dark { ((14, 16, 46, 255), (58, 22, 84, 255)) } else { ((170, 205, 255, 255), (255, 214, 190, 255)) };
    let sh = LinearGradient::new(Point::from_xy(0.0, 0.0), Point::from_xy(wf, hf), vec![GradientStop::new(0.0, gfx::color(a)), GradientStop::new(1.0, gfx::color(b))], SpreadMode::Pad, Transform::identity()).unwrap();
    pm.fill_rect(Rect::from_xywh(0.0, 0.0, wf, hf).unwrap(), &gfx::shaded(sh), Transform::identity(), None);
    let mut m = pm.as_mut();
    let blobs: [(f32, f32, f32, (u8, u8, u8, u8)); 5] = if dark {
        [(0.15, 0.2, 0.55, (255, 90, 120, 150)), (0.85, 0.25, 0.5, (70, 120, 255, 150)), (0.5, 0.95, 0.6, (255, 150, 40, 120)), (0.1, 0.9, 0.4, (130, 70, 255, 130)), (0.9, 0.8, 0.45, (60, 200, 200, 100))]
    } else {
        [(0.15, 0.2, 0.55, (255, 150, 170, 170)), (0.85, 0.25, 0.5, (120, 170, 255, 170)), (0.5, 0.95, 0.6, (255, 200, 120, 150)), (0.1, 0.9, 0.4, (200, 160, 255, 150)), (0.9, 0.8, 0.45, (130, 230, 220, 140))]
    };
    for (x, y, r, c) in blobs {
        gfx::glow(&mut m, x * wf, y * hf, r * wf.max(hf), c, None);
    }
    pm
}

/// A box blur, three passes, on a fully opaque pixmap.
fn blur(pm: &mut Pixmap, radius: usize) {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let data = pm.data_mut();
    let mut tmp = vec![0u8; data.len()];
    for _ in 0..3 {
        for (horizontal, (len, lines)) in [(true, (w, h)), (false, (h, w))] {
            let (src, dst): (&[u8], &mut [u8]) = if horizontal { (&*data, &mut tmp) } else { (&*data, &mut tmp) };
            let stride = if horizontal { 4 } else { w * 4 };
            let line_step = if horizontal { w * 4 } else { 4 };
            for l in 0..lines {
                let base = l * line_step;
                for c in 0..3 {
                    let mut acc = 0i32;
                    let at = |i: isize| -> i32 { src[base + (i.clamp(0, len as isize - 1) as usize) * stride + c] as i32 };
                    for i in -(radius as isize)..=(radius as isize) {
                        acc += at(i);
                    }
                    for i in 0..len {
                        dst[base + i * stride + c] = (acc / (2 * radius as i32 + 1)) as u8;
                        acc += at(i as isize + radius as isize + 1) - at(i as isize - radius as isize);
                    }
                    for i in 0..len {
                        dst[base + i * stride + 3] = 255;
                    }
                }
            }
            data.copy_from_slice(&tmp);
        }
    }
}

fn compose(frame: &Pixmap, wall: &mut Pixmap, x: i32, y: i32, scale: f32, dark: bool) {
    let (fw, fh) = (frame.width(), frame.height());
    // the wallpaper behind the window, blurred like acrylic
    let mut bg = Pixmap::new(fw, fh).unwrap();
    for row in 0..fh as usize {
        let src = ((y as usize + row) * wall.width() as usize + x as usize) * 4;
        bg.data_mut()[row * fw as usize * 4..(row + 1) * fw as usize * 4].copy_from_slice(&wall.data()[src..src + fw as usize * 4]);
    }
    blur(&mut bg, (14.0 * scale) as usize);
    // the system's own acrylic tint over the blur
    {
        let mut m = bg.as_mut();
        let t = if dark { (32, 32, 32, 130) } else { (246, 246, 246, 140) };
        m.fill_rect(Rect::from_xywh(0.0, 0.0, fw as f32, fh as f32).unwrap(), &gfx::solid(t), Transform::identity(), None);
    }
    let (xf, yf) = (x as f32, y as f32);
    let (ww, wh) = (wall.width(), wall.height());
    let shape = gfx::rrect(xf, yf, fw as f32, fh as f32, 8.0 * scale);
    let mask = gfx::mask_for(ww, wh, &shape);
    {
        let mut m = wall.as_mut();
        for i in (1..=14).rev() {
            let g = i as f32 * 2.2 * scale;
            gfx::fill(&mut m, &gfx::rrect(xf - g, yf - g + 10.0 * scale, fw as f32 + 2.0 * g, fh as f32 + 2.0 * g, 8.0 * scale + g), &gfx::solid((0, 0, 0, 5)));
        }
    }
    let paint = PixmapPaint::default();
    wall.draw_pixmap(x, y, bg.as_ref(), &paint, Transform::identity(), Some(&mask));
    wall.draw_pixmap(x, y, frame.as_ref(), &paint, Transform::identity(), Some(&mask));
}

pub fn run(dir: &str, demo: bool) {
    let view = if demo { demo_view() } else { real_view() };
    let scale = 2.0f32;
    let margin = (56.0 * scale) as u32;
    let _ = std::fs::create_dir_all(dir);
    for dark in [true, false] {
        let st = UiState { t: 1.2, hover: None, login: true, awake: true, opaque: false, glass: crate::settings::Glass::Smoked };
        let frame = render::render(&view, &st, dark, scale);
        let (fw, fh) = (frame.pixmap.width(), frame.pixmap.height());
        let mut wall = wallpaper(fw + margin * 2, fh + margin * 2, dark);
        let t0 = std::time::Instant::now();
        compose(&frame.pixmap, &mut wall, margin as i32, margin as i32, scale, dark);
        let path = std::path::Path::new(dir).join(if dark { "preview-dark.png" } else { "preview-light.png" });
        wall.save_png(&path).expect("write preview");
        println!("Wrote {} (compose {} ms)", path.display(), t0.elapsed().as_millis());
    }
    // how long a frame takes: the still layer is drawn when something changes, the overlay on every animation frame
    let st = UiState { t: 1.0, hover: None, login: true, awake: true, opaque: false, glass: crate::settings::Glass::Smoked };
    let t0 = std::time::Instant::now();
    let mut base = render::render_base_frame(&view, &st, true, 1.75);
    println!("Still layer at 175%: {} ms", t0.elapsed().as_millis());
    let t0 = std::time::Instant::now();
    for _ in 0..20 {
        let mut f = base.pixmap.clone();
        render::render_overlay(&mut f, &view, &st, true, 1.75);
    }
    println!("Animation frame at 175%: {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0 / 20.0);
    base.hits.clear();
    // the settings window, light and dark, top and bottom of its scroll
    for dark in [true, false] {
        for (name, scroll, explain) in [("", 0.0, false), ("-2", 10_000.0, true)] {
            let st = crate::settings_view::SState {
                scroll,
                hover: None,
                login: true,
                opaque: false,
                dark,
                confirm: crate::settings_view::Confirm::None,
                explain,
                path: "C:\\Users\\you\\AppData\\Roaming\\Peekpot".into(),
                cfg: crate::settings::Settings::default(),
            };
            let f = crate::settings_view::render(&st, scale);
            let (fw, fh) = (f.pixmap.width(), f.pixmap.height());
            let mut wall = wallpaper(fw + margin * 2, fh + margin * 2, dark);
            compose(&f.pixmap, &mut wall, margin as i32, margin as i32, scale, dark);
            let path = std::path::Path::new(dir).join(format!("settings-{}{}.png", if dark { "dark" } else { "light" }, name));
            wall.save_png(&path).expect("write settings preview");
            println!("Wrote {} (content {} px)", path.display(), f.content_h);
        }
    }
    let icon = std::path::Path::new(dir).join("icon.png");
    crate::pot::app_icon(256).save_png(&icon).expect("write icon");
    println!("Wrote {}", icon.display());
}
