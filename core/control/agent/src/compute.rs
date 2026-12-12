//! The box's remote computers (docs/design/compute.md): the controller's
//! orders handed to the compute service, which checks each itself
//! (commonty-compute-box, order.rs), and the OS images built here, which
//! placement needs to know of (protocol::Observed).
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

/// where the compute service takes orders (its group's)
pub const SOCKET: &str = "/run/commonty-compute/orders.sock";
/// the OS images the box built, one <os>.qcow2 each (os/services/compute)
pub const IMAGES: &str = "/var/lib/commonty-compute-images";
/// an order's work (a disk made, a computer started) takes this long at most
const WORK: Duration = Duration::from_secs(600);

/// The OS images ready here, sorted
pub fn images(dir: &Path) -> Vec<String> {
    commonty_control_worker::compute::OSES
        .iter()
        .filter(|os| dir.join(format!("{os}.qcow2")).exists())
        .map(|os| os.to_string())
        .collect()
}

/// One signed order to the compute service; its answer
pub fn hand_on(socket: &Path, order: &commonty_control_worker::wire::Envelope) -> Result<String, String> {
    let mut s = UnixStream::connect(socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    s.set_read_timeout(Some(WORK)).map_err(|e| e.to_string())?;
    writeln!(s, "{}", serde_json::to_string(order).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&line).map_err(|e| format!("the answer: {e}"))?;
    match v.get("ok") {
        Some(ok) => Ok(ok.to_string()),
        None => Err(v["error"].as_str().unwrap_or("no answer").to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_images_ready() {
        let dir = std::env::temp_dir().join(format!("commonty-compute-images-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(images(&dir).is_empty());
        std::fs::write(dir.join("nixos.qcow2"), b"").unwrap();
        std::fs::write(dir.join("nixos.qcow2.next"), b"").unwrap();
        assert_eq!(images(&dir), vec!["nixos"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
