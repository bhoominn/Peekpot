//! The flyout. Everything is drawn with tiny-skia into one premultiplied-alpha bitmap, so it can sit on a
//! glass (acrylic) window: translucent cards, soft glows, a liquid pot, and text with real alpha.

use crate::gfx::{self, alpha};
use crate::pot::{self, Rgba};
use crate::rule::Bucket;
use crate::settings::Glass;
use crate::store::{duration, spoken_duration, Totals, WeekDay};
use crate::text::{self, Weight};
use tiny_skia::{Pixmap, PixmapMut};

pub const W: i32 = 348;
pub const H: i32 = 514;
const PAD: f32 = 18.0;

#[derive(Clone, Default, Hash)]
pub struct View {
    pub status: String,
    pub paused: bool,
    pub running: bool,
    pub waiting: bool,
    pub bucket: Option<Bucket>,
    pub today: Totals,
    pub week: Vec<WeekDay>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Login,
    Awake,
    Settings,
    Quit,
}

#[derive(Clone, Default)]
pub struct UiState {
    /// Seconds since the flyout opened, for the waves, steam and pulse. Negative draws a still picture.
    pub t: f32,
    pub hover: Option<Action>,
    pub login: bool,
    pub awake: bool,
    /// No glass behind the window: paint a solid background.
    pub opaque: bool,
    pub glass: Glass,
}

pub struct Frame {
    pub pixmap: Pixmap,
    /// Clickable areas in logical pixels: x, y, w, h.
    pub hits: Vec<([f32; 4], Action)>,
}

impl View {
    /// The last 7 days added up, counting only days since the app was installed.
    fn pot_totals(&self) -> Totals {
        let mut sum = Totals::default();
        for d in self.week.iter().filter(|d| d.tracked) {
            sum.merge(&d.totals);
        }
        sum
    }

    fn pot_title(&self) -> String {
        match self.week.iter().find(|d| d.tracked) {
            Some(first) if !self.week[0].tracked => if first.is_today { "Today".into() } else { format!("Since {}", first.label) },
            _ => "Last 7 days".into(),
        }
    }

    fn pill(&self) -> (&'static str, Bucket) {
        if self.paused {
            ("Paused", Bucket::Away)
        } else if self.waiting {
            ("Waiting on you", Bucket::Waiting)
        } else if self.running {
            ("Running", self.bucket.filter(|b| *b != Bucket::Away && *b != Bucket::Solo).unwrap_or(Bucket::Watching))
        } else {
            ("Idle", Bucket::Away)
        }
    }

    /// Screen readers and the tray tooltip read the same summary.
    #[allow(dead_code)]
    pub fn spoken(&self) -> String {
        let split: Vec<String> = Bucket::ALL.iter().map(|b| format!("{} {}", b.title(), spoken_duration(self.today.get(*b)))).collect();
        let sum = self.pot_totals();
        format!(
            "{}. Today: {}. Agents ran {}. {}: watching {}, {} percent of your time at the PC. Agents ran {}.",
            self.status,
            split.join(", "),
            spoken_duration(self.today.agents()),
            self.pot_title(),
            spoken_duration(sum.get(Bucket::Watching)),
            sum.share(Bucket::Watching),
            spoken_duration(sum.agents())
        )
    }
}

pub struct Theme {
    pub text: Rgba,
    pub secondary: Rgba,
    pub tertiary: Rgba,
    pub card: Rgba,
    pub card_edge: Rgba,
    pub track: Rgba,
    pub tint: Rgba,
    pub base: Rgba,
    pub hero: (Rgba, Rgba),
}

pub fn theme(dark: bool) -> Theme {
    if dark {
        Theme {
            text: (255, 255, 255, 245),
            secondary: (255, 255, 255, 165),
            tertiary: (255, 255, 255, 98),
            card: (255, 255, 255, 15),
            card_edge: (255, 255, 255, 34),
            track: (255, 255, 255, 24),
            tint: (16, 16, 26, 150),
            base: (26, 26, 36, 255),
            hero: ((255, 205, 90, 255), (255, 134, 8, 255)),
        }
    } else {
        Theme {
            text: (22, 22, 32, 255),
            secondary: (22, 22, 32, 150),
            tertiary: (22, 22, 32, 100),
            card: (255, 255, 255, 150),
            card_edge: (255, 255, 255, 230),
            track: (20, 20, 40, 22),
            tint: (250, 250, 254, 168),
            base: (243, 243, 249, 255),
            hero: ((255, 168, 30, 255), (226, 100, 0, 255)),
        }
    }
}

/// The theme for a window: on real glass the system acrylic already blurs and tints the desktop behind it, so we
/// add little of our own. Smoked adds a dark smoke (dark mode) or a milky frost (light mode); Clear adds almost nothing.
pub fn theme_for(dark: bool, opaque: bool, glass: Glass) -> Theme {
    let mut th = theme(dark);
    if !opaque {
        let smoked = glass == Glass::Smoked;
        th.tint = match (dark, smoked) {
            (true, true) => (6, 8, 16, 120),
            (true, false) => (6, 8, 16, 30),
            (false, true) => (255, 255, 255, 90),
            (false, false) => (255, 255, 255, 14),
        };
        th.card = if dark { (255, 255, 255, 14) } else { (255, 255, 255, 80) };
        th.card_edge = if dark { (255, 255, 255, 34) } else { (255, 255, 255, 190) };
    }
    th
}

pub fn bucket_color(b: Bucket, dark: bool) -> Rgba {
    match (b, dark) {
        (Bucket::Watching, true) => (255, 159, 10, 255),
        (Bucket::Watching, false) => (255, 140, 0, 255),
        (Bucket::Waiting, true) => (191, 90, 242, 255),
        (Bucket::Waiting, false) => (160, 70, 220, 255),
        (Bucket::Alongside, true) => (10, 132, 255, 255),
        (Bucket::Alongside, false) => (0, 114, 245, 255),
        (Bucket::Solo, true) => (48, 209, 88, 255),
        (Bucket::Solo, false) => (36, 180, 70, 255),
        (Bucket::Away, true) => (150, 150, 165, 255),
        (Bucket::Away, false) => (140, 140, 155, 255),
    }
}

/// Scales a colour's own alpha (unlike `alpha`, which sets it).
pub fn fade(c: Rgba, f: f32) -> Rgba {
    (c.0, c.1, c.2, ((c.3 as f32) * f).clamp(0.0, 255.0).round() as u8)
}

pub fn lighten(c: Rgba, f: f32) -> Rgba {
    let m = |x: u8| (x as f32 + (255.0 - x as f32) * f).round() as u8;
    (m(c.0), m(c.1), m(c.2), c.3)
}

/// "1h 12m" as pieces: [("1","h"),("12","m")].
fn duration_parts(secs: f64) -> Vec<(String, &'static str)> {
    let m = (secs / 60.0) as i64;
    if m < 60 {
        return vec![(m.to_string(), "m")];
    }
    let mut v = vec![((m / 60).to_string(), "h")];
    if m % 60 != 0 {
        v.push(((m % 60).to_string(), "m"));
    }
    v
}

/// Big digits with small units after them, sharing a baseline. Returns the width.
#[allow(clippy::too_many_arguments)]
fn draw_duration(pm: &mut PixmapMut, secs: f64, x: f32, base: f32, big: f32, small: f32, big_fill: &dyn Fn(f32, f32) -> Rgba, small_fill: Rgba) -> f32 {
    let mut cx = x;
    for (num, unit) in duration_parts(secs) {
        cx += text::draw(pm, Weight::Light, big, &num, cx, base, -0.5, big_fill);
        cx += 1.5 + text::draw(pm, Weight::Regular, small, unit, cx + 1.0, base, 0.0, &text::solid(small_fill));
        cx += 7.0 * big / 56.0;
    }
    cx - x
}

fn text_right(pm: &mut PixmapMut, w: Weight, size: f32, s: &str, right: f32, base: f32, color: Rgba) {
    let width = text::measure(w, size, s, 0.0);
    text::draw(pm, w, size, s, right - width, base, 0.0, &text::solid(color));
}

/// The still part of the flyout at `scale` (1.0 = 96 dpi). It only changes when the numbers or the hover do,
/// so the window caches it and redraws just `render_overlay` on each animation frame.
pub fn render_base_frame(view: &View, st: &UiState, dark: bool, scale: f32) -> Frame {
    let s = scale;
    let (pw, ph) = ((W as f32 * s).round() as u32, (H as f32 * s).round() as u32);
    let mut pixmap = Pixmap::new(pw, ph).unwrap();
    let mut hits: Vec<([f32; 4], Action)> = Vec::new();
    let th = theme_for(dark, st.opaque, st.glass);
    {
        let mut pm = pixmap.as_mut();
        let pm = &mut pm;
        let win = gfx::rrect(0.0, 0.0, pw as f32, ph as f32, 8.0 * s);
        let wmask = gfx::mask_for(pw, ph, &win);

        // ---- the pane: a tint over the glass, with soft colour in two corners
        gfx::fill(pm, &win, &gfx::solid(if st.opaque { th.base } else { th.tint }));
        if st.opaque {
            let glow_a = if dark { 70 } else { 58 };
            gfx::glow(pm, 40.0 * s, 70.0 * s, 250.0 * s, (255, 150, 30, glow_a), Some(&wmask));
            gfx::glow(pm, (W as f32 - 20.0) * s, (H as f32 - 90.0) * s, 260.0 * s, (150, 90, 255, glow_a * 3 / 4), Some(&wmask));
        } else {
            // just a faint warm light behind the big number
            gfx::glow(pm, 70.0 * s, 100.0 * s, 170.0 * s, (255, 150, 30, if dark { 26 } else { 20 }), Some(&wmask));
        }
        gfx::stroke(pm, &gfx::rrect(0.5 * s, 0.5 * s, pw as f32 - s, ph as f32 - s, 8.0 * s), &gfx::shaded(gfx::vgrad(0.0, alpha((255, 255, 255, 255), if dark { 0.20 } else { 0.9 }), ph as f32, alpha((255, 255, 255, 255), if dark { 0.05 } else { 0.35 }))), s.max(1.0));

        // ---- header: mark, wordmark, status pill
        let mark = (28.0 * s).round() as u32;
        pm.draw_pixmap((PAD * s) as i32, (11.0 * s) as i32, pot::app_icon(mark).as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
        text::draw(pm, Weight::Semibold, 14.5 * s, "Peekpot", (PAD + 36.0) * s, 31.5 * s, 0.1 * s, &text::solid(th.text));
        let (pill, pb) = view.pill();
        let pc = bucket_color(pb, dark);
        let pill_w = text::measure(Weight::Semibold, 11.5 * s, pill, 0.0) + 32.0 * s;
        let px = (W as f32 - PAD) * s - pill_w;
        gfx::fill(pm, &gfx::rrect(px, 14.0 * s, pill_w, 24.0 * s, 12.0 * s), &gfx::solid(alpha(pc, 0.17)));
        gfx::stroke(pm, &gfx::rrect(px + 0.5, 14.5 * s, pill_w - 1.0, 23.0 * s, 11.5 * s), &gfx::solid(alpha(pc, 0.28)), s.max(1.0));
        gfx::fill(pm, &gfx::circle(px + 14.0 * s, 26.0 * s, 3.4 * s), &gfx::solid(pc));
        gear_button(pm, &th, px / s - 10.0 - 15.0, 26.0, st.hover == Some(Action::Settings), s, &mut hits);
        text::draw(pm, Weight::Semibold, 11.5 * s, pill, px + 24.0 * s, 30.2 * s, 0.0, &text::solid(if dark { lighten(pc, 0.25) } else { pc }));

        // ---- hero: today's watching time
        text::draw(pm, Weight::Semibold, 10.5 * s, "WATCHING AGENTS TODAY", PAD * s, 62.0 * s, 1.3 * s, &text::solid(th.tertiary));
        let base = 118.0 * s;
        let (h0, h1) = th.hero;
        let top = base - 40.0 * s;
        let grad = move |_x: f32, y: f32| {
            let f = ((y - top) / (40.0 * s)).clamp(0.0, 1.0);
            let l = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * f).round() as u8;
            (l(h0.0, h1.0), l(h0.1, h1.1), l(h0.2, h1.2), 255)
        };
        let today = &view.today;
        let hero_w = draw_duration(pm, today.get(Bucket::Watching), PAD * s - 2.0 * s, base, 58.0 * s, 24.0 * s, &grad, alpha(th.secondary, 0.9));
        // a faint glow under the number
        gfx::glow(pm, PAD * s + hero_w * 0.45, base - 18.0 * s, 70.0 * s, alpha(h1, if dark { 0.10 } else { 0.07 }), None);

        // status line
        let dot = view.bucket.map(|b| bucket_color(if b == Bucket::Solo { Bucket::Away } else { b }, dark)).unwrap_or(th.tertiary);
        let dot = if view.running || view.waiting { dot } else { alpha(th.tertiary, 0.9) };
        gfx::fill(pm, &gfx::circle((PAD + 4.0) * s, 141.0 * s, 3.2 * s), &gfx::solid(dot));
        text::draw(pm, Weight::Regular, 13.0 * s, &view.status, (PAD + 15.0) * s, 145.5 * s, 0.0, &text::solid(th.secondary));
        text::draw(
            pm,
            Weight::Regular,
            12.0 * s,
            &format!("Agents ran {} · at your PC {}", duration(today.agents()), duration(today.at_pc())),
            PAD * s,
            165.0 * s,
            0.0,
            &text::solid(th.tertiary),
        );

        // ---- the day, as one bar
        let (bx, by, bw, bh) = (PAD * s, 178.0 * s, (W as f32 - PAD * 2.0) * s, 10.0 * s);
        gfx::fill(pm, &gfx::rrect(bx, by, bw, bh, bh / 2.0), &gfx::solid(th.track));
        let at_pc = today.at_pc();
        if at_pc > 0.0 {
            let order = [Bucket::Watching, Bucket::Waiting, Bucket::Alongside, Bucket::Solo];
            let segs: Vec<(Bucket, f32)> = order.iter().filter(|b| today.get(**b) >= 30.0).map(|b| (*b, (today.get(*b) / at_pc) as f32)).collect();
            let gap = 2.0 * s;
            let avail = bw - gap * segs.len().saturating_sub(1) as f32;
            let min_w = 8.0 * s;
            let mut widths: Vec<f32> = segs.iter().map(|(_, f)| (f * avail).max(min_w)).collect();
            let sum: f32 = widths.iter().sum();
            if sum > avail {
                let k = avail / sum;
                for w in widths.iter_mut() {
                    *w *= k;
                }
            }
            let mut x = bx;
            for ((b, _), w) in segs.iter().zip(&widths) {
                let c = bucket_color(*b, dark);
                if *b == Bucket::Watching {
                    gfx::glow(pm, x + w / 2.0, by + bh / 2.0, (w / 2.0 + 14.0 * s).max(18.0 * s), alpha(c, 0.30), None);
                }
                gfx::fill(pm, &gfx::rrect(x, by, *w, bh, bh / 2.0), &gfx::shaded(gfx::vgrad(by, lighten(c, 0.30), by + bh, c)));
                x += w + gap;
            }
        }

        // ---- today, bucket by bucket
        let (cx, cy, cw, chh) = (PAD, 202.0, W as f32 - PAD * 2.0, 134.0);
        card(pm, &th, cx * s, cy * s, cw * s, chh * s, 14.0 * s);
        for (i, b) in Bucket::ALL.iter().enumerate() {
            let row_y = cy + 8.0 + i as f32 * 23.6;
            let mid = (row_y + 11.8) * s;
            let c = bucket_color(*b, dark);
            if *b == Bucket::Watching {
                gfx::fill(pm, &gfx::rrect((cx + 6.0) * s, row_y * s, (cw - 12.0) * s, 23.6 * s, 8.0 * s), &gfx::solid(alpha(c, if dark { 0.11 } else { 0.10 })));
            }
            gfx::fill(pm, &gfx::circle((cx + 18.0) * s, mid, 4.0 * s), &gfx::shaded(gfx::vgrad(mid - 4.0 * s, lighten(c, 0.3), mid + 4.0 * s, c)));
            let ink = if *b == Bucket::Away { th.secondary } else { th.text };
            text::draw(pm, Weight::Regular, 13.0 * s, b.title(), (cx + 32.0) * s, mid + 4.6 * s, 0.0, &text::solid(ink));
            text_right(pm, Weight::Regular, 13.0 * s, &duration(today.get(*b)), (cx + cw - 52.0) * s, mid + 4.6 * s, ink);
            if *b != Bucket::Away {
                text_right(pm, Weight::Regular, 12.0 * s, &format!("{}%", today.share(*b)), (cx + cw - 14.0) * s, mid + 4.4 * s, th.tertiary);
            }
        }

        // ---- the last seven days: the pot and a bar per day
        let (wx, wy, ww, wh) = (PAD, 348.0, W as f32 - PAD * 2.0, 120.0);
        card(pm, &th, wx * s, wy * s, ww * s, wh * s, 14.0 * s);
        let sum = view.pot_totals();
        let pot_size = 78.0 * s;
        let (potx, poty) = ((wx + 10.0) * s, (wy + 22.0) * s);
        gfx::glow(pm, potx + pot_size / 2.0, poty + pot_size * 0.6, pot_size * 0.9, alpha(bucket_color(Bucket::Watching, dark), if dark { 0.16 } else { 0.12 }), None);
        let tx = (wx + 10.0 + 78.0 + 12.0) * s;
        text::draw(pm, Weight::Semibold, 10.5 * s, &view.pot_title().to_uppercase(), tx, (wy + 20.0) * s, 1.2 * s, &text::solid(th.tertiary));
        let sw = draw_duration(pm, sum.get(Bucket::Watching), tx - s, (wy + 48.0) * s, 28.0 * s, 14.0 * s, &text::solid(th.text), alpha(th.secondary, 0.9));
        text::draw(pm, Weight::Regular, 11.5 * s, &format!("· {}% of PC time", sum.share(Bucket::Watching)), tx + sw + 8.0 * s, (wy + 48.0) * s, 0.0, &text::solid(th.tertiary));
        week_bars(pm, view, &th, dark, tx, (wy + 62.0) * s, (wx + ww - 14.0) * s - tx, 30.0 * s, s);

        // ---- footer: two switches and quit
        let fy = 490.0;
        switch(pm, &th, dark, PAD, fy, "Open at login", st.login, st.hover == Some(Action::Login), s, &mut hits, Action::Login);
        switch(pm, &th, dark, PAD + 138.0, fy, "Keep awake", st.awake, st.hover == Some(Action::Awake), s, &mut hits, Action::Awake);
        quit_button(pm, &th, W as f32 - PAD - 14.0, fy, st.hover == Some(Action::Quit), s, &mut hits);
    }
    Frame { pixmap, hits }
}

/// A translucent card with a lit top edge.
fn card(pm: &mut PixmapMut, th: &Theme, x: f32, y: f32, w: f32, h: f32, r: f32) {
    gfx::fill(pm, &gfx::rrect(x, y, w, h, r), &gfx::shaded(gfx::vgrad(y, alpha(th.card, th.card.3 as f32 / 255.0 * 1.5), y + h, th.card)));
    let edge = gfx::shaded(gfx::vgrad(y, th.card_edge, y + h, alpha(th.card_edge, th.card_edge.3 as f32 / 255.0 * 0.25)));
    gfx::stroke(pm, &gfx::rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, r), &edge, 1.0);
}

/// Seven stacked bars, one per day, with the day's first letters under them.
#[allow(clippy::too_many_arguments)]
fn week_bars(pm: &mut PixmapMut, view: &View, th: &Theme, dark: bool, x: f32, y: f32, w: f32, h: f32, s: f32) {
    let n = view.week.len().max(1) as f32;
    let gap = 7.0 * s;
    let bw = ((w - gap * (n - 1.0)) / n).clamp(6.0 * s, 24.0 * s);
    let max = view.week.iter().map(|d| d.totals.at_pc()).fold(0.0f64, f64::max).max(1.0);
    let used = bw * n + gap * (n - 1.0);
    let x0 = x + (w - used).max(0.0);
    for (i, d) in view.week.iter().enumerate() {
        let bx = x0 + i as f32 * (bw + gap);
        let r = bw / 2.0;
        let track = gfx::rrect(bx, y, bw, h, r.min(5.0 * s));
        gfx::fill(pm, &track, &gfx::solid(fade(th.track, if d.tracked { 0.7 } else { 0.35 })));
        let at = d.totals.at_pc();
        if d.tracked && at > 0.0 {
            let bar_h = ((at / max) as f32 * h).max(4.0 * s);
            let top = y + h - bar_h;
            let mask = gfx::mask_for(pm.width(), pm.height(), &gfx::rrect(bx, top, bw, bar_h, r.min(5.0 * s)));
            let mut yy = y + h;
            for b in [Bucket::Solo, Bucket::Alongside, Bucket::Waiting, Bucket::Watching] {
                let part = (d.totals.get(b) / at) as f32 * bar_h;
                if part <= 0.0 {
                    continue;
                }
                let c = bucket_color(b, dark);
                let seg = gfx::rrect(bx, yy - part, bw, part, 0.0);
                gfx::fill_masked(pm, &seg, &gfx::shaded(gfx::vgrad(yy - part, lighten(c, 0.22), yy, c)), &mask);
                yy -= part;
            }
        }
        let label: String = d.label.chars().take(1).collect();
        let lw = text::measure(Weight::Semibold, 10.0 * s, &label, 0.0);
        let col = if d.is_today { th.text } else { th.tertiary };
        text::draw(pm, Weight::Semibold, 10.0 * s, &label, bx + (bw - lw) / 2.0, y + h + 13.0 * s, 0.0, &text::solid(col));
        if d.is_today {
            gfx::fill(pm, &gfx::circle(bx + bw / 2.0, y + h + 19.0 * s, 1.5 * s), &gfx::solid(bucket_color(Bucket::Watching, dark)));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn switch(pm: &mut PixmapMut, th: &Theme, dark: bool, x: f32, cy: f32, label: &str, on: bool, hover: bool, s: f32, hits: &mut Vec<([f32; 4], Action)>, action: Action) {
    let (tw, tk) = (34.0 * s, 20.0 * s);
    let (px, py) = (x * s, (cy - 10.0) * s);
    let accent = bucket_color(Bucket::Watching, dark);
    let track = gfx::rrect(px, py, tw, tk, tk / 2.0);
    if on {
        gfx::fill(pm, &track, &gfx::shaded(gfx::hgrad(px, lighten(accent, 0.2), px + tw, accent)));
        gfx::glow(pm, px + tw / 2.0, py + tk / 2.0, 24.0 * s, alpha(accent, if hover { 0.28 } else { 0.16 }), None);
    } else {
        gfx::fill(pm, &track, &gfx::solid(fade(th.track, if hover { 1.8 } else { 1.2 })));
        gfx::stroke(pm, &gfx::rrect(px + 0.5, py + 0.5, tw - 1.0, tk - 1.0, tk / 2.0), &gfx::solid(alpha(th.secondary, 0.25)), s.max(1.0));
    }
    let kx = if on { px + tw - 10.0 * s } else { px + 10.0 * s };
    gfx::fill(pm, &gfx::circle(kx, py + tk / 2.0 + 0.8 * s, 7.6 * s), &gfx::solid((0, 0, 0, 40)));
    gfx::fill(pm, &gfx::circle(kx, py + tk / 2.0, 7.4 * s), &gfx::solid(if on || dark { (255, 255, 255, 255) } else { (252, 252, 255, 255) }));
    let ink = if hover { th.text } else { alpha(th.text, 0.82) };
    let lw = text::draw(pm, Weight::Regular, 12.5 * s, label, px + tw + 9.0 * s, (cy + 4.4) * s, 0.0, &text::solid(ink));
    hits.push(([x - 4.0, cy - 15.0, 34.0 + 9.0 + lw / s + 8.0, 30.0], action));
}

/// A round gear button for the header: eight teeth around a ring, like the Windows settings glyph.
fn gear_button(pm: &mut PixmapMut, th: &Theme, cx: f32, cy: f32, hover: bool, s: f32, hits: &mut Vec<([f32; 4], Action)>) {
    let (px, py) = (cx * s, cy * s);
    gfx::fill(pm, &gfx::circle(px, py, 14.0 * s), &gfx::solid(if hover { fade(th.track, 1.9) } else { fade(th.track, 1.1) }));
    let ink = if hover { th.text } else { th.secondary };
    let (r_out, r_in) = (7.4 * s, 5.5 * s);
    let mut b = tiny_skia::PathBuilder::new();
    let steps = 16; // 8 teeth: out, out, in, in
    for i in 0..steps * 2 {
        let a = std::f32::consts::TAU * i as f32 / (steps * 2) as f32 - std::f32::consts::FRAC_PI_2;
        let r = if (i / 2) % 2 == 0 { r_out } else { r_in };
        let (x, y) = (px + r * a.cos(), py + r * a.sin());
        if i == 0 { b.move_to(x, y) } else { b.line_to(x, y) }
    }
    b.close();
    // the hub
    let hub = 2.5 * s;
    let mut k = 0;
    while k < 24 {
        let a = std::f32::consts::TAU * k as f32 / 24.0;
        let (x, y) = (px + hub * a.cos(), py + hub * a.sin());
        if k == 0 { b.move_to(x, y) } else { b.line_to(x, y) }
        k += 1;
    }
    b.close();
    let stroke = tiny_skia::Stroke { width: 1.5 * s, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
    pm.stroke_path(&b.finish().unwrap(), &gfx::solid(ink), &stroke, tiny_skia::Transform::identity(), None);
    hits.push(([cx - 15.0, cy - 15.0, 30.0, 30.0], Action::Settings));
}

fn quit_button(pm: &mut PixmapMut, th: &Theme, cx: f32, cy: f32, hover: bool, s: f32, hits: &mut Vec<([f32; 4], Action)>) {
    let (px, py) = (cx * s, cy * s);
    if hover {
        gfx::fill(pm, &gfx::circle(px, py, 15.0 * s), &gfx::solid(alpha((255, 80, 80, 255), 0.22)));
    } else {
        gfx::fill(pm, &gfx::circle(px, py, 15.0 * s), &gfx::solid(fade(th.track, 1.1)));
    }
    let ink = if hover { (255, 110, 110, 255) } else { th.secondary };
    let r = 6.2 * s;
    let mut b = tiny_skia::PathBuilder::new();
    let (a0, a1) = (-60.0f32.to_radians(), 240.0f32.to_radians());
    for i in 0..=36 {
        let a = a0 + (a1 - a0) * i as f32 / 36.0;
        let (x, y) = (px + r * a.cos(), py + 0.6 * s + r * a.sin());
        if i == 0 { b.move_to(x, y) } else { b.line_to(x, y) }
    }
    b.move_to(px, py - 7.2 * s);
    b.line_to(px, py - 1.0 * s);
    let stroke = tiny_skia::Stroke { width: 1.7 * s, line_cap: tiny_skia::LineCap::Round, ..Default::default() };
    pm.stroke_path(&b.finish().unwrap(), &gfx::solid(ink), &stroke, tiny_skia::Transform::identity(), None);
    hits.push(([cx - 16.0, cy - 16.0, 32.0, 32.0], Action::Quit));
}

/// The moving parts, drawn over `render_base`: the liquid pot, its steam, and the pulsing dots.
pub fn render_overlay(pixmap: &mut Pixmap, view: &View, st: &UiState, dark: bool, scale: f32) {
    let s = scale;
    let t = st.t;
    let live = t >= 0.0;
    let th = theme(dark);
    let mut pm = pixmap.as_mut();
    let pm = &mut pm;

    if live && view.running {
        let pulse = 0.55 + 0.45 * (t * 3.2).sin();
        // pill dot
        let (pill, pb) = view.pill();
        let pc = bucket_color(pb, dark);
        let pill_w = text::measure(Weight::Semibold, 11.5 * s, pill, 0.0) + 32.0 * s;
        let px = (W as f32 - PAD) * s - pill_w;
        gfx::glow(pm, px + 14.0 * s, 26.0 * s, 10.0 * s, alpha(pc, 0.6 * pulse), None);
        gfx::fill(pm, &gfx::circle(px + 14.0 * s, 26.0 * s, 3.4 * s), &gfx::solid(pc));
        // status dot
        let dot = view.bucket.map(|b| bucket_color(if b == Bucket::Solo { Bucket::Away } else { b }, dark)).unwrap_or(th.tertiary);
        gfx::glow(pm, (PAD + 4.0) * s, 141.0 * s, 9.0 * s, alpha(dot, 0.55 * pulse), None);
        gfx::fill(pm, &gfx::circle((PAD + 4.0) * s, 141.0 * s, 3.2 * s), &gfx::solid(dot));
    }

    // the pot in the week card
    let (wx, wy) = (PAD, 348.0);
    let sum = view.pot_totals();
    let layers: Vec<(Rgba, f64)> = if sum.at_pc() > 0.0 {
        [Bucket::Solo, Bucket::Alongside, Bucket::Waiting, Bucket::Watching].iter().map(|b| (bucket_color(*b, dark), sum.get(*b))).collect()
    } else {
        vec![]
    };
    let size = 78.0 * s;
    let glass = if dark { (255, 255, 255, 26) } else { (255, 255, 255, 120) };
    pot::draw_glass(pm, (wx + 10.0) * s, (wy + 22.0) * s, size, &layers, if live { t } else { -1.0 }, view.running, if dark { (235, 235, 245, 255) } else { (70, 70, 90, 255) }, glass, (255, 170, 40, 255));
}

/// Everything, for previews and screenshots.
pub fn render(view: &View, st: &UiState, dark: bool, scale: f32) -> Frame {
    let mut f = render_base_frame(view, st, dark, scale);
    render_overlay(&mut f.pixmap, view, st, dark, scale);
    f
}
