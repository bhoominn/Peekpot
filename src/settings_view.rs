//! The Settings window, drawn with tiny-skia onto a glass pane. Rows are "title, one line of explanation, control":
//! switches, segmented choices, icon buttons and pill buttons. The scrolling body is drawn on a tall layer and
//! blitted under a fixed header (back button, title) and footer (feedback, version, reset).

use crate::gfx::{self, alpha};
use crate::pot::Rgba;
use crate::render::{bucket_color, fade, lighten, theme_for, Theme};
use crate::rule::Bucket;
use crate::settings::{Glass, Settings, Size, Theme as ThemeSetting};
use crate::text::{self, Weight};
use tiny_skia::{Pixmap, PixmapMut, PixmapPaint, Transform};

pub const SW: i32 = 400;
pub const SH: i32 = 640;
pub const HEADER: f32 = 66.0;
pub const FOOTER: f32 = 50.0;
const PAD: f32 = 22.0;
const BODY_MAX: f32 = 2100.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SAction {
    Back,
    Theme(ThemeSetting),
    Glass(Glass),
    Size(Size),
    Claude,
    Codex,
    Away(u32),
    DayStart(u32),
    Login,
    Awake,
    Tooltip,
    OpenFolder,
    ChangeFolder,
    Export,
    ClearAsk,
    ClearYes,
    ClearNo,
    Explain,
    Star,
    Feedback,
    ResetAsk,
    ResetYes,
    ResetNo,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Confirm {
    None,
    Clear,
    Reset,
}

pub struct SState {
    pub scroll: f32,
    pub hover: Option<SAction>,
    pub login: bool,
    pub opaque: bool,
    pub dark: bool,
    pub confirm: Confirm,
    pub explain: bool,
    pub path: String,
    pub cfg: Settings,
}

pub struct SFrame {
    pub pixmap: Pixmap,
    /// Clickable areas in logical window pixels: x, y, w, h.
    pub hits: Vec<([f32; 4], SAction)>,
    pub content_h: f32,
    pub max_scroll: f32,
}

#[derive(Clone, Copy)]
enum Icon {
    Back,
    Folder,
    Pencil,
    Trash,
    Star,
}

enum Ctrl {
    Switch(bool, SAction),
    /// Options as (label, action, selected). Three or more go under the description at full width.
    Seg(Vec<(String, SAction, bool)>),
    Icons(Vec<(Icon, SAction, bool)>),
    Pill(String, SAction),
}

struct Ctx<'a, 'b> {
    pm: &'a mut PixmapMut<'b>,
    th: &'a Theme,
    dark: bool,
    s: f32,
    hits: Vec<([f32; 4], SAction)>,
    hover: Option<SAction>,
    accent: Rgba,
}

fn wrap(w: Weight, size: f32, text_: &str, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text_.split_whitespace() {
        let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if cur.is_empty() || text::measure(w, size, &next, 0.0) <= max {
            cur = next;
        } else {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

fn middle_ellipsis(w: Weight, size: f32, t: &str, max: f32) -> String {
    if text::measure(w, size, t, 0.0) <= max {
        return t.to_string();
    }
    let chars: Vec<char> = t.chars().collect();
    let (mut keep_l, mut keep_r) = (chars.len() / 2, chars.len() / 2);
    while keep_l + keep_r > 4 {
        let cand: String = chars[..keep_l].iter().collect::<String>() + "…" + &chars[chars.len() - keep_r..].iter().collect::<String>();
        if text::measure(w, size, &cand, 0.0) <= max {
            return cand;
        }
        if keep_l >= keep_r { keep_l -= 1 } else { keep_r -= 1 }
    }
    t.to_string()
}

impl Ctx<'_, '_> {
    fn txt(&mut self, w: Weight, size: f32, t: &str, x: f32, base: f32, color: Rgba) -> f32 {
        text::draw(self.pm, w, size * self.s, t, x * self.s, base * self.s, 0.0, &text::solid(color)) / self.s
    }

    fn width(&self, w: Weight, size: f32, t: &str) -> f32 {
        text::measure(w, size * self.s, t, 0.0) / self.s
    }

    fn is_hover(&self, a: SAction) -> bool {
        self.hover == Some(a)
    }

    fn rr(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba) {
        let s = self.s;
        gfx::fill(self.pm, &gfx::rrect(x * s, y * s, w * s, h * s, r * s), &gfx::solid(c));
    }

    fn rr_edge(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba) {
        let s = self.s;
        gfx::stroke(self.pm, &gfx::rrect((x + 0.5) * s, (y + 0.5) * s, (w - 1.0) * s, (h - 1.0) * s, r * s), &gfx::solid(c), s.max(1.0));
    }

    fn hairline(&mut self, y: f32) {
        let c = alpha(self.th.text, 0.08);
        self.rr(PAD, y, SW as f32 - 2.0 * PAD, 1.0, 0.0, c);
    }

    fn hit(&mut self, x: f32, y: f32, w: f32, h: f32, a: SAction) {
        self.hits.push(([x, y, w, h], a));
    }

    fn icon(&mut self, icon: Icon, cx: f32, cy: f32, color: Rgba) {
        use tiny_skia::{LineCap, LineJoin, PathBuilder, Stroke};
        let s = self.s;
        let (cx, cy) = (cx * s, cy * s);
        let mut b = PathBuilder::new();
        let u = s; // one logical pixel
        let mut filled = false;
        match icon {
            Icon::Back => {
                b.move_to(cx + 3.0 * u, cy - 7.0 * u);
                b.line_to(cx - 4.0 * u, cy);
                b.line_to(cx + 3.0 * u, cy + 7.0 * u);
            }
            Icon::Folder => {
                b.move_to(cx - 8.0 * u, cy - 4.0 * u);
                b.line_to(cx - 8.0 * u, cy + 6.0 * u);
                b.line_to(cx + 8.0 * u, cy + 6.0 * u);
                b.line_to(cx + 8.0 * u, cy - 4.0 * u);
                b.line_to(cx + 1.0 * u, cy - 4.0 * u);
                b.line_to(cx - 1.0 * u, cy - 7.0 * u);
                b.line_to(cx - 8.0 * u, cy - 7.0 * u);
                b.close();
            }
            Icon::Pencil => {
                b.move_to(cx - 7.0 * u, cy + 7.0 * u);
                b.line_to(cx - 6.0 * u, cy + 3.0 * u);
                b.line_to(cx + 3.0 * u, cy - 6.0 * u);
                b.line_to(cx + 6.0 * u, cy - 3.0 * u);
                b.line_to(cx - 3.0 * u, cy + 6.0 * u);
                b.close();
                b.move_to(cx + 1.0 * u, cy - 4.0 * u);
                b.line_to(cx + 4.0 * u, cy - 1.0 * u);
            }
            Icon::Trash => {
                b.move_to(cx - 7.0 * u, cy - 5.0 * u);
                b.line_to(cx + 7.0 * u, cy - 5.0 * u);
                b.move_to(cx - 2.5 * u, cy - 5.0 * u);
                b.line_to(cx - 2.5 * u, cy - 7.5 * u);
                b.line_to(cx + 2.5 * u, cy - 7.5 * u);
                b.line_to(cx + 2.5 * u, cy - 5.0 * u);
                b.move_to(cx - 5.5 * u, cy - 5.0 * u);
                b.line_to(cx - 4.7 * u, cy + 7.0 * u);
                b.line_to(cx + 4.7 * u, cy + 7.0 * u);
                b.line_to(cx + 5.5 * u, cy - 5.0 * u);
                b.move_to(cx - 1.8 * u, cy - 2.0 * u);
                b.line_to(cx - 1.8 * u, cy + 4.0 * u);
                b.move_to(cx + 1.8 * u, cy - 2.0 * u);
                b.line_to(cx + 1.8 * u, cy + 4.0 * u);
            }
            Icon::Star => {
                filled = true;
                for i in 0..10 {
                    let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                    let r = if i % 2 == 0 { 7.5 * u } else { 3.1 * u };
                    let (x, y) = (cx + r * a.cos(), cy + r * a.sin() + 0.6 * u);
                    if i == 0 { b.move_to(x, y) } else { b.line_to(x, y) }
                }
                b.close();
            }
        }
        if let Some(path) = b.finish() {
            if filled {
                self.pm.fill_path(&path, &gfx::solid(color), tiny_skia::FillRule::Winding, Transform::identity(), None);
            } else {
                let stroke = Stroke { width: 1.6 * s, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
                self.pm.stroke_path(&path, &gfx::solid(color), &stroke, Transform::identity(), None);
            }
        }
    }

    fn section(&mut self, y: f32, name: &str) -> f32 {
        let c = self.th.tertiary;
        text::draw(self.pm, Weight::Semibold, 11.0 * self.s, name, PAD * self.s, (y + 30.0) * self.s, 1.4 * self.s, &text::solid(c));
        y + 38.0
    }

    fn switch(&mut self, x: f32, cy: f32, on: bool, a: SAction) {
        let (w, h) = (40.0, 22.0);
        let hover = self.is_hover(a);
        let y = cy - h / 2.0;
        let s = self.s;
        let track = gfx::rrect(x * s, y * s, w * s, h * s, h * s / 2.0);
        if on {
            let acc = self.accent;
            gfx::fill(self.pm, &track, &gfx::shaded(gfx::hgrad(x * s, lighten(acc, 0.2), (x + w) * s, acc)));
        } else {
            gfx::fill(self.pm, &track, &gfx::solid(fade(self.th.track, if hover { 1.9 } else { 1.4 })));
            self.rr_edge(x, y, w, h, h / 2.0, alpha(self.th.secondary, 0.3));
        }
        let kx = if on { x + w - 11.0 } else { x + 11.0 };
        gfx::fill(self.pm, &gfx::circle(kx * s, (cy + 0.8) * s, 8.2 * s), &gfx::solid((0, 0, 0, 40)));
        gfx::fill(self.pm, &gfx::circle(kx * s, cy * s, 8.0 * s), &gfx::solid(if on || self.dark { (255, 255, 255, 255) } else { (252, 252, 255, 255) }));
        self.hit(x - 4.0, cy - 16.0, w + 8.0, 32.0, a);
    }

    /// A row of choices in one rounded track. Returns the width used.
    fn segmented(&mut self, x: f32, y: f32, total_w: Option<f32>, opts: &[(String, SAction, bool)]) -> f32 {
        let h = 36.0;
        let widths: Vec<f32> = opts.iter().map(|(l, _, _)| self.width(Weight::Semibold, 13.0, l) + 30.0).collect();
        let natural: f32 = widths.iter().sum::<f32>() + 6.0;
        let w = total_w.unwrap_or(natural);
        let each = (w - 6.0) / opts.len() as f32;
        self.rr(x, y, w, h, 11.0, fade(self.th.track, 1.1));
        for (i, (label, a, selected)) in opts.iter().enumerate() {
            let seg_w = if total_w.is_some() { each } else { widths[i] };
            let sx = x + 3.0 + if total_w.is_some() { each * i as f32 } else { widths[..i].iter().sum::<f32>() };
            let hover = self.is_hover(*a);
            if *selected {
                self.rr(sx, y + 3.0, seg_w, h - 6.0, 8.5, if self.dark { (255, 255, 255, 34) } else { (255, 255, 255, 215) });
                self.rr_edge(sx, y + 3.0, seg_w, h - 6.0, 8.5, if self.dark { (255, 255, 255, 30) } else { (255, 255, 255, 255) });
            } else if hover {
                self.rr(sx, y + 3.0, seg_w, h - 6.0, 8.5, alpha(self.th.text, 0.07));
            }
            let lw = self.width(Weight::Semibold, 13.0, label);
            let ink = if *selected { self.th.text } else if hover { alpha(self.th.text, 0.9) } else { self.th.secondary };
            self.txt(Weight::Semibold, 13.0, label, sx + (seg_w - lw) / 2.0, y + 23.2, ink);
            self.hit(sx, y, seg_w, h, *a);
        }
        w
    }

    fn icon_button(&mut self, x: f32, cy: f32, icon: Icon, a: SAction, danger: bool) {
        let (w, h) = (36.0, 36.0);
        let y = cy - h / 2.0;
        let hover = self.is_hover(a);
        let fill = if hover && danger { alpha((255, 80, 80, 255), 0.2) } else if hover { alpha(self.th.text, 0.1) } else { fade(self.th.card, 1.0) };
        self.rr(x, y, w, h, 11.0, fill);
        self.rr_edge(x, y, w, h, 11.0, if hover && danger { alpha((255, 100, 100, 255), 0.6) } else { self.th.card_edge });
        let ink = if danger && hover { (255, 110, 110, 255) } else if danger { (255, 130, 130, 235) } else { self.th.text };
        self.icon(icon, x + w / 2.0, cy, ink);
        self.hit(x, y, w, h, a);
    }

    fn pill(&mut self, right: f32, cy: f32, label: &str, a: SAction, filled: bool) {
        let w = self.width(Weight::Semibold, 13.0, label) + 28.0;
        let (x, y, h) = (right - w, cy - 17.0, 34.0);
        let hover = self.is_hover(a);
        self.rr(x, y, w, h, 11.0, if filled { alpha(self.accent, if hover { 0.9 } else { 0.78 }) } else if hover { alpha(self.th.text, 0.1) } else { self.th.card });
        self.rr_edge(x, y, w, h, 11.0, if filled { alpha(self.accent, 0.0) } else { self.th.card_edge });
        let ink = if filled { (20, 14, 4, 255) } else { self.th.text };
        self.txt(Weight::Semibold, 13.0, label, x + 14.0, y + 22.0, ink);
        self.hit(x, y, w, h, a);
    }

    fn button(&mut self, x: f32, y: f32, w: f32, label: &str, a: SAction, danger: bool, filled: bool) {
        let h = 38.0;
        let hover = self.is_hover(a);
        let red = (255, 90, 90, 255);
        let fill = if filled {
            alpha(red, if hover { 0.95 } else { 0.85 })
        } else if hover && danger {
            alpha(red, 0.18)
        } else if hover {
            alpha(self.th.text, 0.1)
        } else {
            self.th.card
        };
        self.rr(x, y, w, h, 11.0, fill);
        self.rr_edge(x, y, w, h, 11.0, if filled { alpha(red, 0.0) } else { self.th.card_edge });
        let ink = if filled { (255, 255, 255, 255) } else if danger { (255, 120, 120, 255) } else { self.th.text };
        let lw = self.width(Weight::Semibold, 13.5, label);
        self.txt(Weight::Semibold, 13.5, label, x + (w - lw) / 2.0, y + 24.0, ink);
        self.hit(x, y, w, h, a);
    }

    /// One setting. Returns the y below it.
    fn row(&mut self, y: f32, title: &str, desc: &str, ctrl: Ctrl, divider: bool) -> f32 {
        let cw = SW as f32 - 2.0 * PAD;
        let stacked = matches!(&ctrl, Ctrl::Seg(o) if o.len() >= 3);
        let ctrl_w = match &ctrl {
            Ctrl::Switch(..) => 40.0,
            Ctrl::Seg(o) if o.len() < 3 => o.iter().map(|(l, _, _)| self.width(Weight::Semibold, 13.0, l) + 30.0).sum::<f32>() + 6.0,
            Ctrl::Seg(_) => 0.0,
            Ctrl::Icons(i) => i.len() as f32 * 36.0 + (i.len() as f32 - 1.0) * 8.0,
            Ctrl::Pill(l, _) => self.width(Weight::Semibold, 13.0, l) + 28.0,
        };
        let text_w = if stacked { cw } else { cw - ctrl_w - 16.0 };
        let lines = wrap(Weight::Regular, 12.5 * self.s, desc, text_w * self.s);
        let mut h = 14.0 + 20.0 + lines.len() as f32 * 17.0 + 12.0;
        if stacked {
            h += 46.0;
        }
        h = h.max(58.0);
        let (title_c, desc_c) = (self.th.text, self.th.secondary);
        self.txt(Weight::Semibold, 14.5, title, PAD, y + 28.0, title_c);
        for (i, l) in lines.iter().enumerate() {
            self.txt(Weight::Regular, 12.5, l, PAD, y + 47.0 + i as f32 * 17.0, desc_c);
        }
        let right = SW as f32 - PAD;
        let cy = y + h / 2.0;
        match ctrl {
            Ctrl::Switch(on, a) => self.switch(right - 40.0, cy, on, a),
            Ctrl::Seg(o) => {
                if stacked {
                    let sy = y + 14.0 + 20.0 + lines.len() as f32 * 17.0 + 6.0;
                    self.segmented(PAD, sy, Some(cw), &o);
                } else {
                    let w: f32 = o.iter().map(|(l, _, _)| self.width(Weight::Semibold, 13.0, l) + 30.0).sum::<f32>() + 6.0;
                    self.segmented(right - w, cy - 18.0, None, &o);
                }
            }
            Ctrl::Icons(icons) => {
                let n = icons.len() as f32;
                let mut x = right - (n * 36.0 + (n - 1.0) * 8.0);
                for (ic, a, danger) in icons {
                    self.icon_button(x, cy, ic, a, danger);
                    x += 44.0;
                }
            }
            Ctrl::Pill(l, a) => self.pill(right, cy, &l, a, false),
        }
        if divider {
            self.hairline(y + h);
        }
        y + h
    }

    /// The inline "are you sure?" that replaces a destructive row.
    fn confirm_row(&mut self, y: f32, title: &str, desc: &str, yes: (&str, SAction), no: SAction, divider: bool) -> f32 {
        let cw = SW as f32 - 2.0 * PAD;
        let lines = wrap(Weight::Regular, 12.5 * self.s, desc, cw * self.s);
        let h = 14.0 + 20.0 + lines.len() as f32 * 17.0 + 12.0 + 46.0;
        let (tc, dc) = (self.th.text, self.th.secondary);
        self.txt(Weight::Semibold, 14.5, title, PAD, y + 28.0, tc);
        for (i, l) in lines.iter().enumerate() {
            self.txt(Weight::Regular, 12.5, l, PAD, y + 47.0 + i as f32 * 17.0, dc);
        }
        let by = y + 14.0 + 20.0 + lines.len() as f32 * 17.0 + 8.0;
        let half = (cw - 10.0) / 2.0;
        self.button(PAD, by, half, "Cancel", no, false, false);
        self.button(PAD + half + 10.0, by, half, yes.0, yes.1, true, true);
        if divider {
            self.hairline(y + h);
        }
        y + h
    }

    fn explainer(&mut self, y: f32, away_min: u32) -> f32 {
        let cw = SW as f32 - 2.0 * PAD;
        let items = [
            (Bucket::Watching, "An agent is running and you're idle, or you're in the app it runs in.".to_string()),
            (Bucket::Waiting, "An agent has stopped to ask you something, like a permission prompt.".to_string()),
            (Bucket::Alongside, "An agent is running while you work in another app.".to_string()),
            (Bucket::Solo, "You're at your PC and no agent is running.".to_string()),
            (Bucket::Away, format!("Your screen is locked, or no keyboard or mouse for {away_min} minutes.")),
        ];
        let mut lines_per: Vec<Vec<String>> = Vec::new();
        let mut h = 16.0;
        for (_, d) in &items {
            let l = wrap(Weight::Regular, 12.5 * self.s, d, (cw - 48.0) * self.s);
            h += 20.0 + l.len() as f32 * 17.0 + 8.0;
            lines_per.push(l);
        }
        h += 6.0;
        self.rr(PAD, y, cw, h, 14.0, self.th.card);
        self.rr_edge(PAD, y, cw, h, 14.0, self.th.card_edge);
        let mut yy = y + 16.0;
        for ((b, _), lines) in items.iter().zip(&lines_per) {
            let col = bucket_color(*b, self.dark);
            gfx::fill(self.pm, &gfx::circle((PAD + 20.0) * self.s, (yy + 8.0) * self.s, 4.0 * self.s), &gfx::solid(col));
            let tc = self.th.text;
            self.txt(Weight::Semibold, 13.5, b.title(), PAD + 36.0, yy + 12.0, tc);
            yy += 20.0;
            let dc = self.th.secondary;
            for l in lines {
                self.txt(Weight::Regular, 12.5, l, PAD + 36.0, yy + 12.0, dc);
                yy += 17.0;
            }
            yy += 8.0;
        }
        y + h + 6.0
    }
}

fn seg<T: Copy + PartialEq>(cur: T, opts: &[(&str, T)], f: impl Fn(T) -> SAction) -> Ctrl {
    Ctrl::Seg(opts.iter().map(|(l, v)| (l.to_string(), f(*v), *v == cur)).collect())
}

/// Draws the body (everything between header and footer) onto its own layer. Returns the content height.
fn draw_body(c: &mut Ctx, st: &SState) -> f32 {
    let cfg = &st.cfg;
    let mut y = 0.0;

    y = c.section(y, "APPEARANCE");
    y = c.row(y, "Theme", "Follow Windows, or always use dark or light.", seg(cfg.theme, &[("System", ThemeSetting::System), ("Dark", ThemeSetting::Dark), ("Light", ThemeSetting::Light)], SAction::Theme), true);
    y = c.row(y, "Glass", "Clear lets more of your desktop through. Smoked adds a tint.", seg(cfg.glass, &[("Clear", Glass::Clear), ("Smoked", Glass::Smoked)], SAction::Glass), true);
    y = c.row(y, "Size", "Compact fits small screens. Roomy is easier to read.", seg(cfg.size, &[("Compact", Size::Compact), ("Roomy", Size::Roomy)], SAction::Size), false);

    y = c.section(y, "TRACKING");
    y = c.row(y, "Claude Code", "Count turns from Claude Code sessions.", Ctrl::Switch(cfg.track_claude, SAction::Claude), true);
    y = c.row(y, "Codex", "Count turns from Codex sessions.", Ctrl::Switch(cfg.track_codex, SAction::Codex), true);
    y = c.row(y, "Away after", "No keyboard or mouse for this long counts as away.", seg(cfg.away_minutes, &[("3 min", 3), ("5 min", 5), ("10 min", 10)], SAction::Away), true);
    y = c.row(y, "Day starts at", "Late-night work counts toward the day it began.", seg(cfg.day_start, &[("Midnight", 0), ("3 AM", 3), ("5 AM", 5), ("6 AM", 6)], SAction::DayStart), false);

    y = c.section(y, "APP");
    y = c.row(y, "Open at login", "Start Peekpot when you sign in to Windows.", Ctrl::Switch(st.login, SAction::Login), true);
    y = c.row(y, "Keep PC awake", "Stop Windows from sleeping while an agent runs.", Ctrl::Switch(cfg.keep_awake, SAction::Awake), true);
    y = c.row(y, "Time in tray tooltip", "Show today's watching time when you hover the icon.", Ctrl::Switch(cfg.tooltip_time, SAction::Tooltip), false);

    y = c.section(y, "DATA");
    let path = middle_ellipsis(Weight::Regular, 12.5 * c.s, &st.path, (SW as f32 - 2.0 * PAD - 100.0) * c.s);
    y = c.row(y, "History location", &path, Ctrl::Icons(vec![(Icon::Folder, SAction::OpenFolder, false), (Icon::Pencil, SAction::ChangeFolder, false)]), true);
    y = c.row(y, "Export history", "Save every day as a CSV spreadsheet.", Ctrl::Pill("Export".into(), SAction::Export), true);
    y = if st.confirm == Confirm::Clear {
        c.confirm_row(y, "Delete all history?", "Every recorded day is removed. This can't be undone.", ("Delete", SAction::ClearYes), SAction::ClearNo, false)
    } else {
        c.row(y, "Clear all history", "Deletes every recorded day. Cannot be undone.", Ctrl::Icons(vec![(Icon::Trash, SAction::ClearAsk, true)]), false)
    };

    y = c.section(y, "HELP");
    y = c.row(y, "How Peekpot decides", "The five buckets, in plain words.", Ctrl::Pill(if st.explain { "Hide".into() } else { "Show".into() }, SAction::Explain), !st.explain);
    if st.explain {
        y = c.explainer(y, cfg.away_minutes);
    }
    // the star row
    let (tc, dc) = (c.th.text, c.th.secondary);
    c.txt(Weight::Semibold, 14.5, "Like Peekpot?", PAD, y + 28.0, tc);
    c.txt(Weight::Regular, 12.5, "Star the project on GitHub.", PAD, y + 47.0, dc);
    let right = SW as f32 - PAD;
    let w = c.width(Weight::Semibold, 13.0, "Star") + 28.0 + 22.0;
    let (bx, by) = (right - w, y + 10.0);
    let hover = c.is_hover(SAction::Star);
    c.rr(bx, by, w, 38.0, 11.0, if hover { alpha(c.accent, 0.3) } else { alpha(c.accent, 0.18) });
    c.rr_edge(bx, by, w, 38.0, 11.0, alpha(c.accent, 0.55));
    c.icon(Icon::Star, bx + 20.0, by + 19.0, c.accent);
    c.txt(Weight::Semibold, 13.0, "Star", bx + 36.0, by + 24.0, tc);
    c.hit(bx, by, w, 38.0, SAction::Star);
    y += 62.0;

    y + 20.0
}

pub fn render(st: &SState, scale: f32) -> SFrame {
    let s = scale;
    let (pw, ph) = ((SW as f32 * s).round() as u32, (SH as f32 * s).round() as u32);
    let th = theme_for(st.dark, st.opaque, st.cfg.glass);
    let accent = bucket_color(Bucket::Watching, st.dark);
    let mut pixmap = Pixmap::new(pw, ph).unwrap();

    // ---- the pane
    {
        let mut pm = pixmap.as_mut();
        let win = gfx::rrect(0.0, 0.0, pw as f32, ph as f32, 8.0 * s);
        gfx::fill(&mut pm, &win, &gfx::solid(if st.opaque { th.base } else { th.tint }));
        let wmask = gfx::mask_for(pw, ph, &win);
        gfx::glow(&mut pm, 60.0 * s, 20.0 * s, 260.0 * s, (255, 150, 30, if st.opaque { 40 } else if st.dark { 18 } else { 14 }), Some(&wmask));
        let edge = gfx::shaded(gfx::vgrad(0.0, alpha((255, 255, 255, 255), if st.dark { 0.20 } else { 0.9 }), ph as f32, alpha((255, 255, 255, 255), if st.dark { 0.05 } else { 0.35 })));
        gfx::stroke(&mut pm, &gfx::rrect(0.5 * s, 0.5 * s, pw as f32 - s, ph as f32 - s, 8.0 * s), &edge, s.max(1.0));
    }

    // ---- the scrolling body, on its own tall layer
    let mut body = Pixmap::new(pw, (BODY_MAX * s) as u32).unwrap();
    let (content_h, body_hits) = {
        let mut bm = body.as_mut();
        let mut c = Ctx { pm: &mut bm, th: &th, dark: st.dark, s, hits: Vec::new(), hover: st.hover, accent };
        let h = draw_body(&mut c, st);
        (h, c.hits)
    };
    let view_h = SH as f32 - HEADER - FOOTER;
    let max_scroll = (content_h - view_h).max(0.0);
    let scroll = st.scroll.clamp(0.0, max_scroll);
    let mask = gfx::mask_for(pw, ph, &gfx::rrect(0.0, HEADER * s, pw as f32, view_h * s, 0.0));
    pixmap.draw_pixmap(0, ((HEADER - scroll) * s).round() as i32, body.as_ref(), &PixmapPaint::default(), Transform::identity(), Some(&mask));

    let mut hits: Vec<([f32; 4], SAction)> = Vec::new();
    for ([x, y, w, h], a) in body_hits {
        let (top, bottom) = ((y + HEADER - scroll).max(HEADER), (y + h + HEADER - scroll).min(HEADER + view_h));
        if bottom > top {
            hits.push(([x, top, w, bottom - top], a));
        }
    }

    // ---- scrollbar
    if max_scroll > 0.0 {
        let mut pm = pixmap.as_mut();
        let track_h = view_h - 12.0;
        let thumb_h = (view_h / content_h * track_h).max(32.0);
        let ty = HEADER + 6.0 + (track_h - thumb_h) * (scroll / max_scroll);
        gfx::fill(&mut pm, &gfx::rrect((SW as f32 - 7.0) * s, ty * s, 3.0 * s, thumb_h * s, 1.5 * s), &gfx::solid(alpha(th.text, 0.22)));
    }

    // ---- header and footer
    {
        let mut pm = pixmap.as_mut();
        let mut c = Ctx { pm: &mut pm, th: &th, dark: st.dark, s, hits: Vec::new(), hover: st.hover, accent };
        // back button
        let hover = c.is_hover(SAction::Back);
        c.rr(PAD - 4.0, 15.0, 38.0, 38.0, 12.0, if hover { alpha(th.text, 0.1) } else { th.card });
        c.rr_edge(PAD - 4.0, 15.0, 38.0, 38.0, 12.0, th.card_edge);
        c.icon(Icon::Back, PAD + 15.0, 34.0, th.text);
        c.hit(PAD - 4.0, 15.0, 38.0, 38.0, SAction::Back);
        c.txt(Weight::Semibold, 20.0, "Settings", PAD + 50.0, 41.0, th.text);

        // footer
        let fy = SH as f32 - FOOTER;
        c.rr(0.0, fy, SW as f32, 1.0, 0.0, alpha(th.text, 0.08));
        let base = fy + 30.0;
        let fb = c.is_hover(SAction::Feedback);
        c.txt(Weight::Regular, 13.0, "Send feedback", PAD, base, if fb { th.text } else { th.secondary });
        c.hit(PAD - 6.0, fy, 110.0, FOOTER, SAction::Feedback);
        let ver = concat!("v", env!("CARGO_PKG_VERSION"));
        let vw = c.width(Weight::Regular, 13.0, ver);
        c.txt(Weight::Regular, 13.0, ver, (SW as f32 - vw) / 2.0, base, th.tertiary);
        let label = if st.confirm == Confirm::Reset { "Reset?" } else { "Reset" };
        let rw = c.width(Weight::Regular, 13.0, label);
        let rh = c.is_hover(SAction::ResetAsk);
        let right = SW as f32 - PAD;
        if st.confirm == Confirm::Reset {
            let (yes_w, no_w) = (c.width(Weight::Semibold, 13.0, "Yes, reset"), c.width(Weight::Regular, 13.0, "Cancel"));
            let yes_x = right - yes_w;
            let no_x = yes_x - 18.0 - no_w;
            c.txt(Weight::Semibold, 13.0, "Yes, reset", yes_x, base, (255, 120, 120, 255));
            c.txt(Weight::Regular, 13.0, "Cancel", no_x, base, if c.is_hover(SAction::ResetNo) { th.text } else { th.secondary });
            c.hit(yes_x - 6.0, fy, yes_w + 12.0, FOOTER, SAction::ResetYes);
            c.hit(no_x - 6.0, fy, no_w + 12.0, FOOTER, SAction::ResetNo);
        } else {
            c.txt(Weight::Regular, 13.0, label, right - rw, base, if rh { th.text } else { th.secondary });
            c.hit(right - rw - 8.0, fy, rw + 16.0, FOOTER, SAction::ResetAsk);
        }
        hits.extend(c.hits);
    }
    SFrame { pixmap, hits, content_h, max_scroll }
}
