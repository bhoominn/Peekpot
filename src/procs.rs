//! Processes: which app an agent runs in, and whether its tool call has started a command.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use windows::core::{BOOL, PWSTR};
use windows::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Proc {
    pub ppid: u32,
    pub name: String, // lower-case file name, e.g. "claude.exe"
}

pub struct Processes {
    pub all: HashMap<u32, Proc>,
    /// Claude Code and Codex processes (not the Claude desktop app itself).
    pub claude: Vec<u32>,
    pub codex: Vec<u32>,
}

impl Processes {
    pub fn empty() -> Processes {
        Processes { all: HashMap::new(), claude: vec![], codex: vec![] }
    }

    pub fn snapshot() -> Processes {
        let mut out = Processes::empty();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
            let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut e).is_ok() {
                loop {
                    let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                    let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase();
                    out.all.insert(e.th32ProcessID, Proc { ppid: e.th32ParentProcessID, name });
                    if Process32NextW(snap, &mut e).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        let pids: Vec<u32> = out.all.keys().copied().collect();
        for pid in pids {
            let name = out.all[&pid].name.clone();
            if name.starts_with("codex") && name.ends_with(".exe") && !name.contains("sandbox") {
                out.codex.push(pid);
            } else if name == "claude.exe" || name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                if is_claude_code(&executable_path(pid)) {
                    out.claude.push(pid);
                }
            }
        }
        out.claude.sort();
        out.codex.sort();
        out
    }

    /// Did `pid` start a child process at or after `t` (unix seconds)?
    pub fn has_child(&self, pid: u32, t: f64) -> bool {
        self.all.iter().any(|(&c, p)| p.ppid == pid && process_start(c).is_some_and(|s| s >= t))
    }

    /// The apps an agent runs in: the first process up each agent's parent chain that owns a window
    /// (Claude, the Codex app, or the terminal you started it from), plus the whole chain.
    pub fn agent_apps(&self) -> AgentApps {
        let windowed = windowed_pids();
        let mut apps = AgentApps::default();
        for &a in self.claude.iter().chain(self.codex.iter()) {
            let mut p = a;
            let mut found = false;
            for _ in 0..64 {
                if p <= 4 {
                    break;
                }
                let Some(proc) = self.all.get(&p) else { break };
                if proc.name == "explorer.exe" {
                    break; // everything launched from the desktop has explorer up its chain
                }
                apps.chain.insert(p);
                if !found && windowed.contains(&p) {
                    apps.hosts.insert(p);
                    found = true;
                }
                p = proc.ppid;
            }
        }
        apps
    }

    pub fn name_of(&self, pid: u32) -> Option<&str> {
        self.all.get(&pid).map(|p| p.name.as_str())
    }
}

#[derive(Default)]
pub struct AgentApps {
    pub hosts: HashSet<u32>,
    pub chain: HashSet<u32>,
}

impl AgentApps {
    /// Is `pid` (the foreground window's process) an app an agent runs in?
    pub fn contains(&self, pid: u32, procs: &Processes) -> bool {
        if self.hosts.contains(&pid) {
            return true;
        }
        // A classic console window belongs to conhost.exe, which is a child of the console's shell.
        match procs.all.get(&pid) {
            Some(p) if p.name == "conhost.exe" || p.name == "openconsole.exe" => self.chain.contains(&p.ppid),
            _ => false,
        }
    }
}

/// The Claude desktop app is also called claude.exe; Claude Code isn't inside WindowsApps or AnthropicClaude.
fn is_claude_code(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let p = path.to_lowercase().replace('/', "\\");
    if p.contains("\\windowsapps\\") || p.contains("\\anthropicclaude\\") {
        return false;
    }
    p.ends_with("\\claude.exe") || p.contains("\\claude\\versions\\")
}

pub fn normalize_path(p: &str) -> String {
    let p = p.strip_prefix("\\\\?\\").unwrap_or(p);
    p.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

pub fn executable_path(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if ok { String::from_utf16_lossy(&buf[..len as usize]) } else { String::new() }
    }
}

/// When the process started, in unix seconds.
pub fn process_start(pid: u32) -> Option<f64> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut c, mut x, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let ok = GetProcessTimes(h, &mut c, &mut x, &mut k, &mut u).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        let ticks = ((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64; // 100 ns since 1601
        Some(ticks as f64 / 1e7 - 11_644_473_600.0)
    }
}

/// The folder a process is in, read from its own process block (64-bit processes of the same user).
pub fn working_directory(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid).ok()?;
        let r = read_cwd(h);
        let _ = CloseHandle(h);
        r
    }
}

unsafe fn read_cwd(h: HANDLE) -> Option<String> {
    let mut pbi = PROCESS_BASIC_INFORMATION::default();
    let mut ret = 0u32;
    let st = NtQueryInformationProcess(
        h,
        PROCESSINFOCLASS(0), // ProcessBasicInformation
        &mut pbi as *mut _ as *mut c_void,
        std::mem::size_of::<PROCESS_BASIC_INFORMATION>() as u32,
        &mut ret,
    );
    if st.0 != 0 || pbi.PebBaseAddress.is_null() {
        return None;
    }
    let read = |addr: usize, buf: *mut c_void, n: usize| -> bool {
        let mut got = 0usize;
        ReadProcessMemory(h, addr as *const c_void, buf, n, Some(&mut got)).is_ok() && got == n
    };
    // PEB.ProcessParameters is at +0x20; RTL_USER_PROCESS_PARAMETERS.CurrentDirectory.DosPath (a UNICODE_STRING) at +0x38.
    let mut params = 0usize;
    if !read(pbi.PebBaseAddress as usize + 0x20, &mut params as *mut _ as *mut c_void, 8) || params == 0 {
        return None;
    }
    let mut len = 0u16;
    let mut buffer = 0usize;
    if !read(params + 0x38, &mut len as *mut _ as *mut c_void, 2) || !read(params + 0x40, &mut buffer as *mut _ as *mut c_void, 8) {
        return None;
    }
    if len == 0 || buffer == 0 || len > 2 * 4096 {
        return None;
    }
    let mut chars = vec![0u16; len as usize / 2];
    if !read(buffer, chars.as_mut_ptr() as *mut c_void, len as usize) {
        return None;
    }
    Some(String::from_utf16_lossy(&chars))
}

/// Processes that own a visible top-level window.
fn windowed_pids() -> HashSet<u32> {
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let set = &mut *(lparam.0 as *mut HashSet<u32>);
        if IsWindowVisible(hwnd).as_bool()
            && GetWindow(hwnd, GW_OWNER).map(|o| o.0.is_null()).unwrap_or(true)
            && (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0) == 0
        {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != 0 {
                set.insert(pid);
            }
        }
        BOOL(1)
    }
    let mut set = HashSet::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut set as *mut _ as isize));
    }
    set
}
