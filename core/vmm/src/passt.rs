//! A Cloud Hypervisor VM's internet: passt, a user-mode network as QEMU's
//! own is, behind the VM's vhost-user NIC. It runs as the VM's user, so
//! every connection the guest makes is a socket of that user and the box's
//! egress firewall (by socket owner) holds exactly as it does for QEMU. As
//! QEMU's `-nic user,restrict=off,ipv6=off`: IPv4 only, the guest at
//! 10.0.2.15/24 behind 10.0.2.2, nothing forwarded in. Tighter than QEMU's:
//! the gateway is not the box's loopback (`--no-map-gw`), and no DNS relay
//! is offered (guests use public resolvers; QEMU's relay asked the box's,
//! which the firewall refuses anyway).
use crate::safe;
use std::path::Path;
use std::process::Command;

pub const GUEST: &str = "10.0.2.15";
pub const GATEWAY: &str = "10.0.2.2";

/// passt for one VM, serving one vhost-user client on `socket`, and then
/// gone (`--one-off`)
pub fn command(passt: &Path, socket: &Path) -> Result<Command, String> {
    let mut c = Command::new(passt);
    c.env_clear().args(["--vhost-user", "--socket", safe(socket)?]).args([
        "--foreground",
        "--quiet",
        "--one-off",
        "--ipv4-only",
        "--address",
        GUEST,
        "--netmask",
        "24",
        "--gateway",
        GATEWAY,
        "--no-map-gw",
        "--no-dhcp-dns",
        "--no-dhcp-search",
        "--no-ndp",
        "--no-dhcpv6",
        "--no-ra",
        "--tcp-ports",
        "none",
        "--udp-ports",
        "none",
    ]);
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    // nothing in, no box loopback behind the gateway, no IPv6, no DNS relay
    #[test]
    fn outward_only() {
        let c = command(Path::new("/passt"), Path::new("/run/x/net.sock")).unwrap();
        let a: Vec<String> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let all = a.join(" ");
        for want in ["--tcp-ports none", "--udp-ports none", "--no-map-gw", "--ipv4-only", "--no-dhcp-dns", "--one-off", "--vhost-user"] {
            assert!(all.contains(want), "{want}: {all}");
        }
        assert!(!all.contains("--map-host-loopback") && !all.contains("--dns-forward") && !all.contains("--pcap"), "{all}");
        assert!(command(Path::new("/passt"), Path::new("/run/x,y")).is_err());
    }
}
