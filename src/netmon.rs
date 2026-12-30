//! Network monitor: who talks to whom, in which direction and how much.
//!
//! Once a second the socket tables are merged with byte counts from a private real-time
//! ETW session (Kernel-Network for traffic, DNS-Client for name lookups, TCPIP for the reasons
//! connections fail). The session needs
//! administrator rights; without it the monitor still lists connections and directions,
//! but no traffic. Only sizes and addresses are read, never the content of the traffic.

use crate::collector::Shared;
use crate::etw::props_buffer;
use crate::netinfo::{self, Firewall, Path, Verdict};
use crate::sys;
use crate::util::{self, wide, Ring};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::core::GUID;
use windows_sys::Win32::System::Diagnostics::Etw::*;

const KERNEL_NETWORK: u128 = 0x7dd42a49_5329_4832_8dfd_43d979153a88;
const DNS_CLIENT: u128 = 0x1c95126e_7eea_49a9_a3fe_a378b03ddb4d;
const TCPIP: u128 = 0x2f07e2ee_15db_40f1_90ef_9d7ba282188a;
/// TCPIP events read: connect failed, aborted here, three timeouts, reset by the other side.
const TCPIP_IDS: [u16; 6] = [1034, 1039, 1046, 1047, 1048, 1184];
const SESSION_PREFIX: &str = "AdvancedTaskManager-Net-";
/// How long a closed connection stays in the list, and an idle UDP peer.
const KEEP_SECS: i64 = 60;
const LOG_MAX: usize = 3000;
const HIST: usize = 300;
const PEERS_MAX: usize = 5000;

// ---------------------------------------------------------------- trace session

/// One conversation as the kernel reports it. For most events `a` is the local side, but
/// received datagrams can have it the other way round; see `orient`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RawKey {
    pid: u32,
    tcp: bool,
    a: SocketAddr,
    b: SocketAddr,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Count {
    rx: u64,
    tx: u64,
    retrans: u32,
    connected: bool,
    accepted: bool,
    closed: bool,
}

#[derive(Default)]
struct Sink {
    flows: HashMap<RawKey, Count>,
    /// TCPIP events arrive, so failures come with their reason.
    reasons: bool,
    fails: Vec<Fail>,
    /// Why connections ended: (local, remote, reason).
    ends: Vec<(SocketAddr, SocketAddr, &'static str)>,
    lookups: Vec<Lookup>,
}

/// A TCP connection that could not be made.
#[derive(Clone, Debug)]
struct Fail {
    pid: u32,
    ends: Option<(SocketAddr, SocketAddr)>,
    note: String,
}

/// A finished name lookup.
#[derive(Clone, Debug)]
pub struct Lookup {
    pub time: i64,
    pub pid: u32,
    /// Filled in from the process list.
    pub process: String,
    pub host: String,
    pub kind: u32,
    pub status: u32,
    pub ips: Vec<IpAddr>,
}

impl Lookup {
    pub fn kind_name(&self) -> String {
        match self.kind {
            1 => "A".into(),
            5 => "CNAME".into(),
            12 => "PTR".into(),
            15 => "MX".into(),
            16 => "TXT".into(),
            28 => "AAAA".into(),
            33 => "SRV".into(),
            65 => "HTTPS".into(),
            255 => "ANY".into(),
            k => k.to_string(),
        }
    }
    pub fn result(&self) -> String {
        match self.status {
            0 => "OK".into(),
            1460 => "Timed out".into(),
            9002 => "Server failure".into(),
            9003 => "Name doesn't exist".into(),
            9005 => "Refused".into(),
            9501 | 9701 => "No such record".into(),
            c => format!("Windows code {c}"),
        }
    }
}

struct Session {
    sink: Arc<Mutex<Sink>>,
    handle: CONTROLTRACE_HANDLE,
    trace: PROCESSTRACE_HANDLE,
    name: Vec<u16>,
    ctx: *const Mutex<Sink>,
    worker: Option<std::thread::JoinHandle<()>>,
}

// The raw pointer is only the reference handed to the callback; it is released in Drop.
unsafe impl Send for Session {}

fn session_name(pid: u32) -> Vec<u16> {
    wide(&format!("{SESSION_PREFIX}{pid}"))
}

unsafe fn stop_named(name: &[u16]) {
    let mut b = props_buffer(name);
    ControlTraceW(CONTROLTRACE_HANDLE { Value: 0 }, name.as_ptr(), b.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES, EVENT_TRACE_CONTROL_STOP);
}

/// Stop this process's trace session, for exits that skip destructors.
pub fn stop_own_session() {
    unsafe { stop_named(&session_name(std::process::id())) }
}

fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return GetLastError() == 5; // exists, but access denied
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code);
        CloseHandle(h);
        ok == 0 || code == 259
    }
}

/// Trace sessions outlive a crashed owner; stop ours whose process is gone.
fn stop_orphans() {
    const N: usize = 64;
    const EXTRA: usize = 2048; // room for the session and file names
    let base = std::mem::size_of::<EVENT_TRACE_PROPERTIES>();
    let words = (base + EXTRA * 2) / 8 + 1;
    let mut bufs: Vec<Vec<u64>> = (0..N).map(|_| vec![0u64; words]).collect();
    let mut ptrs: Vec<*mut EVENT_TRACE_PROPERTIES> = vec![];
    for b in &mut bufs {
        let p = b.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
        unsafe {
            (*p).Wnode.BufferSize = (words * 8) as u32;
            (*p).LoggerNameOffset = base as u32;
            (*p).LogFileNameOffset = (base + EXTRA) as u32;
        }
        ptrs.push(p);
    }
    let mut n = 0u32;
    unsafe {
        let r = QueryAllTracesW(ptrs.as_mut_ptr(), N as u32, &mut n);
        if r != 0 && r != 234 {
            return;
        }
        for p in ptrs.iter().take((n as usize).min(N)) {
            let name = util::from_wide_ptr((*p as *const u8).add(base) as *const u16);
            if let Some(pid) = name.strip_prefix(SESSION_PREFIX).and_then(|x| x.parse::<u32>().ok()) {
                if pid != std::process::id() && !process_alive(pid) {
                    stop_named(&wide(&name));
                }
            }
        }
    }
}

/// TCPIP is a chatty source, so Windows is asked for the few events used here only.
unsafe fn enable_tcpip(handle: CONTROLTRACE_HANDLE) -> u32 {
    #[repr(C)]
    struct Ids {
        filter_in: u8,
        reserved: u8,
        count: u16,
        ids: [u16; TCPIP_IDS.len()],
    }
    let ids = Ids { filter_in: 1, reserved: 0, count: TCPIP_IDS.len() as u16, ids: TCPIP_IDS };
    let mut desc = EVENT_FILTER_DESCRIPTOR { Ptr: &ids as *const _ as u64, Size: std::mem::size_of::<Ids>() as u32, Type: EVENT_FILTER_TYPE_EVENT_ID };
    let mut params: ENABLE_TRACE_PARAMETERS = std::mem::zeroed();
    params.Version = ENABLE_TRACE_PARAMETERS_VERSION_2;
    params.EnableFilterDesc = &mut desc;
    params.FilterDescCount = 1;
    EnableTraceEx2(handle, &GUID::from_u128(TCPIP), 1, 4, 0x80, 0, 0, &params)
}

fn start_session() -> Result<Session, String> {
    stop_orphans();
    let name = session_name(std::process::id());
    unsafe {
        stop_named(&name);
        let mut b = props_buffer(&name);
        let mut handle = CONTROLTRACE_HANDLE { Value: 0 };
        let r = StartTraceW(&mut handle, name.as_ptr(), b.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES);
        if r != 0 {
            return Err(if r == 5 { "Windows refused the trace: administrator rights are needed".into() } else { format!("Could not start the network trace (error {r})") });
        }
        // Some accounts may create a session but not read this source, so check it on its own.
        let r = EnableTraceEx2(handle, &GUID::from_u128(KERNEL_NETWORK), 1, 4, 0x30, 0, 0, std::ptr::null());
        if r != 0 {
            stop_named(&name);
            return Err(if r == 5 { "Windows refused the network events: administrator rights are needed".into() } else { format!("Could not read network events (error {r})") });
        }
        // Host names are a bonus: traffic works without them.
        EnableTraceEx2(handle, &GUID::from_u128(DNS_CLIENT), 1, 4, u64::MAX, 0, 0, std::ptr::null());
        let reasons = enable_tcpip(handle) == 0;
        let sink = Arc::new(Mutex::new(Sink { reasons, ..Default::default() }));
        let ctx = Arc::into_raw(sink.clone());
        let mut logfile: EVENT_TRACE_LOGFILEW = std::mem::zeroed();
        let mut name_mut = name.clone();
        logfile.LoggerName = name_mut.as_mut_ptr();
        logfile.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(callback);
        logfile.Context = ctx as *mut c_void;
        let trace = OpenTraceW(&mut logfile);
        if trace.Value == u64::MAX {
            stop_named(&name);
            drop(Arc::from_raw(ctx));
            return Err("Could not open the network trace".into());
        }
        let th = trace.Value;
        let worker = std::thread::spawn(move || {
            let h = PROCESSTRACE_HANDLE { Value: th };
            ProcessTrace(&h, 1, std::ptr::null(), std::ptr::null());
        });
        Ok(Session { sink, handle, trace, name, ctx, worker: Some(worker) })
    }
}

impl Session {
    /// Events Windows dropped because they came faster than they were read.
    fn lost(&self) -> u32 {
        unsafe {
            let mut b = props_buffer(&self.name);
            let p = b.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
            if ControlTraceW(self.handle, self.name.as_ptr(), p, EVENT_TRACE_CONTROL_QUERY) == 0 {
                (*p).EventsLost.saturating_add((*p).RealTimeBuffersLost)
            } else {
                0
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            // By handle: a newer session may already have the name.
            let mut b = props_buffer(&self.name);
            ControlTraceW(self.handle, std::ptr::null(), b.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES, EVENT_TRACE_CONTROL_STOP);
            CloseTrace(self.trace);
            // No callback runs once ProcessTrace has returned, so the reference can go.
            if let Some(w) = self.worker.take() {
                let _ = w.join();
            }
            drop(Arc::from_raw(self.ctx));
        }
    }
}

unsafe extern "system" fn callback(rec: *mut EVENT_RECORD) {
    let r = &*rec;
    if r.UserContext.is_null() || r.UserData.is_null() {
        return;
    }
    let data = std::slice::from_raw_parts(r.UserData as *const u8, r.UserDataLength as usize);
    let id = r.EventHeader.EventDescriptor.Id;
    let sink = &*(r.UserContext as *const Mutex<Sink>);
    let source = r.EventHeader.ProviderId.data1;
    if source == (DNS_CLIENT >> 96) as u32 {
        if id == 3008 {
            if let (Some(mut l), Ok(mut s)) = (parse_dns(data), sink.lock()) {
                l.pid = r.EventHeader.ProcessId;
                l.time = util::filetime_to_unix(r.EventHeader.TimeStamp);
                if s.lookups.len() < 5000 {
                    s.lookups.push(l);
                }
            }
        }
        return;
    }
    if source == (TCPIP >> 96) as u32 {
        if let (Some(e), Ok(mut s)) = (parse_tcpip(id, data), sink.lock()) {
            match e {
                TcpEvent::Failed(f) if s.fails.len() < 5000 => s.fails.push(f),
                TcpEvent::Ended(l, r, why) if s.ends.len() < 20_000 => s.ends.push((l, r, why)),
                _ => {}
            }
        }
        return;
    }
    if id == 17 {
        if let (Some(code), Ok(mut s)) = (data.get(2..4), sink.lock()) {
            // the TCPIP source reports the same failure with addresses and reason
            if !s.reasons && s.fails.len() < 1000 {
                let code = u16::from_le_bytes([code[0], code[1]]);
                s.fails.push(Fail { pid: r.EventHeader.ProcessId, ends: None, note: format!("Connection attempt failed (Windows code {code})") });
            }
        }
        return;
    }
    if let (Some((key, c)), Ok(mut s)) = (parse_net(id, data), sink.lock()) {
        let e = s.flows.entry(key).or_default();
        e.rx += c.rx;
        e.tx += c.tx;
        e.retrans += c.retrans;
        e.connected |= c.connected;
        e.accepted |= c.accepted;
        e.closed |= c.closed;
    }
}

/// Decode a Kernel-Network event. Layout: PID u32, size u32, daddr, saddr (4 or 16 bytes
/// each), dport u16, sport u16; addresses and ports in network byte order.
fn parse_net(id: u16, d: &[u8]) -> Option<(RawKey, Count)> {
    let (tcp, v6) = match id {
        10..=15 => (true, false),
        26..=31 => (true, true),
        42 | 43 => (false, false),
        58 | 59 => (false, true),
        _ => return None, // 18 and 34 repeat bytes already counted as received
    };
    let u32le = |o: usize| d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let port = |o: usize| d.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let ip = |o: usize| -> Option<IpAddr> {
        if v6 {
            let b: [u8; 16] = d.get(o..o + 16)?.try_into().ok()?;
            Some(Ipv6Addr::from(b).to_canonical())
        } else {
            let b: [u8; 4] = d.get(o..o + 4)?.try_into().ok()?;
            Some(Ipv4Addr::from(b).into())
        }
    };
    let n = if v6 { 16 } else { 4 };
    let (pid, size) = (u32le(0)?, u32le(4)? as u64);
    let (daddr, saddr) = (ip(8)?, ip(8 + n)?);
    let (dport, sport) = (port(8 + 2 * n)?, port(10 + 2 * n)?);
    let mut c = Count::default();
    match id {
        10 | 26 | 42 | 58 => c.tx = size,
        11 | 27 | 43 | 59 => c.rx = size,
        12 | 28 => c.connected = true,
        13 | 29 => c.closed = true,
        14 | 30 => c.retrans = 1,
        _ => c.accepted = true,
    }
    Some((RawKey { pid, tcp, a: SocketAddr::new(saddr, sport), b: SocketAddr::new(daddr, dport) }, c))
}

/// DNS-Client event 3008: name, type u32, options u64, status u32, results
/// ("1.2.3.4;::ffff:5.6.7.8;type: 5 alias;").
fn parse_dns(d: &[u8]) -> Option<Lookup> {
    fn text(d: &[u8]) -> (String, usize) {
        let w: Vec<u16> = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        (String::from_utf16_lossy(&w), w.len() * 2 + 2)
    }
    let (host, used) = text(d);
    let (kind, status) = (u32_at(d, used)?, u32_at(d, used + 12)?);
    let (results, _) = text(d.get(used + 16..)?);
    let ips = results.split(';').filter_map(|p| p.trim().parse::<IpAddr>().ok()).map(|i| i.to_canonical()).collect();
    (!host.is_empty()).then_some(Lookup { time: 0, pid: 0, process: String::new(), host, kind, status, ips })
}

fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

enum TcpEvent {
    Failed(Fail),
    Ended(SocketAddr, SocketAddr, &'static str),
}

/// TCPIP events: (pointer in 1184 only) length u32, local sockaddr, length u32, remote
/// sockaddr, status u32, PID u32.
fn parse_tcpip(id: u16, d: &[u8]) -> Option<TcpEvent> {
    fn addr(d: &[u8], o: &mut usize) -> Option<SocketAddr> {
        let n = u32_at(d, *o)? as usize;
        let a = d.get(*o + 4..(*o + 4).checked_add(n)?)?;
        *o += 4 + n;
        let port = u16::from_be_bytes([*a.get(2)?, *a.get(3)?]);
        let ip: IpAddr = match u16::from_le_bytes([a[0], a[1]]) {
            2 => <[u8; 4]>::try_from(a.get(4..8)?).ok()?.into(),
            23 => <[u8; 16]>::try_from(a.get(8..24)?).ok()?.into(),
            _ => return None,
        };
        Some(canon(SocketAddr::new(ip, port)))
    }
    let mut o = if id == 1184 { 8 } else { 0 };
    let (local, remote) = (addr(d, &mut o)?, addr(d, &mut o)?);
    let why = match id {
        1034 => {
            let (status, pid) = (u32_at(d, o)?, u32_at(d, o + 4)?);
            return Some(TcpEvent::Failed(Fail { pid, ends: Some((local, remote)), note: fail_reason(status) }));
        }
        1039 => "aborted by this PC",
        1046 => "the other side stopped answering",
        1047 => "keep-alive timed out",
        1048 => "closing timed out",
        1184 => "reset by the other side",
        _ => return None,
    };
    Some(TcpEvent::Ended(local, remote, why))
}

fn fail_reason(status: u32) -> String {
    match status {
        0xC000_0236 => "Refused: nothing accepts connections on that port".into(),
        0xC000_00B5 | 0xC000_0102 => "Timed out: no answer (wrong address, host down or a firewall)".into(),
        0xC000_023C => "Network unreachable".into(),
        0xC000_023D => "Host unreachable".into(),
        0xC000_023E => "Protocol unreachable".into(),
        0xC000_023F => "Port unreachable".into(),
        0xC000_0120 | 0xC000_0241 => "Cancelled by the program".into(),
        0xC000_0022 => "Access denied (a firewall rule or policy)".into(),
        0xC000_020D => "Reset by the other side".into(),
        s => format!("Failed (status 0x{s:08X})"),
    }
}

// ---------------------------------------------------------------- model

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// The other side opened it.
    In,
    /// This PC opened it.
    Out,
}

impl Dir {
    pub fn label(self) -> &'static str {
        match self {
            Dir::In => "Inbound",
            Dir::Out => "Outbound",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    pub pid: u32,
    pub tcp: bool,
    pub local: SocketAddr,
    pub remote: SocketAddr,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Traffic {
    pub rx: u64,
    pub tx: u64,
    /// Bytes per second, lightly smoothed.
    pub rx_rate: f32,
    pub tx_rate: f32,
}

impl Traffic {
    fn tick(&mut self, rx: u64, tx: u64, secs: f64) {
        self.rx += rx;
        self.tx += tx;
        let mix = |old: f32, n: u64| {
            let v = (old + (n as f64 / secs) as f32) / 2.0;
            if v < 1.0 { 0.0 } else { v }
        };
        self.rx_rate = mix(self.rx_rate, rx);
        self.tx_rate = mix(self.tx_rate, tx);
    }
    pub fn plus(self, o: Traffic) -> Traffic {
        Traffic { rx: self.rx + o.rx, tx: self.tx + o.tx, rx_rate: self.rx_rate + o.rx_rate, tx_rate: self.tx_rate + o.tx_rate }
    }
    pub fn rate(&self) -> f32 {
        self.rx_rate + self.tx_rate
    }
}

#[derive(Clone, Debug)]
pub struct Flow {
    pub key: Key,
    pub dir: Dir,
    pub state: &'static str,
    pub traffic: Traffic,
    pub retrans: u32,
    pub first_seen: i64,
    pub last_active: i64,
    pub closed: Option<i64>,
    /// Why it ended, when Windows said so.
    pub reason: &'static str,
    pub path: Option<Path>,
    pub hist_rx: Ring,
    pub hist_tx: Ring,
    /// Its opening is in the log (not yet while still connecting).
    logged: bool,
    /// For closing it: see `sys::Conn::raw`.
    pub raw: Option<(u32, u32, u32, u32)>,
}

impl Flow {
    /// Both ends are on this PC.
    pub fn local_only(&self) -> bool {
        same_pc(&self.key)
    }
}

#[derive(Clone, Debug)]
pub struct Listener {
    pub pid: u32,
    pub tcp: bool,
    pub local: SocketAddr,
    /// Firewall decision and the rule behind it, once the rules are read.
    pub firewall: Option<(Verdict, String)>,
}

/// Everything exchanged with one remote address.
#[derive(Clone, Debug, Default)]
pub struct Peer {
    pub traffic: Traffic,
    pub pids: HashSet<u32>,
    pub open: usize,
    pub first_seen: i64,
    pub last_active: i64,
}

#[derive(Clone, Debug)]
pub struct ProcNet {
    pub pid: u32,
    pub name: String,
    pub path: String,
    created: i64,
    pub alive: bool,
    /// Windows services running inside it.
    pub services: Vec<String>,
    /// Traffic with other machines, and between programs on this PC.
    pub net: Traffic,
    pub local: Traffic,
    pub hist_rx: Ring,
    pub hist_tx: Ring,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogKind {
    Opened,
    Closed,
    Failed,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub time: i64,
    pub kind: LogKind,
    pub pid: u32,
    pub name: String,
    pub flow: Option<(Key, Dir)>,
    pub rx: u64,
    pub tx: u64,
    pub note: String,
}

#[derive(Default)]
pub struct Model {
    pub flows: HashMap<Key, Flow>,
    pub listeners: Vec<Listener>,
    pub procs: HashMap<u32, ProcNet>,
    pub hosts: HashMap<IpAddr, String>,
    pub peers: HashMap<IpAddr, Peer>,
    pub lookups: VecDeque<Lookup>,
    pub adapters: HashMap<IpAddr, String>,
    pub firewall: Option<Result<Firewall, String>>,
    pub log: VecDeque<LogEntry>,
    pub hist_rx: Ring,
    pub hist_tx: Ring,
    pub total: Traffic,
    pub lost: u32,
    pub started: i64,
    pub ticks: u64,
    /// Why traffic isn't measured (None: it is).
    pub no_traffic: Option<String>,
}

fn same_pc(k: &Key) -> bool {
    k.remote.ip().is_loopback() || k.local.ip() == k.remote.ip()
}

/// What each process has open: (process, TCP?, local port) and this PC's addresses.
struct Sockets {
    ports: HashSet<(u32, bool, u16)>,
    addrs: HashSet<IpAddr>,
}

/// Decide which end is this PC's.
fn orient(k: &RawKey, s: &Sockets) -> Key {
    let owns = |x: &SocketAddr| s.ports.contains(&(k.pid, k.tcp, x.port()));
    let swap = match (owns(&k.a), owns(&k.b)) {
        (true, false) => false,
        (false, true) => true,
        _ => !s.addrs.contains(&k.a.ip()) && s.addrs.contains(&k.b.ip()),
    };
    let (local, remote) = if swap { (k.b, k.a) } else { (k.a, k.b) };
    Key { pid: k.pid, tcp: k.tcp, local, remote }
}

fn canon(a: SocketAddr) -> SocketAddr {
    SocketAddr::new(a.ip().to_canonical(), a.port())
}

/// What a tick needs to know besides traffic and sockets.
#[derive(Default)]
struct Context {
    /// pid → (name, path, creation time) of the running processes.
    names: HashMap<u32, (String, String, i64)>,
    services: HashMap<u32, Vec<String>>,
    /// Latency by (local, remote).
    paths: HashMap<(SocketAddr, SocketAddr), Path>,
}

impl Model {
    fn new(no_traffic: Option<String>) -> Self {
        Model { hist_rx: Ring::new(HIST), hist_tx: Ring::new(HIST), started: util::now_unix(), no_traffic, ..Default::default() }
    }

    fn name(&self, pid: u32) -> String {
        match self.procs.get(&pid) {
            Some(p) => p.name.clone(),
            None if pid == 4 => "System".into(),
            None => format!("PID {pid}"),
        }
    }

    pub fn host(&self, ip: &IpAddr) -> Option<&str> {
        self.hosts.get(ip).map(|s| s.as_str())
    }

    fn push_log(&mut self, e: LogEntry) {
        if self.log.len() >= LOG_MAX {
            self.log.pop_front();
        }
        self.log.push_back(e);
    }

    fn tick(&mut self, sink: Sink, conns: &[sys::Conn], ctx: &Context, now: i64, secs: f64) {
        let names = &ctx.names;
        let first = self.ticks == 0;
        self.ticks += 1;
        for mut l in sink.lookups {
            for ip in &l.ips {
                self.hosts.insert(*ip, l.host.clone());
            }
            l.process = names.get(&l.pid).map(|n| n.0.clone()).unwrap_or_else(|| self.name(l.pid));
            if self.lookups.len() >= LOG_MAX {
                self.lookups.pop_front();
            }
            self.lookups.push_back(l);
        }
        // sockets
        let mut socks = Sockets { ports: HashSet::new(), addrs: HashSet::new() };
        let mut open: HashMap<Key, &sys::Conn> = HashMap::new();
        let mut listen_ports: HashSet<(bool, u16)> = HashSet::new();
        self.listeners.clear();
        for c in conns {
            let Ok(local) = c.local.parse::<SocketAddr>().map(canon) else { continue };
            let tcp = c.proto.starts_with("TCP");
            socks.ports.insert((c.pid, tcp, local.port()));
            if !local.ip().is_unspecified() {
                socks.addrs.insert(local.ip());
            }
            if c.remote.is_empty() {
                if tcp {
                    listen_ports.insert((tcp, local.port()));
                }
                let firewall = match &self.firewall {
                    Some(Ok(fw)) if !local.ip().is_loopback() => {
                        let path = names.get(&c.pid).map(|n| n.1.as_str()).unwrap_or("");
                        Some(fw.check(tcp, local.port(), c.pid, path, ctx.services.get(&c.pid).map(|v| v.as_slice()).unwrap_or(&[])))
                    }
                    _ => None,
                };
                self.listeners.push(Listener { pid: c.pid, tcp, local, firewall });
            } else if c.pid != 0 {
                // PID 0 is a finished connection waiting to expire
                if let Ok(remote) = c.remote.parse::<SocketAddr>().map(canon) {
                    if remote.port() != 0 {
                        open.insert(Key { pid: c.pid, tcp, local, remote }, c);
                    }
                }
            }
        }
        // traffic, with both spellings of a conversation joined
        let mut counts: HashMap<Key, Count> = HashMap::new();
        for (k, c) in &sink.flows {
            let e = counts.entry(orient(k, &socks)).or_default();
            e.rx += c.rx;
            e.tx += c.tx;
            e.retrans += c.retrans;
            e.connected |= c.connected;
            e.accepted |= c.accepted;
            e.closed |= c.closed;
        }
        // processes: a reused PID starts from zero
        for (pid, (name, path, created)) in names {
            let same = self.procs.get(pid).map(|p| p.created == *created);
            let used = open.keys().any(|k| k.pid == *pid) || counts.keys().any(|k| k.pid == *pid) || self.listeners.iter().any(|l| l.pid == *pid);
            if same == Some(false) || (same.is_none() && used) {
                self.procs.insert(*pid, ProcNet { pid: *pid, name: name.clone(), path: path.clone(), created: *created, alive: true, services: vec![], net: Traffic::default(), local: Traffic::default(), hist_rx: Ring::new(HIST), hist_tx: Ring::new(HIST) });
            }
        }
        for p in self.procs.values_mut() {
            p.alive = names.contains_key(&p.pid);
            if let Some(s) = ctx.services.get(&p.pid) {
                p.services = s.clone();
            }
        }
        // failed attempts: not conversations, even if one was briefly visible
        for f in sink.fails {
            if let Some((local, remote)) = f.ends {
                let key = Key { pid: f.pid, tcp: true, local, remote };
                if self.flows.get(&key).map(|x| !x.logged).unwrap_or(false) {
                    self.flows.remove(&key);
                }
                if counts.get(&key).map(|c| c.rx + c.tx == 0).unwrap_or(false) {
                    counts.remove(&key);
                }
                open.remove(&key);
            }
            let name = names.get(&f.pid).map(|n| n.0.clone()).unwrap_or_else(|| self.name(f.pid));
            let flow = f.ends.map(|(local, remote)| (Key { pid: f.pid, tcp: true, local, remote }, Dir::Out));
            self.push_log(LogEntry { time: now, kind: LogKind::Failed, pid: f.pid, name, flow, rx: 0, tx: 0, note: f.note });
        }
        let mut ends: HashMap<(SocketAddr, SocketAddr), &'static str> = HashMap::new();
        for (l, r, why) in sink.ends {
            ends.entry((l, r)).or_insert(why);
        }
        // conversations
        for p in self.peers.values_mut() {
            p.open = 0;
        }
        let mut peer_bytes: HashMap<IpAddr, (u64, u64)> = HashMap::new();
        let keys: HashSet<Key> = open.keys().chain(counts.keys()).copied().collect();
        let mut sums: HashMap<u32, (u64, u64, u64, u64)> = HashMap::new();
        for k in keys {
            let c = counts.get(&k).copied().unwrap_or_default();
            let sock = open.get(&k);
            let e = sums.entry(k.pid).or_default();
            if same_pc(&k) {
                e.2 += c.rx;
                e.3 += c.tx;
            } else {
                e.0 += c.rx;
                e.1 += c.tx;
                let p = self.peers.entry(k.remote.ip()).or_insert_with(|| Peer { first_seen: now, last_active: now, ..Default::default() });
                p.pids.insert(k.pid);
                p.open += sock.is_some() as usize;
                let b = peer_bytes.entry(k.remote.ip()).or_default();
                b.0 += c.rx;
                b.1 += c.tx;
                if c.rx + c.tx > 0 {
                    p.last_active = now;
                }
            }
            let reopened = self.flows.get(&k).map(|f| f.closed.is_some() && k.tcp && (c.connected || c.accepted || (sock.is_some() && !c.closed))).unwrap_or(false);
            if reopened {
                self.flows.remove(&k);
            }
            let f = self.flows.entry(k).or_insert_with(|| Flow {
                key: k,
                dir: if k.tcp {
                    if listen_ports.contains(&(true, k.local.port())) { Dir::In } else { Dir::Out }
                } else if c.rx > 0 && c.tx == 0 {
                    Dir::In
                } else {
                    Dir::Out
                },
                state: if k.tcp { "Established" } else { "" },
                traffic: Traffic::default(),
                retrans: 0,
                first_seen: now,
                last_active: now,
                closed: None,
                reason: "",
                path: None,
                hist_rx: Ring::new(120),
                hist_tx: Ring::new(120),
                logged: first,
                raw: None,
            });
            if c.accepted {
                f.dir = Dir::In;
            } else if c.connected {
                f.dir = Dir::Out;
            }
            if let Some(s) = sock {
                f.state = s.state;
                f.raw = s.raw;
            }
            if let Some(p) = ctx.paths.get(&(k.local, k.remote)) {
                f.path = Some(*p);
            }
            f.retrans += c.retrans;
            if c.rx + c.tx > 0 {
                f.last_active = now;
            }
            if k.tcp && !f.logged && f.state != "SYN sent" {
                f.logged = true;
                let dir = f.dir;
                let name = self.name(k.pid);
                self.push_log(LogEntry { time: now, kind: LogKind::Opened, pid: k.pid, name, flow: Some((k, dir)), rx: 0, tx: 0, note: String::new() });
            }
        }
        let mut closed = vec![];
        for f in self.flows.values_mut() {
            let c = counts.get(&f.key).copied().unwrap_or_default();
            f.traffic.tick(c.rx, c.tx, secs);
            f.hist_rx.push(f.traffic.rx_rate);
            f.hist_tx.push(f.traffic.tx_rate);
            if let (true, Some(why)) = (f.reason.is_empty(), ends.get(&(f.key.local, f.key.remote))) {
                f.reason = why;
            }
            let gone = !open.contains_key(&f.key);
            if f.key.tcp && f.closed.is_none() && gone && (c.closed || now - f.last_active >= 2 || self.no_traffic.is_some()) {
                f.closed = Some(now);
                f.state = "Closed";
                f.raw = None;
                if f.logged {
                    closed.push((f.key, f.dir, f.traffic, f.reason));
                }
            }
        }
        for (k, dir, t, why) in closed {
            let name = self.name(k.pid);
            self.push_log(LogEntry { time: now, kind: LogKind::Closed, pid: k.pid, name, flow: Some((k, dir)), rx: t.rx, tx: t.tx, note: why.into() });
        }
        self.flows.retain(|k, f| match f.closed {
            Some(t) => now - t < KEEP_SECS,
            None => k.tcp || now - f.last_active < KEEP_SECS,
        });
        for (ip, p) in &mut self.peers {
            let b = peer_bytes.get(ip).copied().unwrap_or_default();
            p.traffic.tick(b.0, b.1, secs);
        }
        if self.peers.len() > PEERS_MAX {
            // forget the longest silent tenth
            let mut t: Vec<i64> = self.peers.values().map(|p| p.last_active).collect();
            t.sort_unstable();
            let cut = t[PEERS_MAX / 10];
            self.peers.retain(|_, p| p.last_active > cut || p.open > 0);
        }
        // totals
        let (mut rx, mut tx) = (0, 0);
        for p in self.procs.values_mut() {
            let s = sums.get(&p.pid).copied().unwrap_or_default();
            p.net.tick(s.0, s.1, secs);
            p.local.tick(s.2, s.3, secs);
            p.hist_rx.push(p.net.rx_rate + p.local.rx_rate);
            p.hist_tx.push(p.net.tx_rate + p.local.tx_rate);
        }
        for s in sums.values() {
            rx += s.0;
            tx += s.1;
        }
        self.total.tick(rx, tx, secs);
        self.hist_rx.push(self.total.rx_rate);
        self.hist_tx.push(self.total.tx_rate);
        // forget ended processes that never moved a byte
        self.procs.retain(|_, p| p.alive || p.net.rx + p.net.tx + p.local.rx + p.local.tx > 0);
    }
}

// ---------------------------------------------------------------- monitor

pub struct Monitor {
    pub model: Arc<Mutex<Model>>,
    pub paused: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Monitor {
    /// Start watching; `shared` supplies process names.
    pub fn start(shared: Shared, ctx: egui::Context) -> Monitor {
        let model = Arc::new(Mutex::new(Model::new(None)));
        let paused = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let session = start_session();
        if let Err(e) = &session {
            model.lock().unwrap().no_traffic = Some(e.clone());
        }
        let session = session.ok();
        let fw_model = model.clone();
        let fw_ctx = ctx.clone();
        std::thread::spawn(move || {
            let fw = Firewall::load();
            fw_model.lock().unwrap().firewall = Some(fw);
            fw_ctx.request_repaint();
        });
        let (m, p, st) = (model.clone(), paused.clone(), stop.clone());
        std::thread::Builder::new()
            .name("netmon".into())
            .spawn(move || {
                let mut last = Instant::now() - Duration::from_secs(1);
                let mut slow: Option<Instant> = None;
                let mut context = Context::default();
                let mut adapters = HashMap::new();
                let mut measured: HashSet<(SocketAddr, SocketAddr)> = HashSet::new();
                while !st.load(Ordering::SeqCst) {
                    if last.elapsed() < Duration::from_secs(1) || p.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                    let secs = last.elapsed().as_secs_f64();
                    last = Instant::now();
                    let sink = session.as_ref().map(|s| {
                        let mut k = s.sink.lock().unwrap();
                        let reasons = k.reasons;
                        std::mem::replace(&mut *k, Sink { reasons, ..Default::default() })
                    }).unwrap_or_default();
                    let conns = sys::connections();
                    if slow.map(|t| t.elapsed() > Duration::from_secs(10)).unwrap_or(true) {
                        slow = Some(Instant::now());
                        context.services = netinfo::services_by_pid();
                        adapters = netinfo::adapters_by_ip();
                    }
                    context.paths.clear();
                    if session.is_some() {
                        let mut now_open = HashSet::new();
                        for c in conns.iter().filter(|c| c.state == "Established") {
                            let (Ok(l), Ok(r)) = (c.local.parse::<SocketAddr>(), c.remote.parse::<SocketAddr>()) else { continue };
                            let k = (canon(l), canon(r));
                            if r.ip().to_canonical().is_loopback() {
                                continue;
                            }
                            if measured.contains(&k) || netinfo::enable_latency(c) {
                                now_open.insert(k);
                                if let Some(x) = netinfo::latency(c) {
                                    context.paths.insert(k, x);
                                }
                            }
                        }
                        measured = now_open;
                    }
                    context.names = {
                        let s = shared.lock().unwrap();
                        s.procs.values().map(|p| (p.pid, (p.name.clone(), p.st.path.clone(), p.create_time))).collect::<HashMap<_, _>>()
                    };
                    let lost = session.as_ref().map(|s| s.lost()).unwrap_or(0);
                    if context.names.is_empty() {
                        continue; // the sampler hasn't finished its first pass
                    }
                    let mut m = m.lock().unwrap();
                    m.adapters = adapters.clone();
                    m.tick(sink, &conns, &context, util::now_unix(), secs);
                    m.lost = lost;
                    drop(m);
                    ctx.request_repaint();
                }
            })
            .expect("netmon thread");
        Monitor { model, paused, stop }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // The thread may not get to clean up when the program is closing.
        stop_own_session();
    }
}

/// Usual service behind a port, to make lists readable.
pub fn service(port: u16) -> &'static str {
    match port {
        20 | 21 => "FTP",
        22 => "SSH",
        23 => "Telnet",
        25 | 465 | 587 => "SMTP",
        53 => "DNS",
        67 | 68 => "DHCP",
        80 | 8080 => "HTTP",
        88 => "Kerberos",
        110 | 995 => "POP3",
        123 => "NTP",
        135 => "RPC",
        137..=139 => "NetBIOS",
        143 | 993 => "IMAP",
        389 | 636 => "LDAP",
        443 | 8443 => "HTTPS",
        445 => "SMB",
        1433 => "SQL Server",
        1900 => "SSDP",
        3306 => "MySQL",
        3389 => "Remote Desktop",
        5353 => "mDNS",
        5355 => "LLMNR",
        5432 => "PostgreSQL",
        5672 => "AMQP",
        5985 | 5986 => "WinRM",
        6379 => "Redis",
        9092 => "Kafka",
        27017 => "MongoDB",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v4(pid: u32, size: u32, d: ([u8; 4], u16), s: ([u8; 4], u16)) -> Vec<u8> {
        let mut b = vec![];
        b.extend(pid.to_le_bytes());
        b.extend(size.to_le_bytes());
        b.extend(d.0);
        b.extend(s.0);
        b.extend(d.1.to_be_bytes());
        b.extend(s.1.to_be_bytes());
        b.extend([0; 8]);
        b
    }

    fn sink(events: &[(u16, Vec<u8>)]) -> Sink {
        let mut s = Sink::default();
        for (id, d) in events {
            let (k, c) = parse_net(*id, d).unwrap();
            let e = s.flows.entry(k).or_default();
            e.rx += c.rx;
            e.tx += c.tx;
            e.retrans += c.retrans;
            e.connected |= c.connected;
            e.accepted |= c.accepted;
            e.closed |= c.closed;
        }
        s
    }

    fn conn(proto: &'static str, local: &str, remote: &str, state: &'static str, pid: u32) -> sys::Conn {
        sys::Conn { proto, local: local.into(), remote: remote.into(), state, pid, raw: None }
    }

    fn names() -> Context {
        let names = [(10, "web.exe"), (20, "srv.exe")].into_iter().map(|(p, n)| (p, (n.to_string(), String::new(), 1))).collect();
        Context { names, ..Default::default() }
    }

    const ME: [u8; 4] = [192, 168, 1, 5];
    const PEER: [u8; 4] = [93, 184, 216, 34];

    #[test]
    fn decodes_events() {
        let (k, c) = parse_net(10, &v4(10, 1500, (PEER, 443), (ME, 50000))).unwrap();
        assert_eq!((k.pid, k.tcp), (10, true));
        assert_eq!(k.a.to_string(), "192.168.1.5:50000");
        assert_eq!(k.b.to_string(), "93.184.216.34:443");
        assert_eq!((c.tx, c.rx), (1500, 0));
        assert!(parse_net(18, &v4(10, 1, (PEER, 1), (ME, 2))).is_none(), "copies would count twice");
        assert!(parse_net(10, &[1, 2, 3]).is_none(), "short data");
        // IPv6
        let mut b = vec![];
        b.extend(7u32.to_le_bytes());
        b.extend(99u32.to_le_bytes());
        b.extend("2001:db8::1".parse::<Ipv6Addr>().unwrap().octets());
        b.extend("fe80::2".parse::<Ipv6Addr>().unwrap().octets());
        b.extend(53u16.to_be_bytes());
        b.extend(6000u16.to_be_bytes());
        let (k, c) = parse_net(59, &b).unwrap();
        assert_eq!((k.a.to_string().as_str(), k.b.to_string().as_str()), ("[fe80::2]:6000", "[2001:db8::1]:53"));
        assert_eq!((k.tcp, c.rx), (false, 99));
    }

    #[test]
    fn decodes_dns() {
        let mut b: Vec<u8> = wide("example.com").iter().flat_map(|c| c.to_le_bytes()).collect();
        b.extend([0; 16]);
        b.extend(wide("type:  5 alias.net;::ffff:93.184.216.34;2001:db8::1;").iter().flat_map(|c| c.to_le_bytes()));
        let l = parse_dns(&b).unwrap();
        assert_eq!(l.host, "example.com");
        assert_eq!(l.ips, vec![IpAddr::from(PEER), "2001:db8::1".parse().unwrap()]);
    }

    #[test]
    fn follows_connections() {
        let mut m = Model::new(None);
        let listen = conn("TCP", "0.0.0.0:80", "", "Listening", 20);
        let out = conn("TCP", "192.168.1.5:50000", "93.184.216.34:443", "Established", 10);
        let inn = conn("TCP", "192.168.1.5:80", "10.0.0.9:6000", "Established", 20);
        m.tick(Sink::default(), &[listen.clone(), out.clone(), inn.clone()], &names(), 100, 1.0);
        assert!(m.log.is_empty(), "connections that already existed aren't news");
        let dir = |m: &Model, pid| m.flows.values().find(|f| f.key.pid == pid).unwrap().dir;
        assert_eq!((dir(&m, 10), dir(&m, 20)), (Dir::Out, Dir::In));
        // traffic both ways, plus a short connection between two polls
        let ev = [
            (10, v4(10, 100, (PEER, 443), (ME, 50000))),
            (11, v4(10, 900, (PEER, 443), (ME, 50000))),
            (12, v4(10, 0, (PEER, 8081), (ME, 50001))),
            (10, v4(10, 5, (PEER, 8081), (ME, 50001))),
            (13, v4(10, 0, (PEER, 8081), (ME, 50001))),
        ];
        m.tick(sink(&ev), &[listen.clone(), out, inn.clone()], &names(), 101, 1.0);
        let p = &m.procs[&10];
        assert_eq!((p.net.rx, p.net.tx), (900, 105));
        assert_eq!((m.total.rx, m.total.tx), (900, 105));
        assert_eq!(m.log.iter().map(|l| l.kind).collect::<Vec<_>>(), vec![LogKind::Opened, LogKind::Closed]);
        // the outbound one disappears from the socket table
        m.tick(Sink::default(), &[listen.clone(), inn.clone()], &names(), 104, 1.0);
        let f = m.flows.values().find(|f| f.key.remote.port() == 443).unwrap();
        assert!(f.closed.is_some());
        assert_eq!(m.log.back().unwrap().rx, 900);
        m.tick(Sink::default(), &[listen, inn], &names(), 200, 1.0);
        assert_eq!(m.flows.len(), 1, "closed ones expire");
        assert_eq!(m.procs[&10].net.rx, 900, "process totals stay");
        // the PID now belongs to another program
        let mut n = names();
        n.names.insert(10, ("other.exe".into(), String::new(), 2));
        m.tick(Sink::default(), &[], &n, 201, 1.0);
        assert!(m.procs.get(&10).map(|p| p.net.rx == 0).unwrap_or(true));
    }

    #[test]
    fn joins_udp_and_separates_local() {
        let mut m = Model::new(None);
        let udp = conn("UDP", "0.0.0.0:5000", "", "", 10);
        // the received datagram names the peer as the source
        let ev = [(42, v4(10, 40, (PEER, 53), (ME, 5000))), (43, v4(10, 60, (ME, 5000), (PEER, 53)))];
        m.tick(sink(&ev), &[udp.clone()], &names(), 100, 1.0);
        assert_eq!(m.flows.len(), 1);
        let f = m.flows.values().next().unwrap();
        assert_eq!((f.traffic.rx, f.traffic.tx, f.key.remote.port()), (60, 40, 53));
        let lo = [127, 0, 0, 1];
        m.tick(sink(&[(10, v4(20, 7, (lo, 9), (lo, 8)))]), &[udp], &names(), 101, 1.0);
        assert_eq!((m.procs[&20].local.tx, m.procs[&20].net.tx), (7, 0));
        assert_eq!(m.total.tx, 40, "traffic inside this PC isn't network traffic");
    }

    fn sockaddr(s: &str) -> Vec<u8> {
        let a: SocketAddr = s.parse().unwrap();
        let mut b = vec![];
        match a.ip() {
            IpAddr::V4(i) => {
                b.extend(2u16.to_le_bytes());
                b.extend(a.port().to_be_bytes());
                b.extend(i.octets());
                b.extend([0; 8]);
            }
            IpAddr::V6(i) => {
                b.extend(23u16.to_le_bytes());
                b.extend(a.port().to_be_bytes());
                b.extend([0; 4]);
                b.extend(i.octets());
                b.extend([0; 4]);
            }
        }
        let mut out = (b.len() as u32).to_le_bytes().to_vec();
        out.extend(b);
        out
    }

    #[test]
    fn explains_failures() {
        let mut d = sockaddr("192.168.1.5:50009");
        d.extend(sockaddr("93.184.216.34:81"));
        d.extend(0xC000_0236u32.to_le_bytes());
        d.extend(10u32.to_le_bytes());
        let Some(TcpEvent::Failed(f)) = parse_tcpip(1034, &d) else { panic!() };
        assert_eq!(f.pid, 10);
        assert!(f.note.starts_with("Refused"), "{}", f.note);
        let mut m = Model::new(None);
        m.tick(Sink::default(), &[], &names(), 99, 1.0);
        // the attempt is visible while connecting, then fails: one log entry, no conversation
        m.tick(Sink::default(), &[conn("TCP", "192.168.1.5:50009", "93.184.216.34:81", "SYN sent", 10)], &names(), 100, 1.0);
        assert!(m.log.is_empty());
        m.tick(Sink { fails: vec![f], ..Default::default() }, &[], &names(), 101, 1.0);
        assert_eq!((m.log.len(), m.log[0].kind, m.flows.len()), (1, LogKind::Failed, 0));

        let mut d = vec![0; 8];
        d.extend(sockaddr("[2001:db8::5]:50010"));
        d.extend(sockaddr("[2001:db8::9]:443"));
        let Some(TcpEvent::Ended(l, r, why)) = parse_tcpip(1184, &d) else { panic!() };
        let c = conn("TCPv6", "[2001:db8::5]:50010", "[2001:db8::9]:443", "Established", 10);
        m.tick(Sink::default(), &[c], &names(), 102, 1.0);
        m.tick(Sink { ends: vec![(l, r, why)], ..Default::default() }, &[], &names(), 105, 1.0);
        assert_eq!(m.log.back().unwrap().note, "reset by the other side");
        assert_eq!(m.peers.len(), 2);
        assert!(parse_tcpip(1034, &[255; 12]).is_none(), "bad length");
    }
}
