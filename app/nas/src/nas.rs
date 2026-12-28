//! The account's NASes as this device has them. The list is the account's,
//! one saved text each; what a NAS says is asked behind the window, and kept
//! for the sitting.
use commonty_nas::compose;
use commonty_app_device::device::Device;
use commonty_app_device::hooks;
use commonty_app_device::net::off_runtime;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_nas::client::{self, Me};
use commonty_nas::join::Relays;
use commonty_nas::proto::{Folder, Listed, Order, Part, State, READ};
use commonty_nas::{code, now, Key};
use commonty_storage::keys::DeviceKey;
use commonty_transport::Conn;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const APP: &str = "nas";
/// each NAS is called this often by each device, sooner while its page shows
const EVERY: u64 = 3600;
const LOOKED_AT: u64 = 20;
const MOST_FOLDERS: usize = 200;
const DIAL: Duration = Duration::from_secs(12);

/// One NAS in the account's list
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    name: String,
    folders: Vec<String>,
    open: BTreeSet<String>,
    number: u64,
}

impl Kept {
    fn order(&self) -> Order {
        Order { number: self.number, name: self.name.clone(), open: self.open.iter().map(|f| (f.clone(), Folder {})).collect() }
    }
}

#[derive(Clone)]
struct Heard {
    at: u64,
    said: Result<String, String>,
}

#[derive(Default)]
struct Mem {
    // the joining key of the text shown last, and the name asked for
    joining: Option<(Key, String)>,
    conns: BTreeMap<Key, Conn>,
    heard: BTreeMap<Key, Heard>,
    asking: BTreeSet<Key>,
    saving: BTreeMap<String, (u64, u64)>,
}
impl OfSitting for Mem {
    const APP: &'static str = APP;
}

fn at(key: &Key) -> String {
    format!("{APP}/{}", hex::encode(key))
}

fn key_of(v: &Value) -> Result<Key, String> {
    let mut k = [0; 32];
    hex::decode_to_slice(v.as_str().unwrap_or(""), &mut k).map_err(|_| "no such NAS")?;
    Ok(k)
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

struct Who {
    owner: Key,
    chain: Vec<u8>,
    device: Arc<dyn DeviceKey>,
}

impl Who {
    fn me(&self) -> Me<'_> {
        Me { owner: self.owner, chain: &self.chain, device: &*self.device }
    }
}

/// This device's part in one sitting
struct Here<'a>(&'a Sitting);

// whether a connection ended, asked without waiting
fn over(c: &Conn) -> bool {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    c.closed().as_mut().poll(&mut cx).is_ready()
}

impl Here<'_> {
    fn device(&self) -> &Device {
        self.0.device()
    }

    fn mem<R>(&self, f: impl FnOnce(&mut Mem) -> R) -> Result<R, String> {
        self.0.memory(f).ok_or_else(|| "locked".into())
    }

    fn who(&self) -> Result<Who, String> {
        let c = self.device().read_copy()?;
        Ok(Who { owner: c.owner(), chain: c.account().encode(), device: c.device_key() })
    }

    fn all(&self) -> Result<Vec<Key>, String> {
        let mut out: BTreeSet<Key> = self.device().read_copy()?.list_under("nas/").into_iter().filter_map(|l| key_of(&json!(l.path.strip_prefix("nas/")?)).ok()).collect();
        // those saved here a moment ago
        for w in self.device().saves(APP).waiting() {
            if let Some(k) = w.name.as_deref().and_then(|n| n.strip_prefix("nas/")).and_then(|n| key_of(&json!(n)).ok()) {
                out.insert(k);
            }
        }
        Ok(out.into_iter().collect())
    }

    // None: not in the list, or taken from it
    fn kept(&self, key: &Key) -> Result<Option<(Kept, commonty_app_device::saves::Stamp)>, String> {
        let Some(t) = self.device().saves(APP).read(&at(key))? else { return Ok(None) };
        let mut k: Kept = serde_json::from_slice(&t.bytes).map_err(|_| "this NAS's entry cannot be read")?;
        // changed on two devices at once: the later order
        for o in &t.others {
            if let Some(x) = self.device().saves(APP).read_other(&at(key), o.stamp).ok().and_then(|b| serde_json::from_slice::<Kept>(&b).ok()) {
                if x.number > k.number {
                    k = x;
                }
            }
        }
        Ok(Some((k, t.stamp)))
    }

    fn keep(&self, key: &Key, k: &Kept, on: Option<commonty_app_device::saves::Stamp>) -> Result<(), String> {
        let b = serde_json::to_vec(k).map_err(|e| e.to_string())?;
        self.device().saves(APP).save_now(&at(key), &b, on).map(|_| ()).map_err(|e| e.to_string())
    }

    fn dial(&self, key: &Key, alpn: &'static [u8]) -> Result<(Conn, tokio::runtime::Handle, Relays), String> {
        let (relays, t, rt) = self.device().net.nas_dial(key).ok_or("This device is not connected")?;
        let addr = client::addr(key, &relays);
        let c = off_runtime(|| {
            rt.block_on(async { tokio::time::timeout(DIAL, t.dial(&addr, alpn)).await })
        });
        match c {
            Ok(Ok(c)) => Ok((c, rt, relays)),
            _ => Err("The NAS does not answer".into()),
        }
    }

    // the connection kept, while it lasts
    fn conn(&self, key: &Key) -> Result<Option<Conn>, String> {
        self.mem(|m| {
            if m.conns.get(key).is_some_and(over) {
                m.conns.remove(key);
            }
            m.conns.get(key).cloned()
        })
    }

    // the connection kept, or a new one, on which the NAS is called first
    fn reach(&self, key: &Key) -> Result<(Conn, tokio::runtime::Handle), String> {
        if let (Some(c), Some((_, _, rt))) = (self.conn(key)?, self.device().net.nas_dial(key)) {
            return Ok((c, rt));
        }
        let (kept, _) = self.kept(key)?.ok_or("This NAS was taken away")?;
        let who = self.who()?;
        let (c, rt, relays) = self.dial(key, commonty_nas::proto::ALPN)?;
        let call = who.me().call(key, &relays, kept.order());
        let s = off_runtime(|| rt.block_on(client::call(&c, call)))?;
        self.said(key, &s)?;
        self.mem(|m| m.conns.insert(*key, c.clone()))?;
        Ok((c, rt))
    }

    fn said(&self, key: &Key, s: &State) -> Result<(), String> {
        self.mem(|m| m.heard.insert(*key, Heard { at: now(), said: Ok(s.version.clone()) }))?;
        // another device's later order, or folders the container was given since
        if let Some((mut k, on)) = self.kept(key)? {
            let had = k.clone();
            k.folders = s.folders.iter().take(MOST_FOLDERS).cloned().collect();
            // its word on its own entry alone, and none that would shut out the next
            let sound = s.order.number <= now() + 86400 && name_of(&json!(s.order.name)).is_ok_and(|n| n == s.order.name);
            if sound && s.order.number > k.number {
                (k.number, k.name, k.open) = (s.order.number, s.order.name.clone(), s.order.open.keys().cloned().collect());
            }
            if k != had {
                self.keep(key, &k, Some(on))?;
            }
        }
        Ok(())
    }

    // what `f` asks; a kept connection that died meanwhile is made anew once
    fn ask<T>(&self, key: &Key, f: impl Fn(&Conn, &tokio::runtime::Handle) -> Result<T, String>) -> Result<T, String> {
        let had = self.conn(key)?.is_some();
        let (c, rt) = self.reach(key)?;
        match f(&c, &rt) {
            Err(_) if had && c.path_ended(&rt) => {
                self.mem(|m| m.conns.remove(key))?;
                let (c, rt) = self.reach(key)?;
                f(&c, &rt)
            }
            r => r,
        }
    }

    // called now, whatever connection there is: the order, the pass, the chain
    fn call(&self, key: &Key) -> Result<(), String> {
        let Some((kept, _)) = self.kept(key)? else { return Ok(()) };
        if self.conn(key)?.is_some() {
            let who = self.who()?;
            let relays = self.device().net.nas_relays().unwrap_or_default();
            let call = who.me().call(key, &relays, kept.order());
            let s = self.ask(key, |c, rt| off_runtime(|| rt.block_on(client::call(c, call.clone()))))?;
            return self.said(key, &s);
        }
        self.reach(key).map(|_| ())
    }

    /// Each NAS called when its turn came, one behind the other's back
    fn turn(&self, every: u64) {
        for key in self.all().unwrap_or_default() {
            let due = self.mem(|m| {
                let due = m.heard.get(&key).is_none_or(|h| h.at + every <= now());
                due && m.asking.insert(key)
            });
            if due != Ok(true) {
                continue;
            }
            let began = self.device().behind(APP, move |s| {
                let here = Here(s);
                if let Err(e) = here.call(&key) {
                    let _ = here.mem(|m| m.heard.insert(key, Heard { at: now(), said: Err(e) }));
                }
                let _ = here.mem(|m| m.asking.remove(&key));
            });
            if !began {
                let _ = self.mem(|m| m.asking.remove(&key));
            }
        }
    }

    fn shown(&self) -> Result<Value, String> {
        self.turn(LOOKED_AT);
        let mut out = vec![];
        for key in self.all()? {
            let Ok(Some((k, _))) = self.kept(&key) else { continue };
            let (heard, asking) = self.mem(|m| (m.heard.get(&key).cloned(), m.asking.contains(&key)))?;
            out.push(json!({
                "key": hex::encode(key), "name": k.name, "code": code(&key), "folders": k.folders, "open": k.open,
                "up": heard.as_ref().map(|h| h.said.is_ok()), "version": heard.and_then(|h| h.said.ok()), "asking": asking,
            }));
        }
        out.sort_by_key(|v| text(&v["name"]).to_lowercase());
        let saving = self.mem(|m| m.saving.iter().map(|(n, (d, t))| json!({ "name": n, "done": d, "size": t })).collect::<Vec<_>>())?;
        Ok(json!({ "all": out, "kinds": compose::kinds(), "saving": saving }))
    }

    fn begin(&self, a: &Value) -> Result<Value, String> {
        let name = name_of(&a["name"])?;
        let paths: Vec<String> = a["paths"].as_array().into_iter().flatten().map(text).collect();
        let who = self.who()?;
        let relays = self.device().net.nas_relays().ok_or("This device is not connected")?;
        if relays.urls.is_empty() && relays.pinned.is_empty() {
            return Err("None of your boxes' relays is known yet".into());
        }
        let (j, key) = who.me().text(&relays)?;
        let t = compose::compose(&name, &text(&a["user"]), &paths, &j.encode())?;
        self.mem(|m| m.joining = Some((key, name)))?;
        Ok(json!({ "text": t }))
    }

    fn joining(&self) -> Result<(Key, String), String> {
        self.mem(|m| m.joining.clone())?.ok_or_else(|| "Make the text first".into())
    }

    // who waits with the text made last; null while none does
    fn waiting(&self) -> Result<Value, String> {
        let (by, _) = self.joining()?;
        let Ok((c, rt, _)) = self.dial(&by, commonty_nas::join::ALPN) else { return Ok(Value::Null) };
        let r = off_runtime(|| rt.block_on(client::hello(&c, &by)));
        c.close("asked");
        let (h, key) = r?;
        Ok(json!({ "key": hex::encode(key), "code": code(&key), "folders": h.folders }))
    }

    fn allow(&self, a: &Value) -> Result<Value, String> {
        let (by, name) = self.joining()?;
        let want = key_of(&a["key"])?;
        let (c, rt, relays) = self.dial(&by, commonty_nas::join::ALPN)?;
        let (h, key) = off_runtime(|| rt.block_on(client::hello(&c, &by)))?;
        // the one the person saw
        if key != want {
            return Err("Another NAS answers now: look at its code again".into());
        }
        let had = self.kept(&key)?;
        let k = Kept { name, open: h.folders.iter().cloned().collect(), folders: h.folders.clone(), number: had.as_ref().map_or(0, |h| h.0.number).max(now()) + 1 };
        let who = self.who()?;
        let call = who.me().call(&key, &relays, k.order());
        off_runtime(|| rt.block_on(client::allow(&c, call)))?;
        c.close("let in");
        self.keep(&key, &k, had.map(|h| h.1))?;
        // the key it had is off the list with it: a copy of it is called by
        // nobody from now on
        if let Some(old) = h.replaces(&by) {
            if let Some((_, on)) = self.kept(&old)? {
                self.device().saves(APP).remove(&at(&old), on).map_err(|e| e.to_string())?;
            }
            self.drop(&old)?;
        }
        self.mem(|m| m.joining = None)?;
        self.device().net.nas_drop(&by);
        Ok(json!({ "key": hex::encode(key) }))
    }

    // here at once, the NAS told behind
    fn set(&self, a: &Value) -> Result<Value, String> {
        let key = key_of(&a["key"])?;
        let (mut k, on) = self.kept(&key)?.ok_or("This NAS was taken away")?;
        if !a["name"].is_null() {
            k.name = name_of(&a["name"])?;
        }
        if let Some(f) = a["folder"].as_str() {
            if a["on"] == true { k.open.insert(f.into()) } else { k.open.remove(f) };
        }
        k.number = k.number.max(now()) + 1;
        self.keep(&key, &k, Some(on))?;
        self.device().behind(APP, move |s| {
            let here = Here(s);
            if let Err(e) = here.call(&key) {
                let _ = here.mem(|m| m.heard.insert(key, Heard { at: now(), said: Err(e) }));
            }
        });
        Ok(json!({ "ok": true }))
    }

    // nothing of this device goes to it any more
    fn drop(&self, key: &Key) -> Result<(), String> {
        self.device().net.nas_drop(key);
        self.mem(|m| {
            if let Some(c) = m.conns.remove(key) {
                c.close("taken away");
            }
            m.heard.remove(key);
        })
    }

    // off the account's list first: a NAS that is away holds nobody up
    fn remove(&self, a: &Value) -> Result<Value, String> {
        let key = key_of(&a["key"])?;
        let conn = self.conn(&key)?;
        let Some((_, on)) = self.kept(&key)? else { return Ok(json!({ "ok": true })) };
        self.device().saves(APP).remove(&at(&key), on).map_err(|e| e.to_string())?;
        self.device().behind(APP, move |s| {
            let here = Here(s);
            let c = match conn {
                Some(c) => here.device().net.nas_dial(&key).map(|d| (c, d.2)),
                None => here.dial(&key, commonty_nas::proto::ALPN).ok().map(|(c, rt, _)| (c, rt)),
            };
            if let Some((c, rt)) = c {
                if let Err(e) = off_runtime(|| rt.block_on(client::forget(&c))) {
                    eprintln!("nas: not told that it was taken away: {e}");
                }
                c.close("taken away");
            }
            let _ = here.drop(&key);
        });
        Ok(json!({ "ok": true }))
    }

    fn list(&self, a: &Value) -> Result<Value, String> {
        let (key, folder, path, after) = (key_of(&a["key"])?, text(&a["folder"]), text(&a["path"]), text(&a["after"]));
        let l: Listed = self.ask(&key, |c, rt| off_runtime(|| rt.block_on(client::list(c, &folder, &path, &after))))?;
        serde_json::to_value(l).map_err(|e| e.to_string())
    }

    /// One file into `to`, which holds it whole or not at all
    fn save(&self, key: &Key, folder: &str, path: &str, to: &Path) -> Result<(), String> {
        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or("no file is named")?;
        let part = to.with_file_name(format!("{name}.part"));
        let took = self.ask(key, |c, rt| off_runtime(|| rt.block_on(self.whole(c, folder, path, &part, &name))));
        let _ = self.mem(|m| m.saving.remove(&name));
        let done = took.and_then(|()| std::fs::rename(&part, to).map_err(|e| e.to_string()));
        if done.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        done
    }

    async fn whole(&self, c: &Conn, folder: &str, path: &str, to: &Path, name: &str) -> Result<(), String> {
        use tokio::io::AsyncWriteExt;
        let mut f = tokio::fs::File::create(to).await.map_err(|e| e.to_string())?;
        let (mut from, mut first): (u64, Option<Part>) = (0, None);
        loop {
            // small steps, so that a lock ends it and the page shows how far
            let p = client::read(c, folder, path, from, READ.min(8 << 20), &mut f).await?;
            let was = first.get_or_insert(p.clone());
            if (was.size, was.changed) != (p.size, p.changed) {
                return Err("The file changed while it was saved".into());
            }
            from += p.len;
            self.mem(|m| m.saving.insert(name.into(), (from, p.size)))?;
            if from >= p.size {
                break;
            }
            if p.len == 0 {
                return Err("The file is shorter than the NAS says".into());
            }
        }
        f.flush().await.map_err(|e| e.to_string())?;
        f.sync_all().await.map_err(|e| e.to_string())
    }
}

fn name_of(v: &Value) -> Result<String, String> {
    let n = text(v).trim().to_string();
    if n.is_empty() || n.chars().count() > 40 || n.chars().any(char::is_control) {
        return Err("A name has 1 to 40 letters".into());
    }
    Ok(n)
}

// whether a connection is over: one that only refused what was asked is not
trait Ended {
    fn path_ended(&self, rt: &tokio::runtime::Handle) -> bool;
}
impl Ended for Conn {
    fn path_ended(&self, rt: &tokio::runtime::Handle) -> bool {
        off_runtime(|| rt.block_on(async { tokio::time::timeout(Duration::from_millis(20), self.closed()).await.is_ok() }))
    }
}

pub trait NasExt {
    /// The window's `nas` command, but for saving a file, which asks where
    fn nas(&self, action: &Value) -> Result<Value, String>;
    fn nas_save(&self, action: &Value, to: &Path) -> Result<(), String>;
}

impl NasExt for Device {
    fn nas(&self, a: &Value) -> Result<Value, String> {
        let s = self.this_sitting().ok_or("locked")?;
        let here = Here(&s);
        match a["do"].as_str().unwrap_or("") {
            "all" => here.shown(),
            "begin" => here.begin(a),
            "waiting" => here.waiting(),
            "allow" => here.allow(a),
            "set" => here.set(a),
            "remove" => here.remove(a),
            "list" => here.list(a),
            other => Err(format!("nas action {other} is unknown")),
        }
    }

    fn nas_save(&self, a: &Value, to: &Path) -> Result<(), String> {
        let s = self.this_sitting().ok_or("locked")?;
        Here(&s).save(&key_of(&a["key"])?, &text(&a["folder"]), &text(&a["path"]), to)
    }
}

pub(crate) struct Nas;

impl hooks::Service for Nas {
    // all it holds is in the device's memory; a connection ends with the
    // transport
    fn forget(&self, _: &Device, _: u64) {}
    // the pass signed anew, the chain brought, the order given
    fn after_sync(&self, device: &Device) {
        if let Some(s) = device.this_sitting() {
            Here(&s).turn(EVERY);
        }
    }
}
