//! Utilities in the spirit of the classic Windows power tools, done natively:
//! closing TCP connections (TCPView), the top-level window list with "not responding"
//! detection, "who is using this file?" through the Restart Manager and a DLL search
//! (Process Explorer's find), standby/modified list and working-set trimming (RAMMap), and
//! crash / unexpected-shutdown history (BlueScreenView, Reliability Monitor).

#![allow(clippy::missing_safety_doc)]

use crate::util::{self, from_wide, wide};
use std::ffi::c_void;

// ---------------------------------------------------------------- TCP connections

#[repr(C)]
struct TcpRow {
    state: u32,
    local_addr: u32,
    local_port: u32,
    remote_addr: u32,
    remote_port: u32,
}

#[link(name = "iphlpapi")]
extern "system" {
    fn SetTcpEntry(row: *const TcpRow) -> u32;
}

/// Close an IPv4 TCP connection (needs administrator rights). Values as stored in the table.
pub fn close_tcp(raw: (u32, u32, u32, u32)) -> Result<(), String> {
    let row = TcpRow { state: 12, local_addr: raw.0, local_port: raw.1, remote_addr: raw.2, remote_port: raw.3 };
    match unsafe { SetTcpEntry(&row) } {
        0 => Ok(()),
        5 | 317 => Err("Windows refused: closing connections needs the Admin view (administrator rights).".into()),
        e => Err(format!("Windows error {e} while closing the connection")),
    }
}

// ---------------------------------------------------------------- windows

#[derive(Clone, Debug)]
pub struct WinInfo {
    pub hwnd: isize,
    pub title: String,
    pub class: String,
    pub pid: u32,
    pub visible: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub hung: bool,
    pub owned: bool,
    pub rect: (i32, i32, i32, i32),
}

/// Every top-level window with its process, state and size.
pub fn windows() -> Vec<WinInfo> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindow, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsHungAppWindow, IsIconic,
        IsWindowVisible, IsZoomed, GW_OWNER,
    };
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> i32 {
        let out = &mut *(l as *mut Vec<WinInfo>);
        let n = GetWindowTextLengthW(h);
        let mut title = vec![0u16; (n.max(0) + 2) as usize];
        let got = GetWindowTextW(h, title.as_mut_ptr(), title.len() as i32);
        let mut class = vec![0u16; 256];
        let cl = GetClassNameW(h, class.as_mut_ptr(), class.len() as i32);
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &mut pid);
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(h, &mut r);
        out.push(WinInfo {
            hwnd: h as isize,
            title: from_wide(&title[..got.max(0) as usize]),
            class: from_wide(&class[..cl.max(0) as usize]),
            pid,
            visible: IsWindowVisible(h) != 0,
            minimized: IsIconic(h) != 0,
            maximized: IsZoomed(h) != 0,
            hung: IsHungAppWindow(h) != 0,
            owned: !GetWindow(h, GW_OWNER).is_null(),
            rect: (r.left, r.top, r.right - r.left, r.bottom - r.top),
        });
        1
    }
    let mut v: Vec<WinInfo> = vec![];
    unsafe { EnumWindows(Some(cb), &mut v as *mut _ as LPARAM) };
    v
}

/// The window the person is using right now (for "pick a window").
pub fn foreground_window() -> isize {
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() as isize }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinAction {
    Activate,
    Minimize,
    Maximize,
    Restore,
    Close,
}

pub fn window_action(hwnd: isize, a: WinAction) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow, PostMessageW, SetForegroundWindow, ShowWindow, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, WM_CLOSE};
    let h = hwnd as *mut c_void;
    unsafe {
        if IsWindow(h) == 0 {
            return Err("That window no longer exists.".into());
        }
        match a {
            WinAction::Activate => {
                if IsIconic(h) != 0 {
                    ShowWindow(h, SW_RESTORE);
                }
                if SetForegroundWindow(h) == 0 {
                    return Err("Windows did not allow bringing it to the front.".into());
                }
            }
            WinAction::Minimize => {
                ShowWindow(h, SW_MINIMIZE);
            }
            WinAction::Maximize => {
                ShowWindow(h, SW_MAXIMIZE);
            }
            WinAction::Restore => {
                ShowWindow(h, SW_RESTORE);
            }
            WinAction::Close => {
                if PostMessageW(h, WM_CLOSE, 0, 0) == 0 {
                    return Err("Could not ask the window to close.".into());
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- who is using a file

#[repr(C)]
#[derive(Clone, Copy)]
struct RmUniqueProcess {
    pid: u32,
    start_low: u32,
    start_high: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RmProcessInfo {
    process: RmUniqueProcess,
    app_name: [u16; 256],
    service_short_name: [u16; 64],
    app_type: i32,
    app_status: u32,
    ts_session_id: u32,
    restartable: i32,
}

#[link(name = "rstrtmgr")]
extern "system" {
    fn RmStartSession(session: *mut u32, flags: u32, key: *mut u16) -> u32;
    fn RmRegisterResources(session: u32, nfiles: u32, files: *const *const u16, napps: u32, apps: *const RmUniqueProcess, nsvc: u32, svcs: *const *const u16) -> u32;
    fn RmGetList(session: u32, needed: *mut u32, count: *mut u32, info: *mut RmProcessInfo, reasons: *mut u32) -> u32;
    fn RmEndSession(session: u32) -> u32;
}

#[derive(Clone, Debug)]
pub struct Locker {
    pub pid: u32,
    pub app: String,
    pub service: String,
    pub kind: &'static str,
    pub restartable: bool,
}

fn app_type(t: i32) -> &'static str {
    match t {
        1 => "Window app",
        2 => "Other app",
        3 => "Service",
        4 => "Explorer",
        5 => "Console app",
        1000 => "Critical (Windows)",
        _ => "Unknown",
    }
}

/// Files to check for a path: the file itself, or up to `max` files inside a folder.
pub fn files_for(path: &str, max: usize) -> Vec<String> {
    let p = std::path::Path::new(path.trim().trim_matches('"'));
    if p.is_file() {
        return vec![p.to_string_lossy().to_string()];
    }
    let mut out = vec![];
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let ep = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(ep),
                Ok(t) if t.is_file() => out.push(ep.to_string_lossy().to_string()),
                _ => {}
            }
            if out.len() >= max {
                return out;
            }
        }
    }
    out
}

/// The processes that have any of these files open (Windows Restart Manager).
pub fn who_locks(files: &[String]) -> Result<Vec<Locker>, String> {
    if files.is_empty() {
        return Err("No files found at that path.".into());
    }
    unsafe {
        let mut session = 0u32;
        let mut key = [0u16; 64];
        let r = RmStartSession(&mut session, 0, key.as_mut_ptr());
        if r != 0 {
            return Err(format!("Restart Manager could not start (error {r})"));
        }
        let wides: Vec<Vec<u16>> = files.iter().map(|f| wide(f)).collect();
        let ptrs: Vec<*const u16> = wides.iter().map(|w| w.as_ptr()).collect();
        let mut result = Ok(vec![]);
        for chunk in ptrs.chunks(500) {
            let r = RmRegisterResources(session, chunk.len() as u32, chunk.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null());
            if r != 0 {
                result = Err(format!("Restart Manager could not register the files (error {r})"));
                break;
            }
        }
        if result.is_ok() {
            let mut needed = 0u32;
            let mut count = 0u32;
            let mut reasons = 0u32;
            let mut list: Vec<RmProcessInfo> = vec![];
            for _ in 0..4 {
                count = list.len() as u32;
                let r = RmGetList(session, &mut needed, &mut count, if list.is_empty() { std::ptr::null_mut() } else { list.as_mut_ptr() }, &mut reasons);
                if r == 0 {
                    break;
                }
                if r == 234 {
                    list = vec![std::mem::zeroed(); needed as usize + 4];
                    continue;
                }
                result = Err(format!("Restart Manager could not list the processes (error {r})"));
                break;
            }
            if result.is_ok() {
                let n = (count as usize).min(list.len());
                result = Ok(list[..n]
                    .iter()
                    .map(|i| Locker {
                        pid: i.process.pid,
                        app: from_wide(&i.app_name),
                        service: from_wide(&i.service_short_name),
                        kind: app_type(i.app_type),
                        restartable: i.restartable != 0,
                    })
                    .collect());
            }
        }
        RmEndSession(session);
        result
    }
}

/// Processes that have loaded a DLL (or any module) whose name or path contains `query`.
pub fn find_module(pids: &[(u32, String)], query: &str) -> Vec<(u32, String, String)> {
    let q = query.trim().to_lowercase();
    let mut out = vec![];
    if q.is_empty() {
        return out;
    }
    for (pid, name) in pids {
        if *pid <= 4 {
            continue;
        }
        if let Ok(mods) = crate::sys::modules(*pid) {
            for m in mods {
                if m.name.to_lowercase().contains(&q) || m.path.to_lowercase().contains(&q) {
                    out.push((*pid, name.clone(), m.path.clone()));
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------- memory lists

#[link(name = "ntdll")]
extern "system" {
    fn NtSetSystemInformation(class: u32, info: *mut c_void, len: u32) -> i32;
}

fn enable_privilege(name: &str) -> bool {
    use windows_sys::Win32::Security::{AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, TOKEN_PRIVILEGES};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut tok = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), 0x0020 | 0x0008, &mut tok) == 0 {
            return false;
        }
        let tok = crate::sys::Handle(tok);
        let mut luid = std::mem::zeroed();
        let n = wide(name);
        if LookupPrivilegeValueW(std::ptr::null(), n.as_ptr(), &mut luid) == 0 {
            return false;
        }
        let tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: 2 }] };
        AdjustTokenPrivileges(tok.0, 0, &tp, 0, std::ptr::null_mut(), std::ptr::null_mut()) != 0 && std::io::Error::last_os_error().raw_os_error() != Some(1300)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemCommand {
    /// Write the modified page list to disk.
    FlushModified,
    /// Drop cached (standby) pages; they are read again from disk when needed.
    PurgeStandby,
}

/// Run a memory-list command (needs administrator rights).
pub fn memory_command(c: MemCommand) -> Result<(), String> {
    if !enable_privilege("SeProfileSingleProcessPrivilege") {
        return Err("This needs the Admin view (administrator rights).".into());
    }
    let mut cmd: i32 = match c {
        MemCommand::FlushModified => 3,
        MemCommand::PurgeStandby => 4,
    };
    let st = unsafe { NtSetSystemInformation(80, &mut cmd as *mut i32 as *mut c_void, 4) };
    if st == 0 {
        Ok(())
    } else {
        Err(format!("Windows refused (status 0x{:08X}).", st as u32))
    }
}

/// Ask every process we may touch to give back memory it isn't using right now.
/// Returns (trimmed, skipped).
pub fn trim_working_sets(pids: &[u32]) -> (usize, usize) {
    use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
    let mut ok = 0;
    let mut skipped = 0;
    for &pid in pids {
        if pid <= 4 {
            continue;
        }
        match crate::sys::open_process(pid, crate::sys::PROCESS_QUERY_LIMITED_INFORMATION | 0x0100) {
            Some(h) if unsafe { K32EmptyWorkingSet(h.0) } != 0 => ok += 1,
            _ => skipped += 1,
        }
    }
    (ok, skipped)
}

// ---------------------------------------------------------------- crashes and reliability

/// Blue screens, unexpected restarts/shutdowns, app crashes and hangs from the event logs.
pub fn crash_events(days: u32) -> Result<Vec<serde_json::Value>, String> {
    util::ps_json(&format!(
        r#"$since=(Get-Date).AddDays(-{days})
$out=@()
$sys=@(Get-WinEvent -FilterHashtable @{{LogName='System';Id=41,1001,6008;StartTime=$since}} -EA SilentlyContinue | ?{{ $_.Id -ne 1001 -or $_.ProviderName -like '*WER-SystemErrorReporting*' }})
$app=@(Get-WinEvent -FilterHashtable @{{LogName='Application';Id=1000,1002;StartTime=$since}} -MaxEvents 600 -EA SilentlyContinue | ?{{ ($_.Id -eq 1000 -and $_.ProviderName -eq 'Application Error') -or ($_.Id -eq 1002 -and $_.ProviderName -eq 'Application Hang') }})
foreach($e in ($sys+$app)){{
  $kind=switch($e.Id){{ 41 {{'Unexpected restart'}} 1001 {{'Blue screen'}} 6008 {{'Unexpected shutdown'}} 1000 {{'App crash'}} 1002 {{'App hang'}} default {{'Other'}} }}
  $p=$e.Properties; $appn=''; $mod=''; $code=''
  if($e.Id -eq 1000 -and $p.Count -ge 7){{ $appn=[string]$p[0].Value; $mod=[string]$p[3].Value; $code=[string]$p[6].Value }}
  elseif($e.Id -eq 1002 -and $p.Count -ge 1){{ $appn=[string]$p[0].Value }}
  $m=$e.Message; if($m){{ $m=($m -split "`n")[0].Trim(); if($m.Length -gt 300){{ $m=$m.Substring(0,300) }} }}
  $out+=[pscustomobject]@{{Time=$e.TimeCreated.ToString('yyyy-MM-dd HH:mm:ss');Unix=[int64](($e.TimeCreated.ToUniversalTime()-[datetime]'1970-01-01').TotalSeconds);Kind=$kind;App=$appn;Module=$mod;Code=$code;Source=$e.ProviderName;Id=$e.Id;Message=$m}}
}}
$out | Sort-Object Unix -Descending"#
    ))
}

/// Windows' own stability index (1–10), one value per day, when Reliability Monitor data exists.
pub fn stability_index() -> Result<Vec<serde_json::Value>, String> {
    util::ps_json(
        r#"try { Get-CimInstance Win32_ReliabilityStabilityMetrics -EA Stop | Sort-Object TimeGenerated | Group-Object { $_.TimeGenerated.ToString('yyyy-MM-dd') } | %{ $l=$_.Group[-1]; [pscustomobject]@{Day=$_.Name;Index=[math]::Round([double]$l.SystemStabilityIndex,2)} } | Select-Object -Last 30 } catch { }"#,
    )
}

#[derive(Clone, Debug)]
pub struct DumpFile {
    pub path: String,
    pub size: u64,
    pub modified: i64,
}

/// Crash dump files Windows wrote (minidumps and the full memory dump).
pub fn dump_files() -> Vec<DumpFile> {
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let mut out = vec![];
    let mut push = |p: std::path::PathBuf| {
        if let Ok(m) = std::fs::metadata(&p) {
            let modified = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            out.push(DumpFile { path: p.to_string_lossy().to_string(), size: m.len(), modified });
        }
    };
    if let Ok(rd) = std::fs::read_dir(std::path::Path::new(&win).join("Minidump")) {
        for e in rd.flatten() {
            push(e.path());
        }
    }
    let full = std::path::Path::new(&win).join("MEMORY.DMP");
    if full.exists() {
        push(full);
    }
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    out
}
