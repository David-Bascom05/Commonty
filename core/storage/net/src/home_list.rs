// The list of devices switched on in a box's home, kept the same on the box
// and on its owner's devices (docs/design/compute.md, Devices at home): the
// device's side of home.rs, on every system the app runs on.
use commonty_network::home::{switched, Ask, List, Signed, Switch, MOST_DEVICES};
use commonty_network::kept::Keeper;
use commonty_storage::keys::KeySigner;
use commonty_transport::NodeKey;
use serde_json::Value;
use std::future::Future;

type Key = [u8; 32];

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Brings one box and this device to the same list: the box's, with what the
/// person switched since. `waiting` says those switches and `done` which
/// of them are in a list the box took
pub async fn settle<F>(keeper: &Keeper, account: &Key, on: &Key, device: &dyn KeySigner, waiting: impl Fn() -> Vec<Switch>, done: impl Fn(&[Switch]), ask: impl Fn(Ask) -> F) -> Result<(), String>
where
    F: Future<Output = Result<Value, String>>,
{
    let node = NodeKey(*on);
    let held = || keeper.home_lists().into_iter().find(|(_, l, _)| l.on() == Some(node));
    // again when another of the person's devices came between
    for _ in 0..3 {
        let v = ask(Ask::List).await?;
        let theirs: Option<Signed> = serde_json::from_value(v["list"].clone()).unwrap_or(None);
        if let Some(s) = &theirs {
            let _ = keeper.take_home(s, now());
        }
        let switches = waiting();
        let now_held = held();
        let signed = match &now_held {
            // no list yet, and nothing to put in one
            None if switches.is_empty() => return Ok(()),
            // the word of a device since removed ends with it: said again here
            Some((by, _, s)) if switches.is_empty() && keeper.lists(account, by) => {
                if theirs.as_ref() == Some(s) {
                    return Ok(());
                }
                // the box lost it, or has an older one
                s.clone()
            }
            _ => {
                let (version, devices) = now_held.map(|(_, l, _)| (l.version, l.devices)).unwrap_or_default();
                let mut devices = switched(devices, &switches);
                devices.truncate(MOST_DEVICES);
                // a time, past any version the box or this device took
                let version = now().max(version.max(keeper.home_mark(&node)).max(v["mark"].as_u64().unwrap_or(0).min(now())).saturating_add(1));
                let list = List { account: hex::encode(account), box_key: node.hex(), version, devices };
                list.sign(device.public(), |m| device.sign(m)).ok_or("this device cannot be switched on")?
            }
        };
        match ask(Ask::Set { list: signed.clone() }).await {
            Ok(_) => {
                let _ = keeper.take_home(&signed, now());
                done(&switches);
                return Ok(());
            }
            Err(e) if e == "stale" => continue,
            Err(e) => return Err(e),
        }
    }
    Err("the box's list keeps changing".into())
}
