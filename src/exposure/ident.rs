//! Enhanced fork (exposure UX v2): what a listening endpoint probably is,
//! inferred from what the hub already holds (the node's system, protocol,
//! port and bound address). Nothing new is collected for it.
//!
//! Everything here is a **suggestion** and is presented as such: a port says
//! what usually listens there, never what does. The agents report no process
//! (`custom/EXPOSURE.md`, "Limits"), so an inferred name is never shown as an
//! observed one, never changes the baseline, the confirmation, a notice or
//! a count, and is never used to trust an endpoint. A recognised operating
//! system service is not thereby safe; that is why remote administration,
//! file sharing and databases are `sensitive` and are listed with business
//! services rather than folded away.
//!
//! The table is deliberately small and fixed. Rules that need more evidence
//! than a port are narrowed by address or range:
//! - Windows dynamic RPC is a *candidate* only for TCP 49664–49679 on a
//!   wildcard address, where Windows' own services bind; any other high port
//!   is unknown.
//! - UDP 51820 is "WireGuard-compatible", never a particular product.
//! - DNS on 127.0.0.53/54 is the local stub resolver; DNS on an overlay
//!   address is an overlay resolver candidate; DNS elsewhere is plain DNS.

use std::net::IpAddr;

use serde::Serialize;

/// The suggestion for one endpoint.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    /// A short display name, fixed text from this table (never agent input).
    pub name: &'static str,
    /// `os` (an ordinary operating system service), `sensitive` (remote
    /// administration, file sharing, databases, mail relays), `web`,
    /// `overlay` (VPN, overlay networking) or `service` (other common
    /// services).
    pub group: &'static str,
    /// `suggested` (the usual occupant of this port and scope) or
    /// `candidate` (weaker: one of several things it may be).
    pub certainty: &'static str,
    /// Always `port`: inferred from protocol, port and scope. The field lets
    /// a later observed source (a process) be told apart.
    pub basis: &'static str,
}

const fn hint(name: &'static str, group: &'static str) -> Hint {
    Hint { name, group, certainty: "suggested", basis: "port" }
}

const fn candidate(name: &'static str, group: &'static str) -> Hint {
    Hint { name, group, certainty: "candidate", basis: "port" }
}

/// The node's system, as far as the table cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Linux,
    Windows,
}

impl System {
    /// Windows nodes are told apart by `os`, as everywhere in the fork.
    pub fn of(os: &str) -> System {
        if os.starts_with("Windows") {
            System::Windows
        } else {
            System::Linux
        }
    }
}

fn overlay(ip: IpAddr) -> bool {
    super::class(ip) == "overlay"
}

fn stub(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if v4.octets() == [127, 0, 0, 53] || v4.octets() == [127, 0, 0, 54])
}

/// The suggestion for `proto` (`t`/`u`), `port` bound on `ip`, or None when
/// nothing about it says more than "a program listens here".
pub fn identify(sys: System, proto: &str, ip: IpAddr, port: u16) -> Option<Hint> {
    let tcp = proto == "t";
    let loopback = super::class(ip) == "loopback";
    let wildcard = ip.is_unspecified();
    // Both systems.
    let common = match (tcp, port) {
        (true, 22) => Some(hint("SSH", "sensitive")),
        (true, 25) if loopback => Some(hint("本机邮件（SMTP）", "os")),
        (true, 25 | 465 | 587) => Some(hint("SMTP", "sensitive")),
        (_, 53) if stub(ip) => Some(hint("本地 DNS 存根（systemd-resolved）", "os")),
        (_, 53) if overlay(ip) => Some(candidate("组网 DNS（如 NetBird）", "overlay")),
        (_, 53) => Some(hint("DNS", "service")),
        (true, 80 | 8080) => Some(hint("HTTP", "web")),
        (true, 443 | 8443) => Some(hint("HTTPS", "web")),
        (false, 443) => Some(hint("HTTP/3（QUIC）", "web")),
        (false, 123) => Some(hint("NTP", "os")),
        (false, 3478) => Some(hint("STUN", "overlay")),
        (false, 51820) => Some(candidate("WireGuard 兼容", "overlay")),
        (false, 5353) => Some(hint("mDNS", "os")),
        (_, 5355) => Some(hint("LLMNR", "os")),
        (true, 3306) => Some(hint("MySQL", "sensitive")),
        (true, 5432) => Some(hint("PostgreSQL", "sensitive")),
        (true, 6379) => Some(hint("Redis", "sensitive")),
        (true, 27017) => Some(hint("MongoDB", "sensitive")),
        (true, 3389) => Some(hint("远程桌面（RDP）", "sensitive")),
        (false, 3389) => Some(hint("远程桌面（RDP，UDP）", "sensitive")),
        _ => None,
    };
    if common.is_some() {
        return common;
    }
    match sys {
        System::Linux => match (tcp, port) {
            (false, 68) => Some(hint("DHCP 客户端", "os")),
            (false, 546) => Some(hint("DHCPv6 客户端", "os")),
            (false, 323) if loopback => Some(hint("Chrony 本机控制", "os")),
            (true, 631) if loopback => Some(hint("CUPS 打印（本机）", "os")),
            _ => None,
        },
        System::Windows => match (tcp, port) {
            (true, 135) => Some(hint("RPC 端点映射", "sensitive")),
            (false, 137) => Some(hint("NetBIOS 名称服务", "os")),
            (false, 138) => Some(hint("NetBIOS 数据报", "os")),
            (true, 139) => Some(hint("NetBIOS 会话", "sensitive")),
            (true, 445) => Some(hint("SMB 文件共享", "sensitive")),
            (false, 68) => Some(hint("DHCP 客户端", "os")),
            (false, 546) => Some(hint("DHCPv6 客户端", "os")),
            (false, 500) => Some(hint("IPsec（IKE）", "os")),
            (false, 4500) => Some(hint("IPsec NAT 穿透", "os")),
            (false, 1900) => Some(hint("SSDP", "os")),
            (false, 3702) => Some(hint("WS-Discovery", "os")),
            (true, 5040) => Some(hint("连接设备平台（CDP）", "os")),
            (true, 7680) => Some(hint("传递优化", "os")),
            (true, 5985 | 5986) => Some(hint("WinRM 远程管理", "sensitive")),
            (true, 47001) if loopback || wildcard => Some(hint("WinRM 本机监听", "os")),
            // Windows' own services (lsass, wininit, the event log, the
            // scheduler, the spooler, services.exe) take the first ports of
            // the dynamic range at boot, on every address. A candidate only:
            // any program can take one of these.
            (true, 49664..=49679) if wildcard => Some(candidate("动态 RPC（候选）", "os")),
            _ => None,
        },
    }
}
