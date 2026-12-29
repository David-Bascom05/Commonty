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
    let mut ready: Vec<String> = commonty_control_worker::compute::OSES
        .iter()
        .filter(|os| dir.join(format!("{os}.qcow2")).exists())
        .map(|os| os.to_string())
        .collect();
    ready.sort();
    ready
}

fn ask(socket: &Path, line: &str) -> Result<serde_json::Value, String> {
    let mut s = UnixStream::connect(socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    s.set_read_timeout(Some(WORK)).map_err(|e| e.to_string())?;
    writeln!(s, "{line}").map_err(|e| e.to_string())?;
    let mut answer = String::new();
    BufReader::new(s).read_line(&mut answer).map_err(|e| e.to_string())?;
    serde_json::from_str(&answer).map_err(|e| format!("the answer: {e}"))
}

/// What the box's status says of an order: held as ordered, not held, or
/// nothing known (the status or the order does not read, or a verb this
/// agent does not know)
#[derive(Debug, PartialEq, Eq)]
pub enum Judged {
    Held,
    NotHeld,
    Unknown(String),
}

/// One signed order to the compute service; what came of it, for the
/// controller (`compute::Done`). Fails closed: only the service's own
/// answer, or what its status shows, counts as done. A refusal is checked
/// against the status too (a purge of a computer the box never had, or a
/// create of one it has, is what was ordered); an order taken already (the
/// agent asked again after a restart) or one the service never answered is
/// judged from the status alone, and told as unknown when that cannot be.
pub fn hand_on(socket: &Path, order: &commonty_control_worker::wire::Envelope) -> commonty_control_worker::compute::Done {
    use commonty_control_worker::compute::Done;
    let seq = order.sequence;
    let unknown = |e: String| Done { seq, error: Some(format!("outcome unknown: {e}")), unknown: true };
    let line = match serde_json::to_string(order) {
        Ok(l) => l,
        Err(e) => return unknown(e.to_string()),
    };
    let status = || match ask(socket, r#"{"ask":"status"}"#) {
        Ok(s) if s.get("ok").is_some() => judged(&order.payload, &s["ok"]),
        Ok(s) => Judged::Unknown(s["error"].as_str().unwrap_or("no status").to_string()),
        Err(e) => Judged::Unknown(e),
    };
    match ask(socket, &line) {
        Ok(v) if v.get("ok").is_some() => Done { seq, error: None, unknown: false },
        // a definite refusal, unless the box holds it as ordered anyway
        Ok(v) if v["stale"] != true => {
            let refused = v["error"].as_str().unwrap_or("refused, with no reason").to_string();
            match status() {
                Judged::Held => Done { seq, error: None, unknown: false },
                _ => Done { seq, error: Some(refused), unknown: false },
            }
        }
        // taken before, or never answered: the status says
        answer => match status() {
            Judged::Held => Done { seq, error: None, unknown: false },
            Judged::NotHeld => Done { seq, error: Some("the box does not hold it as ordered".into()), unknown: false },
            Judged::Unknown(e) => unknown(match answer {
                Err(first) => format!("{first}; the status: {e}"),
                Ok(_) => format!("the status: {e}"),
            }),
        },
    }
}

/// Whether what the box holds (its status) is what an order meant
pub fn judged(order: &str, status: &serde_json::Value) -> Judged {
    let Ok(o) = serde_json::from_str::<serde_json::Value>(order) else { return Judged::Unknown("the order does not read".into()) };
    let Some(id) = o.get("id").or_else(|| o.get("settings").and_then(|s| s.get("id"))).and_then(|i| i.as_str()) else {
        return Judged::Unknown("the order names no computer".into());
    };
    let Some(list) = status["computers"].as_array() else { return Judged::Unknown("the status does not read".into()) };
    let held = list.iter().find(|c| c["id"] == id);
    let ok = match (o["do"].as_str().unwrap_or(""), held) {
        ("purge" | "discard", h) => h.is_none(),
        ("create" | "start" | "stop" | "delete" | "restore" | "leave" | "stay" | "arrive", None) => false,
        ("create", Some(_)) => true,
        ("start", Some(c)) => c["running"] == true,
        ("stop", Some(c)) => c["running"] == false,
        ("delete", Some(c)) => !c["trashed"].is_null(),
        ("restore", Some(c)) => c["trashed"].is_null(),
        // a game server between two boxes: one of before this never says so
        ("leave", Some(c)) => c["moving"] == "leaving" && c["busy"] == false,
        ("stay", Some(c)) => c["trashed"].is_null() && c["moving"] != "leaving" && c["busy"] == false,
        ("arrive", Some(c)) => c["moving"] == "arrived" && c["busy"] == false,
        // what the status cannot show (a save, a resize, a rebuild) or a
        // verb this agent does not know: never taken as done
        (other, _) => return Judged::Unknown(format!("the status cannot show a {other:?}")),
    };
    if ok { Judged::Held } else { Judged::NotHeld }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_order_is_judged_from_the_box_and_fails_closed() {
        let status = serde_json::json!({"computers": [
            {"id": "0123456789abcdef", "running": true, "trashed": null},
            {"id": "1123456789abcdef", "running": false, "trashed": 5},
        ]});
        let j = |o: serde_json::Value| judged(&o.to_string(), &status);
        assert_eq!(j(serde_json::json!({"do": "create", "settings": {"id": "0123456789abcdef"}})), Judged::Held);
        assert_eq!(j(serde_json::json!({"do": "start", "id": "0123456789abcdef"})), Judged::Held);
        assert_eq!(j(serde_json::json!({"do": "start", "id": "1123456789abcdef"})), Judged::NotHeld, "not running");
        assert_eq!(j(serde_json::json!({"do": "stop", "id": "0123456789abcdef"})), Judged::NotHeld, "still running");
        assert_eq!(j(serde_json::json!({"do": "delete", "id": "1123456789abcdef"})), Judged::Held);
        assert_eq!(j(serde_json::json!({"do": "restore", "id": "1123456789abcdef"})), Judged::NotHeld);
        assert_eq!(j(serde_json::json!({"do": "purge", "id": "2123456789abcdef"})), Judged::Held, "a purge of one the box never had");
        assert_eq!(j(serde_json::json!({"do": "purge", "id": "1123456789abcdef"})), Judged::NotHeld, "still there");
        assert_eq!(j(serde_json::json!({"do": "create", "settings": {"id": "2123456789abcdef"}})), Judged::NotHeld, "never made");
        // a game server between two boxes
        let between = serde_json::json!({"computers": [
            {"id": "0123456789abcdef", "trashed": null, "moving": "leaving", "busy": false},
            {"id": "1123456789abcdef", "trashed": null, "moving": "arriving", "busy": false},
            {"id": "2123456789abcdef", "trashed": null, "moving": "arrived", "busy": false},
            {"id": "3123456789abcdef", "trashed": null, "moving": null, "busy": true},
        ]});
        let m = |what: &str, n: u8| judged(&serde_json::json!({"do": what, "id": format!("{n}123456789abcdef")}).to_string(), &between);
        for (what, held) in [("leave", [true, false, false, false]), ("stay", [false, true, true, false]), ("arrive", [false, false, true, false]), ("discard", [false; 4])] {
            for (n, held) in held.into_iter().enumerate() {
                assert_eq!(m(what, n as u8), if held { Judged::Held } else { Judged::NotHeld }, "{what} {n}");
            }
        }
        assert_eq!(m("discard", 4), Judged::Held, "one the box never had");
        assert_eq!(m("leave", 4), Judged::NotHeld);
        // nothing known is never done
        assert!(matches!(j(serde_json::json!({"do": "save-now", "id": "0123456789abcdef"})), Judged::Unknown(_)));
        assert!(matches!(j(serde_json::json!({"do": "teleport", "id": "0123456789abcdef"})), Judged::Unknown(_)));
        assert!(matches!(judged("not json", &status), Judged::Unknown(_)));
        assert!(matches!(judged(r#"{"do":"start"}"#, &status), Judged::Unknown(_)));
        assert!(matches!(judged(r#"{"do":"purge","id":"0123456789abcdef"}"#, &serde_json::json!({"error": "x"})), Judged::Unknown(_)), "a status that does not read");
    }

    // a compute service that answers each line from a list, in turn
    fn service(answers: Vec<&'static str>) -> (std::path::PathBuf, std::thread::JoinHandle<()>) {
        let dir = std::env::temp_dir().join(format!("compute-agent-{}-{}", std::process::id(), answers.len()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("orders.sock");
        let l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let t = std::thread::spawn(move || {
            for a in answers {
                let (s, _) = l.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&s).read_line(&mut line).unwrap();
                if a.is_empty() {
                    continue; // hung up, no answer
                }
                writeln!(&s, "{a}").unwrap();
            }
        });
        (sock, t)
    }

    fn envelope(payload: &str) -> commonty_control_worker::wire::Envelope {
        commonty_control_worker::wire::Envelope {
            fleet: String::new(), audience: String::new(), sender: 0, epoch: 1, sequence: 7, expires: 0,
            operation: "compute-v1".into(), payload: payload.into(), signature: String::new(),
        }
    }

    #[test]
    fn handing_on_fails_closed() {
        let purge = r#"{"do":"purge","id":"0123456789abcdef"}"#;
        let start = r#"{"do":"start","id":"0123456789abcdef"}"#;
        // a refusal the status bears out: definite
        let (s, t) = service(vec![r#"{"error":"no room"}"#, r#"{"ok":{"computers":[{"id":"0123456789abcdef","running":false,"trashed":null}]}}"#]);
        let d = hand_on(&s, &envelope(start));
        t.join().unwrap();
        assert!(!d.unknown && d.error.as_deref() == Some("no room"));
        // "no computer" to a purge: what was ordered
        let (s, t) = service(vec![r#"{"error":"no computer 0123456789abcdef on this box"}"#, r#"{"ok":{"computers":[]}}"#]);
        let d = hand_on(&s, &envelope(purge));
        t.join().unwrap();
        assert!(d.error.is_none());
        // no answer, and no status: unknown, never done
        let (s, t) = service(vec!["", ""]);
        let d = hand_on(&s, &envelope(start));
        t.join().unwrap();
        assert!(d.unknown && d.error.unwrap().starts_with("outcome unknown"));
        // taken before, the status unreadable: unknown
        let (s, t) = service(vec![r#"{"error":"an order already taken","stale":true}"#, r#"{"error":"busy"}"#]);
        let d = hand_on(&s, &envelope(start));
        t.join().unwrap();
        assert!(d.unknown);
        // no service at all
        let d = hand_on(std::path::Path::new("/nonexistent/orders.sock"), &envelope(start));
        assert!(d.unknown);
    }

    #[test]
    fn the_images_ready() {
        let dir = std::env::temp_dir().join(format!("commonty-compute-images-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(images(&dir).is_empty());
        std::fs::write(dir.join("nixos.qcow2"), b"").unwrap();
        std::fs::write(dir.join("nixos.qcow2.next"), b"").unwrap();
        assert_eq!(images(&dir), vec!["nixos"]);
        // sorted, as the controller takes them (protocol::Observed)
        std::fs::write(dir.join("games.qcow2"), b"").unwrap();
        std::fs::write(dir.join("ubuntu.qcow2"), b"").unwrap();
        assert_eq!(images(&dir), vec!["games", "nixos", "ubuntu"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
