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

fn ask(socket: &Path, line: &str) -> Result<serde_json::Value, String> {
    let mut s = UnixStream::connect(socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    s.set_read_timeout(Some(WORK)).map_err(|e| e.to_string())?;
    writeln!(s, "{line}").map_err(|e| e.to_string())?;
    let mut answer = String::new();
    BufReader::new(s).read_line(&mut answer).map_err(|e| e.to_string())?;
    serde_json::from_str(&answer).map_err(|e| format!("the answer: {e}"))
}

/// One signed order to the compute service; what came of it, for the
/// controller (`compute::Done`). An order the service took already (the
/// agent asked again after a restart) is judged from what the box holds.
pub fn hand_on(socket: &Path, order: &commonty_control_worker::wire::Envelope) -> commonty_control_worker::compute::Done {
    let seq = order.sequence;
    let line = match serde_json::to_string(order) {
        Ok(l) => l,
        Err(e) => return commonty_control_worker::compute::Done { seq, error: Some(e.to_string()) },
    };
    let error = match ask(socket, &line) {
        Ok(v) if v.get("ok").is_some() => None,
        Ok(v) if v["stale"] == true => ask(socket, r#"{"ask":"status"}"#).ok().and_then(|s| judged(&order.payload, &s["ok"])),
        Ok(v) => Some(v["error"].as_str().unwrap_or("no answer").to_string()),
        // the service did not answer: nothing done is known, so it is told
        Err(e) => Some(e),
    };
    commonty_control_worker::compute::Done { seq, error }
}

/// Whether what the box holds (its status) is what an order taken earlier
/// meant: None when it is, else what is not
pub fn judged(order: &str, status: &serde_json::Value) -> Option<String> {
    let o: serde_json::Value = serde_json::from_str(order).ok()?;
    let id = o.get("id").or_else(|| o.get("settings").and_then(|s| s.get("id")))?.as_str()?;
    let held = status["computers"].as_array().and_then(|l| l.iter().find(|c| c["id"] == id));
    let ok = match (o["do"].as_str()?, held) {
        ("purge", h) => h.is_none(),
        (_, None) => false,
        ("create" | "stop" | "save-now" | "resize" | "rebuild", Some(_)) => true,
        ("start", Some(c)) => c["running"] == true,
        ("delete", Some(c)) => !c["trashed"].is_null(),
        ("restore", Some(c)) => c["trashed"].is_null(),
        _ => true,
    };
    (!ok).then(|| "the box does not hold it as ordered".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_order_taken_before_is_judged_from_the_box() {
        let status = serde_json::json!({"computers": [
            {"id": "0123456789abcdef", "running": true, "trashed": null},
            {"id": "1123456789abcdef", "running": false, "trashed": 5},
        ]});
        let j = |o: serde_json::Value| judged(&o.to_string(), &status);
        assert_eq!(j(serde_json::json!({"do": "create", "settings": {"id": "0123456789abcdef"}})), None);
        assert_eq!(j(serde_json::json!({"do": "start", "id": "0123456789abcdef"})), None);
        assert!(j(serde_json::json!({"do": "start", "id": "1123456789abcdef"})).is_some(), "not running");
        assert_eq!(j(serde_json::json!({"do": "delete", "id": "1123456789abcdef"})), None);
        assert!(j(serde_json::json!({"do": "restore", "id": "1123456789abcdef"})).is_some());
        assert_eq!(j(serde_json::json!({"do": "purge", "id": "2123456789abcdef"})), None);
        assert!(j(serde_json::json!({"do": "purge", "id": "1123456789abcdef"})).is_some(), "still there");
        assert!(j(serde_json::json!({"do": "create", "settings": {"id": "2123456789abcdef"}})).is_some(), "never made");
    }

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
