// The way-out program (`commonty-storage-box way-out <socket>`), as its own
// user behind a firewall of its own (os/services/storage): it opens the
// connections of the box owner's devices to the internet, and is told by the
// storage service only what the line does and where the home is known. It
// refuses by itself what the firewall refuses too, except the home's networks
// on public addresses, which the firewall alone knows.
use commonty_compute_core::egress;
use commonty_network::out::frames::{self, Frame};
use commonty_network::out::share::Share;
use commonty_network::out::way::{self, Reach};
use commonty_network::out::{link, DEVICE, MOST_DEVICES, NAMES};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, RwLock};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;

/// the firewall's table
pub const TABLE: &str = "commonty-way-out";
const DNS: u16 = 53;

/// The addresses the home is known by outside
pub type Home = Arc<RwLock<Vec<IpAddr>>>;

/// Where a connection may go: names to the box's own name servers, else
/// public addresses only, never the home from outside and never port 25
pub fn reach(home: Home, names: impl Fn() -> Vec<IpAddr> + Send + Sync + 'static) -> Reach {
    Arc::new(move |at| {
        let ip = at.ip().to_canonical();
        if NAMES.contains(&ip) {
            return (at.port() == DNS).then(&names)?.first().map(|a| SocketAddr::new(*a, DNS));
        }
        let of_home = home.read().unwrap_or_else(|e| e.into_inner()).contains(&ip);
        (egress::public(ip) && !of_home && !egress::MAIL_PORTS.contains(&at.port())).then_some(SocketAddr::new(ip, at.port()))
    })
}

/// The name servers the box asks: systemd's own when it runs, else those of
/// resolv.conf
pub fn name_servers() -> std::io::Result<Vec<IpAddr>> {
    for f in ["/run/systemd/resolve/resolv.conf", "/etc/resolv.conf"] {
        if let Some(b) = commonty_storage::kept::read(Path::new(f))? {
            return Ok(servers_in(&String::from_utf8_lossy(&b)));
        }
    }
    Ok(vec![])
}

fn servers_in(conf: &str) -> Vec<IpAddr> {
    // one with a link's name (fe80::1%eth0) cannot be asked from here
    conf.lines().filter_map(|l| l.trim().strip_prefix("nameserver")?.trim().parse().ok()).collect()
}

pub fn firewall(uid: u32) -> String {
    egress::nft_way_out(TABLE, uid)
}

/// The home's networks and name servers for the firewall, from the box's
/// routes and resolv.conf now
pub fn home() -> Result<String, String> {
    let routes = |v: &str| -> Result<String, String> {
        // `table all` lists both families unless one is named
        let out = Command::new("ip").args([v, "-j", "route", "show", "table", "all"]).output().map_err(|e| format!("ip: {e}"))?;
        if !out.status.success() {
            return Err(format!("ip route: {}", String::from_utf8_lossy(&out.stderr)));
        }
        String::from_utf8(out.stdout).map_err(|_| "ip route: not UTF-8".into())
    };
    let (l4, l6) = egress::on_link(&routes("-4")?, &routes("-6")?)?;
    let l6: std::collections::BTreeSet<String> = l6.iter().map(|n| egress::whole_home(n)).collect();
    Ok(egress::lan_update(TABLE, &l4, &l6.into_iter().collect::<Vec<_>>()) + &egress::names_update(TABLE, &name_servers().map_err(|e| format!("resolv.conf: {e}"))?))
}

/// Never returns
pub async fn run(socket: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::remove_file(socket);
    let l = UnixListener::bind(socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o660)).map_err(|e| e.to_string())?;
    serve(l, |home| reach(home, || name_servers().unwrap_or_default())).await;
    Ok(())
}

/// Each connection of the storage service is one device's
pub async fn serve(l: UnixListener, reach: impl Fn(Home) -> Reach) {
    let share = Arc::new(Share::default());
    // as one that ends may overlap with the one that takes its place
    let room = Arc::new(tokio::sync::Semaphore::new(2 * MOST_DEVICES));
    let mut way = 0u64;
    loop {
        let s = match l.accept().await {
            Ok((s, _)) => s,
            Err(e) => {
                eprintln!("way out: {e}");
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                continue;
            }
        };
        let Ok(one) = room.clone().try_acquire_owned() else { continue };
        way += 1;
        let home = Home::default();
        let (share, reach) = (share.clone(), reach(home.clone()));
        tokio::spawn(async move {
            let _one = one;
            device(s, way, share.clone(), home, reach).await;
            share.gone(way);
        });
    }
}

async fn device(s: UnixStream, way: u64, share: Arc<Share>, home: Home, reach: Reach) {
    let (mut read, mut write) = s.into_split();
    // where the home is comes before any packet
    match frames::read(&mut read).await {
        Ok(Frame::Home(a)) => *home.write().unwrap_or_else(|e| e.into_inner()) = a,
        _ => return,
    }
    let (from_device, packets) = mpsc::channel(link::QUEUE);
    let (to_device, mut out) = mpsc::channel(link::QUEUE);
    let hears = async {
        while let Ok(f) = frames::read(&mut read).await {
            match f {
                // no room: lost, as on any network
                Frame::Packet(p) => drop(from_device.try_send(p)),
                Frame::Line(l) => share.hear(way, l.answer, l.sent, l.lost),
                Frame::Home(a) => *home.write().unwrap_or_else(|e| e.into_inner()) = a,
            }
        }
    };
    let says = async {
        while let Some(p) = out.recv().await {
            if frames::write(&mut write, &Frame::Packet(p)).await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        _ = hears => {}
        _ = says => {}
        _ = way::carry(DEVICE, packets, to_device, share.clone(), reach, way::MOST) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_internet_is_reached_and_names_only_by_name_servers() {
        let home: Home = Arc::new(RwLock::new(vec!["81.2.69.142".parse().unwrap()]));
        let r = reach(home.clone(), || vec!["192.168.1.1".parse().unwrap()]);
        let to = |a: &str| r(a.parse().unwrap()).map(|a| a.to_string());
        for a in ["93.184.215.14:443", "93.184.215.14:587", "8.8.8.8:53", "[2606:2800::1]:80"] {
            assert_eq!(to(a).as_deref(), Some(a));
        }
        for a in [
            "192.168.1.1:53", "192.168.1.1:80", "10.0.0.1:443", "127.0.0.1:22", "100.99.0.1:22", "169.254.169.254:80",
            "[::1]:22", "[fe80::1]:80", "[fd00::1]:80", "[::ffff:192.168.1.1]:80", "[64:ff9b::c0a8:101]:80", "224.0.0.251:5353",
            "93.184.215.14:25", "[2606:2800::1]:25",
            // the home from outside
            "81.2.69.142:443", "[::ffff:81.2.69.142]:80",
            // the name servers' address answers nothing else
            "198.18.0.1:80", "198.18.0.2:53",
        ] {
            assert_eq!(to(a), None, "{a}");
        }
        assert_eq!(to("198.18.0.1:53").as_deref(), Some("192.168.1.1:53"));
        assert_eq!(to("[fd63:6f6d:6d6f:6e::1]:53").as_deref(), Some("192.168.1.1:53"));
        home.write().unwrap().push("93.184.215.14".parse().unwrap());
        assert_eq!(to("93.184.215.14:443"), None, "the home moved there");
        assert_eq!(reach(home, Vec::new)("198.18.0.1:53".parse().unwrap()), None);
    }

    #[test]
    fn name_servers_are_read_from_resolv_conf() {
        let t = "# by dhcp\nsearch lan\nnameserver 192.168.1.1\n nameserver fe80::1%eth0\nnameserver 2a02::53\noptions edns0\n";
        assert_eq!(servers_in(t), ["192.168.1.1".parse::<IpAddr>().unwrap(), "2a02::53".parse().unwrap()]);
    }
}
