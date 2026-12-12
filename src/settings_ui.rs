//! The Settings window: a borderless glass window opened from the tray menu. Drawing is in `settings_view`;
//! this file owns the window, the mouse and keyboard, and what each control does.

use crate::settings::{self, Settings};
use crate::settings_view::{self as view, Confirm, SAction, SState};
use crate::store;
use crate::sys;
use crate::ui;
use std::cell::{Cell, RefCell};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_MOUSELEAVE: u32 = 0x02A3;
const REPO: &str = "https://github.com/bhoominn/Peekpot";

thread_local! {
    static HWND_S: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static HITS: RefCell<Vec<([f32; 4], SAction)>> = const { RefCell::new(Vec::new()) };
    static HOVER: Cell<Option<SAction>> = const { Cell::new(None) };
    static SCROLL: Cell<f32> = const { Cell::new(0.0) };
    static MAX_SCROLL: Cell<f32> = const { Cell::new(0.0) };
    static CONFIRM: Cell<Confirm> = const { Cell::new(Confirm::None) };
    static EXPLAIN: Cell<bool> = const { Cell::new(false) };
    static LOGIN: Cell<bool> = const { Cell::new(false) };
    static OPAQUE: Cell<bool> = const { Cell::new(true) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    static SCALE: Cell<f32> = const { Cell::new(1.0) };
}

fn invalidate() {
    let h = HWND_S.get();
    if !h.0.is_null() {
        unsafe {
            let _ = InvalidateRect(Some(h), None, false);
        }
    }
}

/// Redraws the window (if it exists) after something changed elsewhere, such as the tray menu.
pub fn refresh() {
    LOGIN.set(sys::open_at_login());
    invalidate();
}

fn set_frame_theme(hwnd: HWND) {
    unsafe {
        let dark: i32 = ui::is_dark() as i32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, 4);
    }
}

pub fn open() {
    unsafe {
        let mut hwnd = HWND_S.get();
        if hwnd.0.is_null() {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: hinst,
                lpszClassName: w!("PeekpotSettings"),
                style: CS_DROPSHADOW,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let Ok(h) = CreateWindowExW(WS_EX_APPWINDOW, w!("PeekpotSettings"), w!("Peekpot Settings"), WS_POPUP, 0, 0, view::SW, view::SH, None, None, Some(hinst), None) else { return };
            hwnd = h;
            HWND_S.set(h);
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const _, 4);
            let acrylic = DWMSBT_TRANSIENTWINDOW;
            let glass = DwmSetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &acrylic as *const _ as *const _, 4).is_ok();
            if glass {
                let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
                let _ = DwmExtendFrameIntoClientArea(h, &m);
            }
            OPAQUE.set(!glass);
        }
        if IsWindowVisible(hwnd).as_bool() {
            let _ = SetForegroundWindow(hwnd);
            return;
        }
        SCROLL.set(0.0);
        CONFIRM.set(Confirm::None);
        EXPLAIN.set(false);
        HOVER.set(None);
        LOGIN.set(sys::open_at_login());
        set_frame_theme(hwnd);

        // centred on the screen the pointer is on, scaled for its DPI
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let mon = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let work = mi.rcWork;
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = windows::Win32::UI::HiDpi::GetDpiForMonitor(mon, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let scale = dx.max(96) as f32 / 96.0;
        SCALE.set(scale);
        let (w_, mut h_) = ((view::SW as f32 * scale) as i32, (view::SH as f32 * scale) as i32);
        h_ = h_.min(work.bottom - work.top - 24);
        let x = work.left + ((work.right - work.left) - w_) / 2;
        let y = work.top + ((work.bottom - work.top) - h_) / 2;
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), x, y, w_, h_, SWP_SHOWWINDOW);
        let _ = SetForegroundWindow(hwnd);
        invalidate();
    }
}

fn hide() {
    let h = HWND_S.get();
    unsafe {
        let _ = ShowWindow(h, SW_HIDE);
    }
}

fn hit_test(px: f32, py: f32) -> Option<SAction> {
    let s = SCALE.get();
    let (x, y) = (px / s, py / s);
    HITS.with(|h| h.borrow().iter().find(|(r, _)| x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]).map(|(_, a)| *a))
}

fn point(lp: LPARAM) -> (f32, f32) {
    ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32)
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            paint(hwnd, hdc);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_PRINTCLIENT => {
            paint(hwnd, HDC(wp.0 as *mut _));
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        // dragging by the header (but not by its back button)
        WM_NCHITTEST => {
            let mut p = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            let _ = ScreenToClient(hwnd, &mut p);
            let s = SCALE.get();
            if (p.y as f32) < view::HEADER * s && hit_test(p.x as f32, p.y as f32).is_none() {
                return LRESULT(HTCAPTION as isize);
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_NCLBUTTONDBLCLK => LRESULT(0),
        WM_MOUSEMOVE => {
            if !TRACKING.get() {
                let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut tme);
                TRACKING.set(true);
            }
            let (x, y) = point(lp);
            let h = hit_test(x, y);
            if h != HOVER.get() {
                HOVER.set(h);
                invalidate();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            TRACKING.set(false);
            if HOVER.get().is_some() {
                HOVER.set(None);
                invalidate();
            }
            LRESULT(0)
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            let id = if HOVER.get().is_some() { IDC_HAND } else { IDC_ARROW };
            SetCursor(LoadCursorW(None, id).ok());
            LRESULT(1)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
            let next = (SCROLL.get() - delta * 56.0).clamp(0.0, MAX_SCROLL.get());
            if next != SCROLL.get() {
                SCROLL.set(next);
                // the pointer is now over something else
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let _ = ScreenToClient(hwnd, &mut p);
                HOVER.set(hit_test(p.x as f32, p.y as f32));
                invalidate();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point(lp);
            if let Some(a) = hit_test(x, y) {
                act(hwnd, a);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            match wp.0 {
                0x1B => {
                    // Esc: cancel a confirmation first, then close
                    if CONFIRM.get() != Confirm::None {
                        CONFIRM.set(Confirm::None);
                        invalidate();
                    } else {
                        hide();
                    }
                }
                0x21 | 0x22 | 0x26 | 0x28 => {
                    let step = match wp.0 {
                        0x21 => -400.0,
                        0x22 => 400.0,
                        0x26 => -56.0,
                        _ => 56.0,
                    };
                    SCROLL.set((SCROLL.get() + step).clamp(0.0, MAX_SCROLL.get()));
                    invalidate();
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            hide();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn paint(hwnd: HWND, hdc: HDC) {
    let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
    SCALE.set(scale);
    let st = SState {
        scroll: SCROLL.get(),
        hover: HOVER.get(),
        login: LOGIN.get(),
        opaque: OPAQUE.get(),
        dark: ui::is_dark(),
        confirm: CONFIRM.get(),
        explain: EXPLAIN.get(),
        path: store::data_dir().display().to_string(),
        cfg: settings::get(),
    };
    let f = view::render(&st, scale);
    MAX_SCROLL.set(f.max_scroll);
    if SCROLL.get() > f.max_scroll {
        SCROLL.set(f.max_scroll);
    }
    HITS.with(|h| *h.borrow_mut() = f.hits);
    ui::present(hdc, &f.pixmap);
}

fn message(hwnd: HWND, text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    let msg: Vec<u16> = format!("{text}\0").encode_utf16().collect();
    unsafe { MessageBoxW(Some(hwnd), PCWSTR(msg.as_ptr()), w!("Peekpot"), flags) }
}

fn open_url(url: &str) {
    let u: Vec<u16> = format!("{url}\0").encode_utf16().collect();
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(u.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}

fn open_folder(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    open_url(&path.display().to_string());
}

/// A folder picker. Returns the chosen path.
fn pick_folder(owner: HWND) -> Option<std::path::PathBuf> {
    unsafe {
        let mut name = [0u16; 260];
        let info = BROWSEINFOW {
            hwndOwner: owner,
            pszDisplayName: PWSTR(name.as_mut_ptr()),
            lpszTitle: w!("Choose where Peekpot keeps its history"),
            ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
            ..Default::default()
        };
        let pidl = SHBrowseForFolderW(&info);
        if pidl.is_null() {
            return None;
        }
        let mut buf = [0u16; 260];
        let ok = SHGetPathFromIDListW(pidl, &mut buf).as_bool();
        windows::Win32::System::Com::CoTaskMemFree(Some(pidl as *const _));
        if !ok {
            return None;
        }
        let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Some(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len])))
    }
}

/// A "save as" box for the CSV. Returns the chosen path.
fn pick_csv(owner: HWND) -> Option<std::path::PathBuf> {
    unsafe {
        let mut file = [0u16; 520];
        for (i, c) in "peekpot-history.csv".encode_utf16().enumerate() {
            file[i] = c;
        }
        let filter: Vec<u16> = "CSV spreadsheet (*.csv)\0*.csv\0\0".encode_utf16().collect();
        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: owner,
            lpstrFilter: PCWSTR(filter.as_ptr()),
            lpstrFile: PWSTR(file.as_mut_ptr()),
            nMaxFile: file.len() as u32,
            lpstrDefExt: w!("csv"),
            Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        if !GetSaveFileNameW(&mut ofn).as_bool() {
            return None;
        }
        let len = file.iter().position(|c| *c == 0).unwrap_or(file.len());
        Some(std::path::PathBuf::from(String::from_utf16_lossy(&file[..len])))
    }
}

/// One line per day, in minutes.
pub fn history_csv(file: &store::File) -> String {
    let mut out = String::from("date,watching_min,waiting_min,alongside_min,solo_min,away_min,agents_ran_min\n");
    for (day, m) in &file.days {
        let min = |k: &str| format!("{:.1}", *m.get(k).unwrap_or(&0) as f64 / 60.0);
        out.push_str(&format!("{day},{},{},{},{},{},{}\n", min("watching"), min("waiting"), min("alongside"), min("solo"), min("away"), min("agents")));
    }
    out
}

fn change_folder(owner: HWND) {
    let Some(dest) = pick_folder(owner) else { return };
    let old = store::history_path();
    let new = dest.join("history.json");
    if new == old {
        return;
    }
    if new.exists() {
        let r = message(owner, "That folder already has a Peekpot history.\n\nUse it instead of the current one? The current history stays where it is.", MB_YESNO | MB_ICONQUESTION);
        if r != IDYES {
            return;
        }
    } else if old.exists() {
        if let Err(e) = std::fs::create_dir_all(&dest).and_then(|_| std::fs::copy(&old, &new).map(|_| ())) {
            message(owner, &format!("Couldn’t move the history there.\n\n{e}"), MB_OK | MB_ICONWARNING);
            return;
        }
        let _ = std::fs::remove_file(&old);
    }
    let is_default = dest == store::default_dir();
    settings::update(|s| s.data_dir = if is_default { None } else { Some(dest.display().to_string()) });
    ui::with_app(|a| a.reload_store());
    ui::flyout_changed();
}

fn act(hwnd: HWND, a: SAction) {
    let cfg: Settings = settings::get();
    match a {
        SAction::Back => {
            hide();
            return;
        }
        SAction::Theme(t) => {
            settings::update(|s| s.theme = t);
            set_frame_theme(hwnd);
            set_frame_theme(ui::flyout_hwnd());
        }
        SAction::Glass(g) => settings::update(|s| s.glass = g),
        SAction::Size(z) => settings::update(|s| s.size = z),
        SAction::Claude => settings::update(|s| s.track_claude = !cfg.track_claude),
        SAction::Codex => settings::update(|s| s.track_codex = !cfg.track_codex),
        SAction::Away(m) => settings::update(|s| s.away_minutes = m),
        SAction::DayStart(h) => {
            settings::update(|s| s.day_start = h);
            ui::flyout_changed();
        }
        SAction::Login => {
            let on = LOGIN.get();
            if let Err(e) = sys::set_open_at_login(!on) {
                message(hwnd, &format!("Couldn’t change Open at Login.\n\n{e}"), MB_OK | MB_ICONWARNING);
            }
            LOGIN.set(sys::open_at_login());
        }
        SAction::Awake => {
            ui::with_app(|app| app.set_keep_awake(!cfg.keep_awake));
        }
        SAction::Tooltip => {
            settings::update(|s| s.tooltip_time = !cfg.tooltip_time);
            ui::update_tray();
        }
        SAction::OpenFolder => open_folder(&store::data_dir()),
        SAction::ChangeFolder => change_folder(hwnd),
        SAction::Export => {
            if let Some(path) = pick_csv(hwnd) {
                let csv = ui::with_app(|app| history_csv(&app.store.file)).unwrap_or_default();
                match std::fs::write(&path, csv) {
                    Ok(()) => {
                        let _ = std::process::Command::new("explorer.exe").arg("/select,").arg(&path).spawn();
                    }
                    Err(e) => {
                        message(hwnd, &format!("Couldn’t save the file.\n\n{e}"), MB_OK | MB_ICONWARNING);
                    }
                }
            }
        }
        SAction::ClearAsk => CONFIRM.set(Confirm::Clear),
        SAction::ClearNo | SAction::ResetNo => CONFIRM.set(Confirm::None),
        SAction::ClearYes => {
            ui::with_app(|app| app.clear_history());
            CONFIRM.set(Confirm::None);
            ui::flyout_changed();
        }
        SAction::Explain => EXPLAIN.set(!EXPLAIN.get()),
        SAction::Star => open_url(REPO),
        SAction::Feedback => open_url(&format!("{REPO}/issues")),
        SAction::ResetAsk => CONFIRM.set(Confirm::Reset),
        SAction::ResetYes => {
            settings::reset();
            let keep = settings::get().keep_awake;
            ui::with_app(|app| {
                app.set_keep_awake(keep);
                app.reload_store();
            });
            CONFIRM.set(Confirm::None);
            set_frame_theme(hwnd);
            set_frame_theme(ui::flyout_hwnd());
            ui::update_tray();
        }
    }
    ui::flyout_changed();
    invalidate();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn csv_has_a_row_per_day_in_minutes() {
        let mut days = BTreeMap::new();
        let mut d = BTreeMap::new();
        d.insert("watching".to_string(), 90);
        d.insert("agents".to_string(), 600);
        days.insert("2026-12-10".to_string(), d);
        let f = store::File { first_seen: chrono::Utc::now(), days };
        let csv = history_csv(&f);
        let mut lines = csv.lines();
        assert!(lines.next().unwrap().starts_with("date,watching_min"));
        assert_eq!(lines.next().unwrap(), "2026-12-10,1.5,0.0,0.0,0.0,0.0,10.0");
    }
}
