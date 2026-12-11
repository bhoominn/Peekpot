//! The Windows side: input idle time, locked screen, front window, keep-awake, open at login, console output.

use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Console::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;
use winreg::enums::*;
use winreg::RegKey;

/// Seconds since the last keyboard or mouse input. A number only, never what was typed.
pub fn idle_seconds() -> f64 {
    unsafe {
        let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        if !GetLastInputInfo(&mut info).as_bool() {
            return 0.0;
        }
        GetTickCount().wrapping_sub(info.dwTime) as f64 / 1000.0
    }
}

/// The lock screen runs on a secure desktop, which a normal program can't open.
pub fn screen_locked() -> bool {
    unsafe {
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(0x0100)) {
            Ok(d) => {
                let _ = CloseDesktop(d);
                false
            }
            Err(_) => true,
        }
    }
}

/// The process that owns the window in front.
pub fn foreground_pid() -> Option<u32> {
    unsafe {
        let h = GetForegroundWindow();
        if h.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

/// Asks Windows not to sleep from idleness. The screen can still turn off and lock, and the request
/// ends with the turn (or when the app quits). Must be called from the same thread each time.
pub fn hold_awake(on: bool) {
    unsafe {
        let flags = if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
        SetThreadExecutionState(flags);
    }
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

pub fn open_at_login() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>(crate::store::APP_NAME))
        .is_ok()
}

pub fn set_open_at_login(on: bool) -> std::io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
    if on {
        let exe = std::env::current_exe()?;
        key.set_value(crate::store::APP_NAME, &format!("\"{}\"", exe.display()))
    } else {
        match key.delete_value(crate::store::APP_NAME) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }
}

/// Windows light or dark: (apps, taskbar). True means dark.
pub fn dark_theme() -> (bool, bool) {
    let k = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let get = |name: &str| k.as_ref().ok().and_then(|k| k.get_value::<u32, _>(name).ok()).map(|v| v == 0);
    let apps = get("AppsUseLightTheme").unwrap_or(false);
    (apps, get("SystemUsesLightTheme").unwrap_or(apps))
}

/// The app has no console of its own. For --now and --trace, print into the one it was started from.
pub fn attach_console() {
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        if matches!(out, Ok(h) if !h.is_invalid() && !h.0.is_null()) {
            return; // already redirected to a file or pipe, or has a console
        }
        if AttachConsole(ATTACH_PARENT_PROCESS).is_ok() {
            if let Ok(h) = CreateFileW(
                w!("CONOUT$"),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            ) {
                let _ = SetStdHandle(STD_OUTPUT_HANDLE, h);
                let _ = SetStdHandle(STD_ERROR_HANDLE, h);
            }
        }
    }
}
