//! How the services are, in the app (docs/design/uptime.md): the controller's
//! public answer, kept on the device so the page draws at once. The page
//! checks every field it shows (web/status/answer.js)

use commonty_app_device::device::Device;
use commonty_status::{decide, record, Period, Seen, Service, Verdict};
use serde_json::{json, Value};
use std::io::Read;
use std::time::Duration;

const URL: &str = "https://controller.commonty.org/v2/status";
const MOST: u64 = 256 * 1024;
const KEPT: &str = "status.json";

fn fetch(url: &str) -> Result<Value, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).build().into();
    // "offline: …" or "refused: …", which the page tells apart
    let answer = agent.get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(code) => format!("refused: answered {code}"),
        e => format!("offline: {e}"),
    })?;
    let mut bytes = Vec::new();
    answer.into_body().into_reader().take(MOST + 1).read_to_end(&mut bytes).map_err(|e| format!("offline: {e}"))?;
    if bytes.len() as u64 > MOST {
        return Err("refused: too long".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "refused: not an answer".into())
}

/// The kept answer brought up to `now` by what the boxes say they see, judged
/// as the controller judges. Time since the kept answer that nobody here saw is
/// "not checked". None without a kept answer to add to, or with no box heard
fn with_boxes(kept: &Value, told: &[Vec<u8>], now: u64) -> Option<Value> {
    let told: Vec<Vec<Value>> = told.iter().filter_map(|b| serde_json::from_slice(b).ok()).collect();
    let at = kept["at"].as_u64()?.min(now);
    let mut born = kept["born"].as_object()?.clone();
    let mut periods: Vec<Period> = serde_json::from_value(kept["periods"].clone()).ok()?;
    if told.is_empty() {
        return None;
    }
    for &service in Service::ALL {
        let name = serde_json::to_value(service).ok()?.as_str()?.to_string();
        let votes: Vec<Verdict> = told
            .iter()
            .filter_map(|seen| seen.iter().filter_map(|v| serde_json::from_value::<Seen>(v.clone()).ok()).find(|s| s.service == service)?.verdict().ok())
            .collect();
        let verdict = decide(&votes);
        let known = born.contains_key(&name);
        if !known && verdict.is_none() {
            continue;
        }
        born.entry(name).or_insert_with(|| json!(now));
        // unseen from the kept answer until now, then as the boxes say
        let unseen = known.then_some((None, at));
        for (verdict, from) in unseen.into_iter().chain([(verdict.as_ref(), now)]) {
            let open = periods.iter().position(|p| p.service == service && p.to.is_none());
            let (close, begun) = record(service, open.map(|i| &periods[i]), verdict, from);
            if let Some(i) = open.filter(|_| close) {
                periods[i].to = Some(from);
            }
            periods.extend(begun);
        }
    }
    Some(json!({ "at": now, "born": born, "periods": periods }))
}

/// The page's asks: `kept` (at once, from this device), `fetch`, `boxes` (the
/// controller cannot be reached: what the boxes see now), and `note` (why the
/// page could not show it, into the app's log)
pub(crate) fn answer(device: &Device, action: &Value) -> Result<Value, String> {
    let dir = &device.dir;
    match action["do"].as_str() {
        Some("boxes") => {
            let held = commonty_storage::kept::read(&dir.join(KEPT)).map_err(|e| format!("the kept answer: {e}"))?;
            let Some(kept) = held.and_then(|b| serde_json::from_slice(&b).ok()) else { return Ok(Value::Null) };
            let told = device.with_client(|c| Ok(device.net.boxes_see(c)))?;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs();
            Ok(with_boxes(&kept, &told, now).unwrap_or(Value::Null))
        }
        Some("kept") => {
            let held = commonty_storage::kept::read(&dir.join(KEPT)).map_err(|e| format!("the kept answer: {e}"))?;
            Ok(held.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null))
        }
        Some("fetch") => {
            let answer = fetch(URL).inspect_err(|e| eprintln!("status: not fetched: {e}"))?;
            if let Err(e) = commonty_storage::kept::write(&dir.join(KEPT), answer.to_string().as_bytes()) {
                eprintln!("status: the answer is not kept: {e}");
            }
            Ok(answer)
        }
        Some("note") => {
            let reason: String = action["reason"].as_str().unwrap_or_default().chars().take(500).collect();
            eprintln!("status: {reason}");
            Ok(json!(null))
        }
        _ => Err("not a status action".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_boxes_see_is_added_to_the_kept_history() {
        let kept = json!({ "at": 100, "born": { "mail": 1, "git": 1 }, "periods": [] });
        let down = br#"[{"service":"mail","errors":[{"kind":"unreachable"}]}]"#.to_vec();
        let up = br#"[{"service":"mail","errors":[]}]"#.to_vec();
        assert_eq!(with_boxes(&kept, &[], 500), None, "no box heard");
        let now = with_boxes(&kept, &[down.clone(), down, up], 500).unwrap();
        let of = |service: &str| -> Vec<(Value, Value, Value)> {
            now["periods"].as_array().unwrap().iter().filter(|p| p["service"] == service).map(|p| (p["state"].clone(), p["from"].clone(), p["to"].clone())).collect()
        };
        assert_eq!(of("mail"), [(Value::Null, json!(100), json!(500)), (json!("down"), json!(500), Value::Null)]);
        assert_eq!(of("git"), [(Value::Null, json!(100), Value::Null)], "nobody here sees it");
    }
}
