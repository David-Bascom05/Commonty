//! A Linux computer's own side, the step that needs an administrator: every
//! program's traffic goes into one interface (`IFACE`), and what would leave
//! by another way is refused, whoever carries the interface or nobody. So the
//! app may end, crash or be updated, and nothing goes out beside it.
//!
//! No program of ours stays with these rights: systemd runs a short script of
//! the system's own tools, which holds the rules as they are and takes them
//! away once the interface is gone. The interface is the person's, so ending
//! it (`open_again`) needs no administrator.
//!
//! Commonty itself goes out directly, or it could not reach the box: what runs
//! in `SLICE` of the person's systemd, by the kernel's word.

use super::{DEVICE, NAMES};
use crate::packet::MTU;
use crate::tun;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::process::Command;

/// Begins like the private networks' interfaces, and is none of theirs: they
/// have eleven hex digits there
pub const IFACE: &str = "cmtyout";
/// The slice of the person's own systemd that goes out directly
pub const SLICE: &str = "commonty.slice";
/// What goes out directly keeps to this UDP port where it can: its route is
/// then right from the start, its packets as large as the network takes
pub const PORT: u16 = 7482;
/// Where the system's tools are, NixOS's first: an administrator's folders
/// alone. What this step's own environment names may be an AppImage's
pub const TOOLS: &str = "/run/current-system/sw/bin:/usr/sbin:/usr/bin:/sbin:/bin";
const UNIT: &str = "commonty-internet-through-home";
// the routing table and the mark, and the first of the rules' places
const TABLE: u32 = 7481;
const PERSIST: libc::c_ulong = 0x400454cb;

/// Refuses all that does not go into the interface. `direct`: with Commonty's
/// own let through, by where the kernel started it
fn rules(uid: u32, direct: bool) -> String {
    let group = format!("user.slice/user-{uid}.slice/user@{uid}.service/{SLICE}");
    let mark = if direct { format!("socket cgroupv2 level 4 \"{group}\" meta mark set {TABLE} ct mark set {TABLE}") } else { String::new() };
    let ([n4, n6], own) = (NAMES, DEVICE);
    format!(
        r#"table inet commonty-out
delete table inet commonty-out
table inet commonty-out {{
  chain pretends {{
    type filter hook prerouting priority raw; policy accept;
    iifname != {{ "lo", "{IFACE}" }} ip daddr {v4} drop
    iifname != {{ "lo", "{IFACE}" }} ip6 daddr {v6} drop
  }}
  chain back {{
    type filter hook prerouting priority mangle; policy accept;
    ct mark {TABLE} meta mark set {TABLE}
  }}
  chain direct {{
    type route hook output priority mangle; policy accept;
    {mark}
  }}
  chain names {{
    type nat hook output priority -100; policy accept;
    meta mark {TABLE} return
    oifname "lo" return
    meta nfproto ipv4 udp dport 53 dnat ip to {n4}
    meta nfproto ipv4 tcp dport 53 dnat ip to {n4}
    meta nfproto ipv6 udp dport 53 dnat ip6 to {n6}
    meta nfproto ipv6 tcp dport 53 dnat ip6 to {n6}
  }}
  chain from {{
    type nat hook postrouting priority 100; policy accept;
    meta mark {TABLE} oifname != "cmty*" masquerade
  }}
  chain out {{
    type filter hook output priority 0; policy drop;
    oifname {{ "lo", "{IFACE}" }} accept
    oifname "cmty*" accept
    meta mark {TABLE} accept
    meta skuid 0-999 udp sport 68 udp dport 67 accept
    meta skuid 0-999 udp sport 546 udp dport 547 accept
    icmpv6 type {{ nd-router-solicit, nd-neighbor-solicit, nd-neighbor-advert }} accept
    reject with icmpx type admin-prohibited
  }}
  # what counts: a name sent on to the box is given its way after `out` has
  # looked, which sees the one it had. Here each packet is where it leaves,
  # those of others that this computer passes on among them
  chain leaves {{
    type filter hook postrouting priority 0; policy drop;
    # never into itself, wherever the network's routes point
    meta mark {TABLE} oifname "{IFACE}" drop
    oifname {{ "lo", "{IFACE}" }} accept
    oifname "cmty*" accept
    meta mark {TABLE} accept
    meta skuid 0-999 udp sport 68 udp dport 67 accept
    meta skuid 0-999 udp sport 546 udp dport 547 accept
    icmpv6 type {{ nd-router-solicit, nd-neighbor-solicit, nd-neighbor-advert }} accept
  }}
}}
"#,
        v4 = own.v4,
        v6 = own.v6,
    )
}

/// What systemd runs: closes, says so, and holds it until the interface is
/// gone. Stopped or killed before that, it leaves everything closed, and
/// systemd starts it again. The interface may have gone meanwhile, so it looks
/// for that first, or nobody would take the rules away any more
fn script(uid: u32) -> String {
    let (own4, networks) = (NAMES[0], "100.64.0.0/10");
    let v6 = "[ -e /proc/net/if_inet6 ]";
    // Commonty's own, the private networks by the ways that are theirs alone
    // (never the default one), everything else
    let ways = |f: &str, networks: &str| {
        let (a, b, c, d) = (TABLE, TABLE + 1, TABLE + 2, TABLE + 3);
        format!(
            r#"  ip {f} route replace default dev {IFACE} table {TABLE} || return 1
  rule {f} {a} fwmark {TABLE} lookup main || return 1
  rule {f} {b} ipproto udp sport {PORT} lookup main || return 1
  rule {f} {c} to {networks} lookup main suppress_prefixlength 0 || return 1
  rule {f} {d} lookup {TABLE} || return 1
"#
        )
    };
    format!(
        r#"# the person's, for as long as they are signed in: then others use this computer
there() {{
  [ -e /sys/class/net/{IFACE} ] || return 1
  here || ! ip link del {IFACE}
}}
# a login that lingers is one of a person who has left, as limits.rs has it
here() {{
  [ -e /run/systemd/users/{uid} ] && ! grep -qx -e STATE=lingering -e STATE=closing /run/systemd/users/{uid}
}}
away() {{
  for f in -4 -6; do for n in {all}; do while ip $f rule del pref $n 2>/dev/null; do :; done; done; done
  ! nft list table inet commonty-out >/dev/null 2>&1 || nft delete table inet commonty-out
}}
group() {{ stat -c %i /sys/fs/cgroup/user.slice/user-{uid}.slice/user@{uid}.service/{SLICE} 2>/dev/null || echo none; }}
rules() {{
  if [ "$1" = none ]; then nft -f - <<'END'
{closed}END
  else nft -f - <<'END'
{open}END
  fi
}}
# one that is there stays: without it for a moment, a program is refused
rule() {{
  f=$1 n=$2; shift 2
  [ "$(ip $f rule show pref $n)" ] || ip $f rule add pref $n "$@"
}}
ways() {{
{four}  {v6} || return 0
{six}}}
if ! there; then away && systemd-notify --ready; exit; fi
had=$(group)
rules "$had" && ways || exit 1
resolvectl dns {IFACE} {own4} && resolvectl domain {IFACE} '~.' && resolvectl default-route {IFACE} yes
systemd-notify --ready
n=0
while there; do
  sleep 1
  now=$(group)
  if [ "$now" != "$had" ]; then rules "$now" && had=$now; fi
  n=$((n + 1))
  if [ $((n % 5)) = 0 ] && there; then
    nft list table inet commonty-out >/dev/null 2>&1 || rules "$had"
    ways
  fi
done
away
"#,
        closed = rules(uid, false),
        open = rules(uid, true),
        four = ways("-4", networks),
        six = ways("-6", "fd00::/8"),
        all = (TABLE..TABLE + 4).map(|n| n.to_string()).collect::<Vec<_>>().join(" "),
    )
}

fn said(c: &mut Command) -> io::Result<()> {
    let o = c.output()?;
    if o.status.success() {
        return Ok(());
    }
    Err(io::Error::other(format!("{}: {}", c.get_program().to_string_lossy(), String::from_utf8_lossy(&o.stderr).trim())))
}

fn tool(name: &str) -> Command {
    let mut c = Command::new(name);
    c.env_clear().env("PATH", TOOLS);
    c
}

fn alias(uid: u32) -> String {
    format!("commonty-out:{uid}")
}

/// Whether the interface is there, made for this user
pub fn made(uid: u32) -> bool {
    std::fs::read_to_string(format!("/sys/class/net/{IFACE}/ifalias")).is_ok_and(|a| a.trim() == alias(uid))
}

/// The privileged step, for the user who asked: closed when it returns. Where
/// it fails everything is as it was
pub fn close(uid: u32) -> io::Result<()> {
    let there = std::path::Path::new("/sys/class/net").join(IFACE).exists();
    if there && !made(uid) {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "another person of this computer has it on"));
    }
    let ip = |a: &str| said(tool("ip").args(a.split(' ')));
    // what it is made with, before anything is changed
    said(tool("nft").arg("--version")).map_err(|e| io::Error::new(e.kind(), format!("nftables is not there: {e}")))?;
    if !there {
        ip(&format!("tuntap add dev {IFACE} mode tun user {uid}"))?;
    }
    let done = (|| {
        ip(&format!("link set {IFACE} alias {}", alias(uid)))?;
        ip(&format!("link set {IFACE} mtu {MTU}"))?;
        ip(&format!("addr replace {}/32 dev {IFACE}", DEVICE.v4))?;
        if std::path::Path::new("/proc/net/if_inet6").exists() {
            ip(&format!("-6 addr replace {}/128 dev {IFACE} nodad", DEVICE.v6))?;
        }
        ip(&format!("link set {IFACE} up"))?;
        // so that answers to what goes out directly are taken where a system
        // checks from where a packet may come
        std::fs::write("/proc/sys/net/ipv4/conf/all/src_valid_mark", "1")?;
        // one left from before stays closed while it is replaced
        let _ = said(tool("systemctl").args(["stop", UNIT]));
        let _ = said(tool("systemctl").args(["reset-failed", UNIT]));
        let path = format!("PATH={TOOLS}");
        let how = ["Type=notify", "NotifyAccess=all", "Restart=on-failure", "RestartForceExitStatus=SIGHUP SIGINT SIGPIPE SIGTERM", "RestartSec=1", "StartLimitIntervalSec=0", "NoNewPrivileges=yes", "ProtectHome=yes", "ProtectSystem=strict", "PrivateTmp=yes"];
        let mut c = tool("systemd-run");
        c.args(["--collect", "--quiet", "--unit", UNIT, "--description", "Internet through home: nothing leaves another way", "-E", &path]);
        c.args(how.iter().flat_map(|h| ["-p", *h])).args(["sh", "-c", &script(uid)]);
        said(&mut c)
    })();
    if done.is_err() && !there {
        let _ = said(tool("systemctl").args(["stop", UNIT]));
        let _ = ip(&format!("link del {IFACE}"));
        for f in ["-4", "-6"] {
            for n in TABLE..TABLE + 4 {
                while ip(&format!("{f} rule del pref {n}")).is_ok() {}
            }
        }
        let _ = said(tool("nft").args(["delete", "table", "inet", "commonty-out"]));
    }
    done
}

/// The interface, for the user it was made for
pub fn open(uid: u32) -> io::Result<OwnedFd> {
    if !made(uid) {
        return Err(io::ErrorKind::NotFound.into());
    }
    tun::open(IFACE)
}

/// "Use this connection instead": the interface goes, and within a second or
/// two the rest with it. By whoever has it open, with no other rights
pub fn open_again(fd: OwnedFd) -> io::Result<()> {
    // SAFETY: an open interface's descriptor, and a number
    if unsafe { libc::ioctl(fd.as_raw_fd(), PERSIST as _, 0) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
