//! The tray icon, its right-click menu and the flyout window.

use crate::app::App;
use crate::pot;
use crate::render::{self, Action, UiState};
use crate::sys;
use std::cell::{Cell, RefCell};
use std::time::Instant;
use tiny_skia::Pixmap;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
/// GUID_CONSOLE_DISPLAY_STATE: the screen turning off or on (0 = off, 1 = on, 2 = dimmed).
const GUID_CONSOLE_DISPLAY_STATE: windows::core::GUID = windows::core::GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);
const TIMER: usize = 1;
const ANIM: usize = 2;
const WM_MOUSELEAVE: u32 = 0x02A3;
const IDM_LOGIN: usize = 1;
const IDM_AWAKE: usize = 2;
const IDM_QUIT: usize = 3;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static MAIN: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static FLYOUT: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static HIDDEN_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static HITS: RefCell<Vec<([f32; 4], Action)>> = const { RefCell::new(Vec::new()) };
    static CACHE: RefCell<Option<(u64, Pixmap, Vec<([f32; 4], Action)>)>> = const { RefCell::new(None) };
    static PINNED: Cell<bool> = const { Cell::new(false) };
    static HOVER: Cell<Option<Action>> = const { Cell::new(None) };
    static SCALE: Cell<f32> = const { Cell::new(1.0) };
    static LOGIN: Cell<bool> = const { Cell::new(false) };
    static OPAQUE: Cell<bool> = const { Cell::new(true) };
    static OPENED: Cell<Option<Instant>> = const { Cell::new(None) };
    static BASE_POS: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    static ICON: Cell<(HICON, bool, bool)> = const { Cell::new((HICON(std::ptr::null_mut()), false, false)) };
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|c| c.try_borrow_mut().ok().and_then(|mut o| o.as_mut().map(f)))
}

pub fn run(trace: bool, open: bool) {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();

        let class = |name: PCWSTR, proc: WNDPROC, style: WNDCLASS_STYLES| {
            let wc = WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: hinst,
                lpszClassName: name,
                style,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);
        };
        class(w!("PeekpotMain"), Some(main_proc), WNDCLASS_STYLES(0));
        class(w!("PeekpotFlyout"), Some(flyout_proc), CS_DROPSHADOW);

        TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        APP.with(|c| *c.borrow_mut() = Some(App::new(trace)));

        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, w!("PeekpotMain"), w!("Peekpot"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst), None).unwrap();
        let flyout = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("PeekpotFlyout"),
            w!("Peekpot"),
            WS_POPUP,
            0,
            0,
            render::W,
            render::H,
            None,
            None,
            Some(hinst),
            None,
        )
        .unwrap();
        MAIN.set(hwnd);
        FLYOUT.set(flyout);
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(flyout, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const _, 4);
        // Glass: the acrylic backdrop (Windows 11 22H2+) blurs whatever is behind the flyout. The window is then
        // painted with per-pixel alpha. Without it, the flyout paints a solid background instead.
        let acrylic = DWMSBT_TRANSIENTWINDOW;
        let glass = DwmSetWindowAttribute(flyout, DWMWA_SYSTEMBACKDROP_TYPE, &acrylic as *const _ as *const _, 4).is_ok();
        if glass {
            let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
            let _ = DwmExtendFrameIntoClientArea(flyout, &m);
        }
        OPAQUE.set(!glass);

        // The screen turning off counts like a lock.
        let _ = RegisterPowerSettingNotification(HANDLE(hwnd.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);

        refresh();
        add_tray(hwnd);
        SetTimer(Some(hwnd), TIMER, (crate::rule::TICK * 1000.0) as u32, None);
        if open {
            PINNED.set(true); // `--open` stays up when you click elsewhere, for screenshots
            // --open: show the flyout right away (handy for checking the window).
            let _ = PostMessageW(Some(hwnd), WM_TRAY, WPARAM(1), LPARAM(WM_LBUTTONUP as isize));
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Takes a sample and updates the tray icon and tooltip.
fn refresh() {
    with_app(|a| a.tick());
    update_tray();
    unsafe {
        let _ = InvalidateRect(Some(FLYOUT.get()), None, false);
    }
}

fn tray_data(hwnd: HWND, flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: flags,
        uCallbackMessage: WM_TRAY,
        ..Default::default()
    };
    let tip = with_app(|a| a.tooltip()).unwrap_or_else(|| "Peekpot".into());
    for (i, c) in tip.encode_utf16().take(nid.szTip.len() - 1).enumerate() {
        nid.szTip[i] = c;
    }
    nid
}

fn current_icon() -> (HICON, bool, bool) {
    let running = with_app(|a| a.running()).unwrap_or(false);
    let dark = sys::dark_theme().1;
    let (old, old_dark, old_running) = ICON.get();
    if !old.is_invalid() && old_dark == dark && old_running == running {
        return (old, dark, running);
    }
    let icon = make_icon(dark, running);
    ICON.set((icon, dark, running));
    unsafe {
        if !old.is_invalid() {
            let _ = DestroyIcon(old);
        }
    }
    (icon, dark, running)
}

fn add_tray(hwnd: HWND) {
    let (icon, _, _) = current_icon();
    let mut nid = tray_data(hwnd, NIF_ICON | NIF_MESSAGE | NIF_TIP);
    nid.hIcon = icon;
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn update_tray() {
    let hwnd = MAIN.get();
    if hwnd.0.is_null() {
        return;
    }
    let (icon, _, _) = current_icon();
    let mut nid = tray_data(hwnd, NIF_ICON | NIF_TIP);
    nid.hIcon = icon;
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

/// The glass-tile icon (same as the app icon), with steam while an agent runs. It reads on light and dark taskbars alike.
fn make_icon(dark_taskbar: bool, running: bool) -> HICON {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        let _ = dark_taskbar;
        let pm = pot::tray_icon(size as u32, running);

        // straight-alpha BGRA for the icon's colour bitmap (it must not be selected into a DC)
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = size;
        bmi.bmiHeader.biHeight = -size;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let color = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).expect("CreateDIBSection");
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
        for (d, s) in dst.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
            let a = s[3] as u32;
            let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a / 2) / a).min(255) as u8 };
            d[0] = un(s[2]);
            d[1] = un(s[1]);
            d[2] = un(s[0]);
            d[3] = s[3];
        }
        let mask = CreateBitmap(size, size, 1, 1, None);
        let info = ICONINFO { fIcon: TRUE, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(mask.into());
        let _ = DeleteObject(color.into());
        icon
    }
}

fn dpi_for_point(x: i32, y: i32) -> u32 {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        dx.max(96)
    }
}

fn toggle_flyout() {
    unsafe {
        let fly = FLYOUT.get();
        if IsWindowVisible(fly).as_bool() {
            hide_flyout();
            return;
        }
        // Clicking the tray icon while the flyout is open first deactivates (and hides) it; don't reopen it.
        if HIDDEN_AT.get().is_some_and(|t| t.elapsed().as_millis() < 300) {
            return;
        }
        refresh();

        let id = NOTIFYICONIDENTIFIER { cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: MAIN.get(), uID: 1, ..Default::default() };
        let icon = Shell_NotifyIconGetRect(&id).unwrap_or_else(|_| {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            RECT { left: p.x, right: p.x, top: p.y, bottom: p.y }
        });
        let (cx, cy) = ((icon.left + icon.right) / 2, (icon.top + icon.bottom) / 2);
        let scale = dpi_for_point(cx, cy) as f32 / 96.0;
        let (w, h) = ((render::W as f32 * scale).round() as i32, (render::H as f32 * scale).round() as i32);

        let mon = MonitorFromPoint(POINT { x: cx, y: cy }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let work = mi.rcWork;
        let gap = (8.0 * scale) as i32;
        let x = (cx - w / 2).clamp(work.left + gap, (work.right - w - gap).max(work.left));
        // above the icon when the taskbar is at the bottom, below it when it's at the top
        let y = if cy > (work.top + work.bottom) / 2 { (icon.top - h - gap).max(work.top) } else { (icon.bottom + gap).min(work.bottom - h) };

        // The flyout slides up into place while it fades in on the glass.
        BASE_POS.set((x, y));
        SCALE.set(scale);
        LOGIN.set(sys::open_at_login());
        HOVER.set(None);
        OPENED.set(Some(Instant::now()));
        let dark: i32 = sys::dark_theme().0 as i32;
        let _ = DwmSetWindowAttribute(fly, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, 4);
        let start_y = y + (14.0 * scale) as i32;
        let _ = SetWindowPos(fly, Some(HWND_TOPMOST), x, start_y, w, h, SWP_SHOWWINDOW);
        let _ = SetForegroundWindow(fly);
        SetTimer(Some(fly), ANIM, 16, None);
        let _ = InvalidateRect(Some(fly), None, false);
    }
}

fn hide_flyout() {
    unsafe {
        let fly = FLYOUT.get();
        let _ = KillTimer(Some(fly), ANIM);
        let _ = ShowWindow(fly, SW_HIDE);
        HIDDEN_AT.set(Some(Instant::now()));
        OPENED.set(None);
    }
}

fn quit() {
    unsafe {
        let hwnd = MAIN.get();
        let nid = tray_data(hwnd, NIF_ICON);
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        sys::hold_awake(false);
        PostQuitMessage(0);
    }
}

fn do_action(a: Action) {
    match a {
        Action::Login => {
            let on = LOGIN.get();
            if let Err(e) = sys::set_open_at_login(!on) {
                unsafe {
                    let msg: Vec<u16> = format!("Couldn’t change Open at Login.\n\n{e}\0").encode_utf16().collect();
                    MessageBoxW(Some(FLYOUT.get()), PCWSTR(msg.as_ptr()), w!("Peekpot"), MB_OK | MB_ICONWARNING);
                }
            }
            LOGIN.set(sys::open_at_login());
        }
        Action::Awake => {
            with_app(|app| {
                let on = !app.keep_awake;
                app.set_keep_awake(on);
            });
        }
        Action::Quit => quit(),
    }
    unsafe {
        let _ = InvalidateRect(Some(FLYOUT.get()), None, false);
    }
}

fn show_menu() {
    unsafe {
        let hwnd = MAIN.get();
        let Ok(menu) = CreatePopupMenu() else { return };
        let login = sys::open_at_login();
        let awake = with_app(|a| a.keep_awake).unwrap_or(true);
        let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(menu, MF_STRING | check(login), IDM_LOGIN, w!("Open at Login"));
        let _ = AppendMenuW(menu, MF_STRING | check(awake), IDM_AWAKE, w!("Keep PC Awake While Agents Run"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, IDM_QUIT, w!("Quit Peekpot"));
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RIGHTALIGN, p.x, p.y, Some(0), hwnd, None).0 as usize;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match cmd {
            IDM_LOGIN => {
                if let Err(e) = sys::set_open_at_login(!login) {
                    let msg: Vec<u16> = format!("Couldn’t change Open at Login.\n\n{e}\0").encode_utf16().collect();
                    MessageBoxW(Some(hwnd), PCWSTR(msg.as_ptr()), w!("Peekpot"), MB_OK | MB_ICONWARNING);
                }
            }
            IDM_AWAKE => {
                with_app(|a| a.set_keep_awake(!awake));
            }
            IDM_QUIT => quit(),
            _ => {}
        }
    }
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wp.0 == TIMER => {
            refresh();
            LRESULT(0)
        }
        WM_TRAY => {
            match (lp.0 & 0xFFFF) as u32 {
                WM_LBUTTONUP => toggle_flyout(),
                WM_RBUTTONUP => show_menu(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST if wp.0 as u32 == PBT_POWERSETTINGCHANGE => {
            let s = &*(lp.0 as *const POWERBROADCAST_SETTING);
            if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE && s.DataLength >= 1 {
                let off = s.Data[0] == 0;
                with_app(|a| a.display_off = off);
            }
            LRESULT(1)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        m if m == TASKBAR_CREATED.get() && m != 0 => {
            ICON.set((HICON::default(), false, false)); // the old icon handle is gone with the taskbar
            add_tray(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn flyout_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            paint_flyout(hwnd, hdc);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_PRINTCLIENT => {
            paint_flyout(hwnd, HDC(wp.0 as *mut _));
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_TIMER if wp.0 == ANIM => {
            // slide-up while opening, and keep the waves, steam and pulse moving
            if let Some(opened) = OPENED.get() {
                let e = (opened.elapsed().as_secs_f32() / 0.22).min(1.0);
                let ease = 1.0 - (1.0 - e).powi(3);
                let (x, y) = BASE_POS.get();
                let off = ((1.0 - ease) * 14.0 * SCALE.get()) as i32;
                let _ = SetWindowPos(hwnd, None, x, y + off, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !TRACKING.get() {
                let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut tme);
                TRACKING.set(true);
            }
            let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            HOVER.set(hit_test(x, y));
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            TRACKING.set(false);
            HOVER.set(None);
            LRESULT(0)
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            let id = if HOVER.get().is_some() { IDC_HAND } else { IDC_ARROW };
            SetCursor(LoadCursorW(None, id).ok());
            LRESULT(1)
        }
        WM_LBUTTONUP => {
            let (x, y) = ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32);
            if let Some(a) = hit_test(x, y) {
                do_action(a);
            }
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            if IsWindowVisible(hwnd).as_bool() && !PINNED.get() {
                hide_flyout();
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wp.0 == VK_ESCAPE_CODE => {
            hide_flyout();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Which clickable area is under the pointer (client pixels).
fn hit_test(px: f32, py: f32) -> Option<Action> {
    let s = SCALE.get();
    let (x, y) = (px / s, py / s);
    HITS.with(|h| h.borrow().iter().find(|(r, _)| x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]).map(|(_, a)| *a))
}

const VK_ESCAPE_CODE: usize = 0x1B;

unsafe fn paint_flyout(hwnd: HWND, hdc: HDC) {
    let view = with_app(|a| a.view()).unwrap_or_default();
    let awake = with_app(|a| a.keep_awake).unwrap_or(true);
    let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
    SCALE.set(scale);
    let t = OPENED.get().map(|o| o.elapsed().as_secs_f32()).unwrap_or(0.0);
    let st = UiState { t, hover: HOVER.get(), login: LOGIN.get(), awake, opaque: OPAQUE.get() };
    let dark = sys::dark_theme().0;
    // The still layer is cached; only the pot, steam and pulses are redrawn per frame.
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&view, st.hover.map(|a| a as u8), st.login, st.awake, st.opaque, dark, scale.to_bits()).hash(&mut h);
        h.finish()
    };
    let mut frame = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if !matches!(&*c, Some((k, _, _)) if *k == key) {
            let f = render::render_base_frame(&view, &st, dark, scale);
            *c = Some((key, f.pixmap, f.hits));
        }
        let (_, pm, hits) = c.as_ref().unwrap();
        (pm.clone(), hits.clone())
    });
    render::render_overlay(&mut frame.0, &view, &st, dark, scale);
    HITS.with(|h| *h.borrow_mut() = frame.1);
    present(hdc, &frame.0);
}

/// Copies a premultiplied RGBA pixmap to the window, keeping its alpha so the glass shows through.
unsafe fn present(hdc: HDC, pm: &Pixmap) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = w;
    bmi.bmiHeader.biHeight = -h;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else { return };
    let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
    for (d, s) in dst.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = s[3];
    }
    let mem = CreateCompatibleDC(Some(hdc));
    let old = SelectObject(mem, bmp.into());
    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
    SelectObject(mem, old);
    let _ = DeleteDC(mem);
    let _ = DeleteObject(bmp.into());
}
