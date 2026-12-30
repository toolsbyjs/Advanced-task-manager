//! Facts that explain network activity: services inside a process, the adapter behind a
//! local address, connection latency and what Windows Firewall does with a listening port.

use crate::sys::Conn;
use crate::util::{self, jf64};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

// ---------------------------------------------------------------- services

/// Running services by process: pid → service names.
pub fn services_by_pid() -> HashMap<u32, Vec<String>> {
    use windows_sys::Win32::System::Services::*;
    let mut out: HashMap<u32, Vec<String>> = HashMap::new();
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_ENUMERATE_SERVICE);
        if scm.is_null() {
            return out;
        }
        let (mut need, mut n) = (0u32, 0u32);
        // the first call only asks for the size; leave room for services starting meanwhile
        EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, std::ptr::null_mut(), 0, &mut need, &mut n, std::ptr::null_mut(), std::ptr::null());
        let mut buf = vec![0u64; need as usize / 8 + 1024];
        let size = (buf.len() * 8) as u32;
        let mut resume = 0u32;
        if EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, buf.as_mut_ptr() as *mut u8, size, &mut need, &mut n, &mut resume, std::ptr::null()) != 0 {
            let rows = std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, n as usize);
            for r in rows {
                out.entry(r.ServiceStatusProcess.dwProcessId).or_default().push(util::from_wide_ptr(r.lpServiceName));
            }
        }
        CloseServiceHandle(scm);
    }
    out
}

// ---------------------------------------------------------------- adapters

/// This PC's addresses and the name of the adapter each belongs to.
pub fn adapters_by_ip() -> HashMap<IpAddr, String> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{ConvertInterfaceLuidToAlias, FreeMibTable, GetUnicastIpAddressTable, MIB_UNICASTIPADDRESS_ROW, MIB_UNICASTIPADDRESS_TABLE};
    let mut out = HashMap::new();
    unsafe {
        let mut t: *mut MIB_UNICASTIPADDRESS_TABLE = std::ptr::null_mut();
        if GetUnicastIpAddressTable(0, &mut t) != 0 || t.is_null() {
            return out;
        }
        let rows = std::ptr::addr_of!((*t).Table) as *const MIB_UNICASTIPADDRESS_ROW;
        for i in 0..(*t).NumEntries as usize {
            let r = &*rows.add(i);
            let ip: IpAddr = match r.Address.si_family {
                2 => Ipv4Addr::from(u32::from_be(r.Address.Ipv4.sin_addr.S_un.S_addr)).into(),
                23 => Ipv6Addr::from(r.Address.Ipv6.sin6_addr.u.Byte).into(),
                _ => continue,
            };
            let mut name = [0u16; 257];
            if ConvertInterfaceLuidToAlias(&r.InterfaceLuid, name.as_mut_ptr(), name.len()) == 0 {
                out.insert(ip, util::from_wide(&name));
            }
        }
        FreeMibTable(t as *const _);
    }
    out
}

/// Where an address is, seen from this PC.
pub fn area(ip: &IpAddr) -> &'static str {
    match ip.to_canonical() {
        i if i.is_loopback() => "This PC",
        i if i.is_multicast() => "Multicast",
        IpAddr::V4(a) if a.is_broadcast() => "Broadcast",
        IpAddr::V4(a) if a.is_private() || a.is_link_local() => "Local network",
        // carrier-grade NAT, also used by VPNs such as Tailscale
        IpAddr::V4(a) if a.octets()[0] == 100 && (64..128).contains(&a.octets()[1]) => "Provider or VPN",
        IpAddr::V6(a) if a.segments()[0] & 0xfe00 == 0xfc00 || a.segments()[0] & 0xffc0 == 0xfe80 => "Local network",
        _ => "Internet",
    }
}

// ---------------------------------------------------------------- latency

/// Path measurements Windows keeps for a TCP connection (times in milliseconds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Path {
    pub rtt: u32,
    pub min: u32,
    pub max: u32,
    pub jitter: u32,
    pub timeouts: u32,
    pub mss: u32,
}

/// Turn on (`enable`) or read the path measurements of an open connection. Windows only
/// collects them once enabled, which needs administrator rights.
fn estats(c: &Conn, enable: bool) -> Option<Path> {
    use windows_sys::Win32::NetworkManagement::IpHelper::*;
    let (l, r) = (c.local.parse::<SocketAddr>().ok()?, c.remote.parse::<SocketAddr>().ok()?);
    let port = |a: &SocketAddr| a.port().to_be() as u32;
    let rw = TCP_ESTATS_PATH_RW_v0 { EnableCollection: 1 };
    let prw = &rw as *const _ as *const u8;
    let nrw = std::mem::size_of_val(&rw) as u32;
    unsafe {
        let mut rod: TCP_ESTATS_PATH_ROD_v0 = std::mem::zeroed();
        let prod = &mut rod as *mut _ as *mut u8;
        let nrod = std::mem::size_of_val(&rod) as u32;
        let null = std::ptr::null_mut();
        let status = match (l.ip(), r.ip()) {
            (IpAddr::V4(a), IpAddr::V4(b)) => {
                let mut row: MIB_TCPROW_LH = std::mem::zeroed();
                row.Anonymous.dwState = 5;
                row.dwLocalAddr = u32::from_ne_bytes(a.octets());
                row.dwLocalPort = port(&l);
                row.dwRemoteAddr = u32::from_ne_bytes(b.octets());
                row.dwRemotePort = port(&r);
                if enable {
                    SetPerTcpConnectionEStats(&row, TcpConnectionEstatsPath, prw, 0, nrw, 0)
                } else {
                    GetPerTcpConnectionEStats(&row, TcpConnectionEstatsPath, null, 0, 0, null, 0, 0, prod, 0, nrod)
                }
            }
            (IpAddr::V6(a), IpAddr::V6(b)) => {
                let mut row: MIB_TCP6ROW = std::mem::zeroed();
                row.State = 5;
                row.LocalAddr.u.Byte = a.octets();
                row.dwLocalPort = port(&l);
                row.RemoteAddr.u.Byte = b.octets();
                row.dwRemotePort = port(&r);
                if enable {
                    SetPerTcp6ConnectionEStats(&row, TcpConnectionEstatsPath, prw, 0, nrw, 0)
                } else {
                    GetPerTcp6ConnectionEStats(&row, TcpConnectionEstatsPath, null, 0, 0, null, 0, 0, prod, 0, nrod)
                }
            }
            _ => return None,
        };
        (status == 0).then_some(Path { rtt: rod.SmoothedRtt, min: rod.MinRtt, max: rod.MaxRtt, jitter: rod.RttVar, timeouts: rod.Timeouts, mss: rod.CurMss })
    }
}

pub fn enable_latency(c: &Conn) -> bool {
    estats(c, true).is_some()
}

/// None until Windows has measured at least one round trip.
pub fn latency(c: &Conn) -> Option<Path> {
    // "no sample yet" is all ones, or a minimum above the maximum
    estats(c, false).filter(|p| p.rtt < 600_000 && p.max < 600_000 && p.min <= p.max && p.max > 0)
}

// ---------------------------------------------------------------- firewall

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The firewall is off for the current network.
    Off,
    Allowed,
    /// Only for some senders or networks.
    Limited,
    Blocked,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Off => "Firewall off",
            Verdict::Allowed => "Allowed",
            Verdict::Limited => "Partly allowed",
            Verdict::Blocked => "Blocked",
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Rule {
    name: String,
    app: String,
    service: String,
    protocol: i32,
    ports: String,
    profiles: i32,
    block: bool,
    limited: bool,
}

#[derive(Clone, Debug)]
struct Profile {
    bit: i32,
    enabled: bool,
    default_allow: bool,
    block_all: bool,
}

/// Windows Firewall's inbound rules and the settings of the networks in use.
#[derive(Clone, Debug, Default)]
pub struct Firewall {
    profiles: Vec<Profile>,
    rules: Vec<Rule>,
}

fn port_matches(spec: &str, port: u16) -> bool {
    let spec = spec.trim();
    if spec.is_empty() || spec == "*" {
        return true;
    }
    spec.split(',').map(|t| t.trim()).any(|t| match t.split_once('-') {
        Some((a, b)) if a.parse::<u16>().is_ok() => a.parse().map(|a: u16| a <= port).unwrap_or(false) && b.parse().map(|b: u16| port <= b).unwrap_or(false),
        _ if t.eq_ignore_ascii_case("RPC") => port >= 49152,
        _ if t.eq_ignore_ascii_case("RPC-EPMap") => port == 135,
        _ => t.parse() == Ok(port),
    })
}

/// "@FirewallAPI.dll,-28752" → "Remote Desktop - ...".
fn resource_text(s: &str) -> String {
    if !s.starts_with('@') {
        return s.to_string();
    }
    let mut buf = [0u16; 512];
    let r = unsafe { windows_sys::Win32::UI::Shell::SHLoadIndirectString(util::wide(s).as_ptr(), buf.as_mut_ptr(), buf.len() as u32, std::ptr::null_mut()) };
    if r == 0 { util::from_wide(&buf) } else { s.to_string() }
}

/// One rule as the registry stores it: "v2.33|Action=Allow|Active=TRUE|Dir=In|...". None for
/// rules that don't matter here: off, outbound, or only for a Store app (those have an owner
/// and a package, which the scripting interface leaves out, so they'd look like "allow all").
fn parse_rule(text: &str) -> Option<Rule> {
    let mut r = Rule { protocol: 256, ..Default::default() };
    let (mut active, mut inbound) = (false, false);
    let mut ports: Vec<&str> = vec![];
    for (k, v) in text.split('|').filter_map(|f| f.split_once('=')) {
        match k {
            "Active" => active = v.eq_ignore_ascii_case("TRUE"),
            "Dir" => inbound = v == "In",
            "Action" => {
                r.block = v == "Block";
                r.limited |= v != "Block" && v != "Allow";
            }
            "Profile" => {
                r.profiles |= match v {
                    "Domain" => 1,
                    "Private" => 2,
                    "Public" => 4,
                    _ => 0,
                }
            }
            "Protocol" => r.protocol = v.parse().ok()?,
            "App" => r.app = crate::cleanup::expand_env(v).to_lowercase(),
            "Svc" => r.service = v.to_lowercase(),
            "Name" => r.name = v.to_string(),
            "PFN" | "AppPkgId" | "LUOwn" => return None,
            _ if k.starts_with("LPort") => ports.push(v),
            // senders, adapters, users or other conditions
            _ if ["RA4", "RA6", "LA4", "LA6", "RPort", "IF", "LUAuth", "RUAuth", "RMAuth", "Security", "TTK"].iter().any(|p| k.starts_with(p)) => r.limited = true,
            _ => {}
        }
    }
    if r.profiles == 0 {
        r.profiles = 7;
    }
    r.ports = ports.join(",");
    (active && inbound).then_some(r)
}

impl Firewall {
    /// Read the rules (a second or two; no administrator rights needed).
    pub fn load() -> Result<Firewall, String> {
        let v = util::ps_object(
            r#"$fw = New-Object -ComObject HNetCfg.FwPolicy2 -EA Stop
$cur = $fw.CurrentProfileTypes
[pscustomobject]@{
 Profiles=@(foreach($p in 1,2,4){ if($cur -band $p){ [pscustomobject]@{Bit=$p;Enabled=[int]$fw.FirewallEnabled($p);Allow=[int]$fw.DefaultInboundAction($p);BlockAll=[int]$fw.BlockAllInboundTraffic($p)} } })
 Rules=@(foreach($k in 'HKLM:\SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules','HKLM:\SOFTWARE\Policies\Microsoft\WindowsFirewall\FirewallRules'){ $i=Get-Item $k -EA SilentlyContinue; if($i){ foreach($n in $i.GetValueNames()){ [string]$i.GetValue($n) } } })
}"#,
        )?;
        let list = |k: &str| v.get(k).and_then(|x| x.as_array()).cloned().unwrap_or_default();
        let mut fw = Firewall {
            profiles: list("Profiles").iter().map(|p| Profile { bit: jf64(p, "Bit") as i32, enabled: jf64(p, "Enabled") != 0.0, default_allow: jf64(p, "Allow") == 1.0, block_all: jf64(p, "BlockAll") != 0.0 }).collect(),
            rules: list("Rules").iter().filter_map(|r| parse_rule(r.as_str()?)).collect(),
        };
        if fw.profiles.is_empty() || fw.rules.is_empty() {
            return Err("Windows Firewall's rules could not be read".into());
        }
        for r in &mut fw.rules {
            r.name = resource_text(&r.name);
        }
        Ok(fw)
    }

    /// What happens to other machines' packets for this port, and the rule behind it.
    pub fn check(&self, tcp: bool, port: u16, pid: u32, path: &str, services: &[String]) -> (Verdict, String) {
        let path = path.to_lowercase();
        let matches = |r: &&Rule| {
            (r.protocol == 256 || r.protocol == if tcp { 6 } else { 17 })
                && port_matches(&r.ports, port)
                && (r.app.is_empty() || r.app == path || (r.app == "system" && pid == 4))
                && match r.service.as_str() {
                    "" => true,
                    "*" => !services.is_empty(),
                    s => services.iter().any(|x| x.eq_ignore_ascii_case(s)),
                }
        };
        let hits: Vec<&Rule> = self.rules.iter().filter(matches).collect();
        let mut out: Option<(Verdict, String)> = None;
        for p in &self.profiles {
            let find = |block: bool, limited: bool| hits.iter().find(|r| r.profiles & p.bit != 0 && r.block == block && r.limited == limited).map(|r| r.name.clone());
            let v = if !p.enabled {
                (Verdict::Off, String::new())
            } else if p.block_all {
                (Verdict::Blocked, "All incoming connections are blocked".into())
            } else if let Some(n) = find(true, false) {
                (Verdict::Blocked, n)
            } else if let Some(n) = find(false, false) {
                (if find(true, true).is_some() { Verdict::Limited } else { Verdict::Allowed }, n)
            } else if let Some(n) = find(false, true) {
                (Verdict::Limited, n)
            } else if p.default_allow {
                (Verdict::Allowed, "Allowed by default".into())
            } else {
                (Verdict::Blocked, "No rule allows it".into())
            };
            out = Some(match out {
                None => v,
                Some(o) if o.0 == v.0 => o,
                Some(o) => (Verdict::Limited, format!("Differs between your networks: {}", if o.0 == Verdict::Blocked { v.1 } else { o.1 })),
            });
        }
        out.unwrap_or((Verdict::Off, String::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firewall_verdicts() {
        let rule = |name: &str, app: &str, ports: &str, block, limited| Rule { name: name.into(), app: app.into(), ports: ports.into(), protocol: 6, profiles: 7, block, limited, ..Default::default() };
        let on = |bit| Profile { bit, enabled: true, default_allow: false, block_all: false };
        let mut fw = Firewall { profiles: vec![on(2)], rules: vec![rule("web", "c:\\a.exe", "80,8000-8010", false, false), rule("lan", "", "22", false, true), rule("no", "c:\\a.exe", "8005", true, false)] };
        let v = |fw: &Firewall, port, path: &str| fw.check(true, port, 9, path, &[]).0;
        assert_eq!(v(&fw, 80, "C:\\A.exe"), Verdict::Allowed);
        assert_eq!(v(&fw, 8010, "C:\\A.exe"), Verdict::Allowed);
        assert_eq!(v(&fw, 8005, "C:\\A.exe"), Verdict::Blocked, "block rules win");
        assert_eq!(v(&fw, 80, "C:\\b.exe"), Verdict::Blocked, "another program");
        assert_eq!(v(&fw, 22, "C:\\b.exe"), Verdict::Limited);
        assert_eq!(fw.check(false, 80, 9, "C:\\A.exe", &[]).0, Verdict::Blocked, "UDP isn't TCP");
        fw.rules[0].service = "websvc".into();
        assert_eq!(v(&fw, 80, "C:\\A.exe"), Verdict::Blocked);
        assert_eq!(fw.check(true, 80, 9, "C:\\A.exe", &["WebSvc".into()]).0, Verdict::Allowed);
        fw.profiles.push(Profile { enabled: false, ..on(4) });
        assert_eq!(v(&fw, 81, "C:\\b.exe"), Verdict::Limited, "networks differ");
    }

    #[test]
    fn firewall_rule_text() {
        let r = parse_rule("v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=6|Profile=Private|LPort=80|LPort2_10=90-95|App=C:\\X\\Srv.exe|Svc=web|Name=Web|RA4=LocalSubnet|").unwrap();
        assert_eq!((r.app.as_str(), r.service.as_str(), r.protocol, r.profiles, r.block, r.limited), ("c:\\x\\srv.exe", "web", 6, 2, false, true));
        assert!(port_matches(&r.ports, 80) && port_matches(&r.ports, 93) && !port_matches(&r.ports, 96));
        assert!(parse_rule("v2.33|Action=Allow|Active=FALSE|Dir=In|Name=Off|").is_none());
        assert!(parse_rule("v2.33|Action=Allow|Active=TRUE|Dir=In|Name=Store app|PFN=a_b|LUOwn=S-1-5-21|").is_none());
        let r = parse_rule("v2.33|Action=Block|Active=TRUE|Dir=In|Name=Everything|").unwrap();
        assert_eq!((r.block, r.limited, r.protocol, r.profiles), (true, false, 256, 7));
    }

    #[test]
    fn areas() {
        let a = |s: &str| area(&s.parse().unwrap());
        assert_eq!((a("127.0.0.1"), a("10.1.1.1"), a("8.8.8.8"), a("100.100.1.1")), ("This PC", "Local network", "Internet", "Provider or VPN"));
        assert_eq!((a("::ffff:192.168.1.1"), a("fe80::1"), a("ff02::fb"), a("2606:4700::1")), ("Local network", "Local network", "Multicast", "Internet"));
    }

    /// Read-only checks against the running system.
    #[test]
    fn reads_this_pc() {
        assert!(services_by_pid().len() > 5);
        assert_eq!(adapters_by_ip().keys().filter(|i| i.is_loopback()).count() > 0, true);
    }
}
