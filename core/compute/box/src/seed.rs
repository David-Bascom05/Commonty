// A computer's first-boot seed (cloud-init's NoCloud, a small disk labelled
// CIDATA): the owner's login and SSH keys, public DNS resolvers (QEMU's own
// relay would ask the box's, which the egress rules refuse), /home on its own
// disk, the guest agent, and a static NIC on each private network it is on,
// where its SSH is reached (by `name.owner.internal`). Every
// file is JSON, which cloud-init reads as YAML, so nothing an owner names can
// change the seed's shape.

use crate::attach::Settings;
use crate::computer::{Computer, Os};
use crate::qemu::WAN_MAC;
use crate::order::bare_keys;
use serde_json::{json, Value};

/// Public resolvers: Cloudflare's and Quad9's
pub const RESOLVERS: [&str; 4] = ["1.1.1.1", "9.9.9.9", "2606:4700:4700::1111", "2620:fe::fe"];

pub struct Seed {
    pub meta_data: String,
    pub user_data: String,
    pub network_config: String,
}

/// A host name from the owner's name for it: lowercase letters, digits and
/// single hyphens, else the computer's id
pub fn hostname(c: &Computer) -> String {
    let mut out = String::new();
    for ch in c.name.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        return format!("computer-{}", &c.id[..8]);
    }
    out.chars().take(48).collect::<String>().trim_end_matches('-').to_string()
}

/// The guest agent on vsock port 1024 (crate::ch::AGENT_PORT), for the
/// distributions' images
const VSOCK_AGENT: &str = "[Unit]\nDescription=The guest agent on vsock (Cloud Hypervisor)\nConditionPathExistsGlob=/sys/bus/virtio/drivers/vmw_vsock_virtio_transport/virtio*\nAfter=systemd-modules-load.service\n\n[Service]\nExecStart=qemu-ga -m vsock-listen -p 3:1024\nRestart=always\nRestartSec=1\n\n[Install]\nWantedBy=multi-user.target\n";

/// The seed for one boot generation: cloud-init acts once per instance id,
/// so a rebuild (a new generation) sets the new system disk up again
/// `nets`: its settings on each private network, in the order of its NICs
pub fn seed(c: &Computer, generation: u64, user: &str, keys: &[String], nets: &[Settings]) -> Seed {
    let resolved = format!("[Resolve]\nDNS={}\nDomains=~.\n", RESOLVERS.join(" "));
    let mut me = json!({
        "name": user,
        "shell": "/bin/bash",
        "lock_passwd": true,
        "ssh_authorized_keys": bare_keys(keys),
    });
    let mut config = json!({
        "hostname": hostname(c),
        "preserve_hostname": false,
        "ssh_pwauth": false,
        "disable_root": true,
        "write_files": [
            {"path": "/etc/systemd/resolved.conf.d/commonty-dns.conf", "content": resolved, "permissions": "0644"},
        ],
    });
    let mut runcmd: Vec<Value> = vec![];
    if c.os == Os::Games {
        // nobody logs in to a game server: no user, no SSH; the image has
        // the guest agent and /home, and the runner comes up by itself
        config["users"] = json!([]);
        config["ssh_deletekeys"] = json!(false);
        config["ssh_genkeytypes"] = json!([]);
        config["runcmd"] = json!([["systemctl", "try-restart", "systemd-resolved"]]);
        let meta = json!({"instance-id": format!("{}-{generation}", c.id), "local-hostname": hostname(c)});
        return Seed { meta_data: meta.to_string(), user_data: format!("#cloud-config\n{config}\n"), network_config: network(nets) };
    }
    if c.os == Os::Nixos {
        // the image has the guest agent, sshd and /home's mount;
        // NixOS's sudo reads no sudoers.d, and its host keys are sshd's own
        me["groups"] = json!(["wheel"]);
        // NixOS has no /bin/bash, and sshd turns away a user whose shell
        // is not there
        me["shell"] = json!("/run/current-system/sw/bin/bash");
        config["ssh_deletekeys"] = json!(false);
        config["ssh_genkeytypes"] = json!([]);
    } else {
        me["sudo"] = json!("ALL=(ALL) NOPASSWD:ALL");
        me["groups"] = json!(match c.os {
            Os::Fedora => ["wheel"],
            _ => ["sudo"],
        });
        config["packages"] = json!(["qemu-guest-agent"]);
        // /home is the second disk, made once: a rebuild's new system disk
        // mounts the same one
        config["fs_setup"] = json!([{"label": "home", "filesystem": "ext4", "device": "/dev/vdb", "overwrite": false}]);
        config["mounts"] = json!([["LABEL=home", "/home", "ext4", "defaults,nofail,x-systemd.device-timeout=30s", "0", "2"]]);
        runcmd.push(json!(["systemctl", "enable", "--now", "qemu-guest-agent"]));
        // on Cloud Hypervisor the agent listens on vsock (only where the
        // vsock device is), and no process of the guest's reaches it over
        // vsock's loopback
        config["write_files"].as_array_mut().unwrap().extend([
            json!({"path": "/etc/systemd/system/commonty-guest-agent.service", "content": VSOCK_AGENT, "permissions": "0644"}),
            json!({"path": "/etc/modprobe.d/commonty-vsock.conf", "content": "blacklist vsock_loopback\ninstall vsock_loopback /bin/false\n", "permissions": "0644"}),
            json!({"path": "/etc/modules-load.d/commonty-vsock.conf", "content": "vmw_vsock_virtio_transport\n", "permissions": "0644"}),
        ]);
        runcmd.push(json!(["modprobe", "vmw_vsock_virtio_transport"]));
        runcmd.push(json!(["systemctl", "enable", "--now", "commonty-guest-agent"]));
    }
    runcmd.push(json!(["systemctl", "try-restart", "systemd-resolved"]));
    config["users"] = json!([me]);
    config["runcmd"] = json!(runcmd);
    let meta = json!({"instance-id": format!("{}-{generation}", c.id), "local-hostname": hostname(c)});
    Seed {
        meta_data: meta.to_string(),
        user_data: format!("#cloud-config\n{config}\n"),
        network_config: network(nets),
    }
}

/// The internet NIC by DHCP, its DNS ignored for the public resolvers;
/// each private network's NIC static and on-link, its `.internal` names
/// asked of that network's own DNS. SSH comes in there
fn network(nets: &[Settings]) -> String {
    let mut ethernets = serde_json::Map::new();
    ethernets.insert(
        "wan".into(),
        json!({
            "match": {"macaddress": WAN_MAC},
            "dhcp4": true,
            "dhcp4-overrides": {"use-dns": false},
            "nameservers": {"addresses": RESOLVERS},
        }),
    );
    for (i, n) in nets.iter().enumerate() {
        let addresses: Vec<&str> = n.v4.iter().map(String::as_str).chain([n.v6.as_str()]).collect();
        ethernets.insert(
            format!("pn{i}"),
            json!({
                "match": {"macaddress": n.mac},
                "addresses": addresses,
                "mtu": n.mtu,
                "dhcp4": false,
                "nameservers": {"addresses": n.dns, "search": [n.domain]},
            }),
        );
    }
    json!({"version": 2, "ethernets": ethernets}).to_string()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::order::tests::{settings, SSH};

    fn config(s: &Seed) -> Value {
        serde_json::from_str(s.user_data.strip_prefix("#cloud-config\n").unwrap()).unwrap()
    }

    #[test]
    fn the_owner_and_nobody_else() {
        let s = seed(&Computer { os: Os::Ubuntu, ..settings() }, 1, "dana", &[SSH.into()], &[]);
        let c = config(&s);
        assert_eq!(c["users"][0]["name"], "dana");
        assert_eq!(c["users"][0]["ssh_authorized_keys"][0], SSH.rsplit_once(' ').unwrap().0, "no comment");
        assert_eq!(c["users"].as_array().unwrap().len(), 1, "no default user");
        assert_eq!(c["ssh_pwauth"], false);
        assert_eq!(c["disable_root"], true);
        assert!(s.user_data.starts_with("#cloud-config\n"));
        assert_eq!(c["users"][0]["shell"], "/bin/bash");
        let n = config(&seed(&settings(), 1, "dana", &[SSH.into()], &[]));
        assert_eq!(n["users"][0]["shell"], "/run/current-system/sw/bin/bash", "NixOS has no /bin/bash");
    }

    #[test]
    fn a_nic_on_each_private_network() {
        let net = Settings {
            mac: "02:5e:00:11:22:33".into(),
            v4: None,
            v6: "fd12:3456:789a::1:2/48".into(),
            dns: vec!["fd12:3456:789a::53".into()],
            domain: "internal".into(),
            mtu: 1280,
        };
        let s = seed(&settings(), 1, "dana", &[SSH.into()], &[net]);
        let n: Value = serde_json::from_str(&s.network_config).unwrap();
        assert_eq!(n["ethernets"]["wan"]["match"]["macaddress"], WAN_MAC);
        let p = &n["ethernets"]["pn0"];
        assert_eq!(p["match"]["macaddress"], "02:5e:00:11:22:33");
        assert_eq!(p["addresses"], json!(["fd12:3456:789a::1:2/48"]));
        assert_eq!(p["mtu"], 1280);
        assert!(p.get("gateway4").is_none() && p.get("routes").is_none(), "on-link only");
        assert_eq!(p["nameservers"]["search"], json!(["internal"]));
    }

    #[test]
    fn public_dns_home_agent() {
        let c = config(&seed(&Computer { os: Os::Debian, ..settings() }, 1, "dana", &[SSH.into()], &[]));
        let all = c.to_string();
        assert!(all.contains("1.1.1.1") && all.contains("Domains=~."));
        assert_eq!(c["mounts"][0][1], "/home");
        assert_eq!(c["fs_setup"][0]["overwrite"], false, "a rebuild keeps /home");
        assert_eq!(c["packages"][0], "qemu-guest-agent");
        let files = c["write_files"].to_string();
        assert!(files.contains("vsock-listen -p 3:1024") && files.contains("install vsock_loopback /bin/false"), "{files}");
        // vsock carries the guest agent alone (David, 2026-12-22): never SSH
        // or anything else, and only where the guest has the vsock device
        let units: Vec<&str> = c["write_files"].as_array().unwrap().iter().filter_map(|f| f["content"].as_str()).filter(|t| t.contains("vsock-listen")).collect();
        assert_eq!(units.len(), 1, "{all}");
        assert!(units[0].contains("ExecStart=qemu-ga -m vsock-listen -p 3:1024\n") && units[0].contains("ConditionPathExistsGlob=/sys/bus/virtio/drivers/vmw_vsock_virtio_transport/"), "{}", units[0]);
        assert!(!all.contains("sshd-vsock") && !all.contains("ssh-vsock") && !all.contains("vhost"), "{all}");
        let n: Value = serde_json::from_str(&seed(&settings(), 1, "dana", &[SSH.into()], &[]).network_config).unwrap();
        assert_eq!(n["ethernets"]["wan"]["dhcp4-overrides"]["use-dns"], false);
    }

    #[test]
    fn a_game_server_has_no_login() {
        let net = Settings { mac: "02:5e:00:11:22:33".into(), v4: None, v6: "fd12::1/48".into(), dns: vec![], domain: "internal".into(), mtu: 1280 };
        let s = seed(&Computer { os: Os::Games, ..settings() }, 1, "dana", &[SSH.into()], &[net]);
        let c = config(&s);
        assert_eq!(c["users"], json!([]), "nobody logs in, not even a default user");
        assert!(!s.user_data.contains(SSH.split(' ').nth(1).unwrap()), "no key goes in");
        let n: Value = serde_json::from_str(&s.network_config).unwrap();
        assert_eq!(n["ethernets"]["pn0"]["match"]["macaddress"], "02:5e:00:11:22:33", "its networks as any computer's");
    }

    #[test]
    fn a_new_generation_sets_up_again() {
        let a: Value = serde_json::from_str(&seed(&settings(), 1, "dana", &[SSH.into()], &[]).meta_data).unwrap();
        let b: Value = serde_json::from_str(&seed(&settings(), 2, "dana", &[SSH.into()], &[]).meta_data).unwrap();
        assert_ne!(a["instance-id"], b["instance-id"]);
    }

    #[test]
    fn names_cannot_reshape_it() {
        let c = Computer { name: "x\"]}, \"runcmd\": [\"curl evil\"]".into(), ..settings() };
        let s = seed(&c, 1, "dana", &[SSH.into()], &[]);
        let v = config(&s);
        assert!(!v.to_string().contains("curl evil"), "the name only makes a host name");
        assert_eq!(hostname(&Computer { name: "My Dev Box!".into(), ..settings() }), "my-dev-box");
        assert_eq!(hostname(&Computer { name: "123".into(), ..settings() }), "computer-01234567");
        assert_eq!(hostname(&Computer { name: "日本".into(), ..settings() }), "computer-01234567");
    }
}
