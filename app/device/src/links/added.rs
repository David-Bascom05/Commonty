//! What others add through a link (docs/design/links.md, Adding). It waits on
//! the box, sealed to a key only this account has, until a device of the
//! account's fetches it: opened as it comes, stored as a new file in a folder
//! of its own, and only then dropped by the box. What a stranger sent decides
//! nothing but the last part of a name, made safe.
use super::*;
use crate::files::{free, names_taken};
use commonty_links::added::{safe_name, size_of, Opening, Owner, HEAD};
use commonty_links::door::MOST_BYTES;
use commonty_links::inbox::{Waiting, FETCHING, TOLD};
use commonty_links_boxes::waiting;
use zeroize::Zeroizing;

/// Where it goes: `Added by link/<what the link is called>/`.
const FOLDER: &str = "Added by link/";
/// A link opened as often as it may be is ended so long after: longer than a box
/// gives it again (`commonty_links::opens::LASTS`).
const AGAIN: Duration = Duration::from_secs(if cfg!(any(test, feature = "testing")) { 2 } else { 660 });
/// How much may come through one link until the person turns it on again.
const MOST_ADDED: u64 = if cfg!(test) { 3_000_000 } else { 20_000_000_000 };

const NO_KEY: &str = "it is sealed to a key of another device's, which is not here yet";

/// The key to what others add through a link, and how much came.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Taking {
    /// Hex. More than one only if two devices turned it on at once.
    secrets: Vec<Zeroizing<String>>,
    folder: String,
    count: u64,
    /// Sealed bytes fetched since it was turned on, those that opened to
    /// nothing too.
    bytes: u64,
    /// In storage, and perhaps not yet dropped by the box.
    took: Vec<String>,
}

fn owner(secret: &str) -> Option<Owner> {
    Owner::from_bytes(&unhex(secret).ok()?)
}

/// A file on the box, piece by piece.
struct FromBox<'a> {
    d: &'a Device,
    s: &'a Sitting,
    account: [u8; 32],
    one: &'a Waiting,
    at: u64,
    piece: Vec<u8>,
    read: usize,
    /// Another device is on it, or has had it.
    others: bool,
}

impl Read for FromBox<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.read == self.piece.len() && self.at < self.one.size {
            if !self.s.now() {
                return Err(std::io::Error::other("locked"));
            }
            let to = (self.at + MOST_BYTES).min(self.one.size);
            let what = format!("{} {}", self.one.link, self.one.id);
            let at = format!("/{}/{}?from={}&to={to}", self.one.link, self.one.id, self.at);
            let (status, bytes) = self.d.link_waits("GET", &self.account, &format!("get {what}"), &at).map_err(std::io::Error::other)?;
            self.others = matches!(status, 404 | 409);
            if status != 200 || bytes.len() as u64 != to - self.at {
                return Err(std::io::Error::other(format!("the links site answered {status}")));
            }
            (self.piece, self.read, self.at) = (bytes, 0, to);
        }
        let n = buf.len().min(self.piece.len() - self.read);
        buf[..n].copy_from_slice(&self.piece[self.read..self.read + n]);
        self.read += n;
        Ok(n)
    }
}

/// Remembers whether what was read is not what was sealed.
struct Checked<R> {
    from: R,
    damaged: bool,
}

impl<R: Read> Read for Checked<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.from.read(buf).inspect_err(|e| self.damaged |= e.kind() == std::io::ErrorKind::InvalidData)
    }
}

impl Device {
    fn link_taking(&self, seen: &Seen, id: &str) -> Result<Option<Taking>, String> {
        let mut all: Vec<Taking> = self.link_kept(seen, &path(id, "adding"))?;
        let mut secrets: Vec<Zeroizing<String>> = Vec::new();
        for s in all.iter().rev().flat_map(|t| &t.secrets) {
            if !secrets.contains(s) {
                secrets.push(s.clone());
            }
        }
        Ok(all.pop().map(|t| Taking { secrets, ..t }))
    }

    /// Others may add from now on: with the key there was, if any, and room for
    /// as much again.
    pub(super) fn link_takes(&self, seen: &Seen, id: &str, r: &Record) -> Result<(), String> {
        let was = self.link_taking(seen, id)?;
        let folder = match &was {
            Some(t) => t.folder.clone(),
            None => format!("{FOLDER}{}/", safe_name(&seen.of(self, r, &Shown::default())?.0)),
        };
        let secrets = match &was {
            Some(t) => t.secrets.clone(),
            None => vec![Zeroizing::new(hex::encode(*Owner::new().map_err(|e| e.to_string())?.secret()))],
        };
        let (count, took) = was.map_or((0, Vec::new()), |t| (t.count, t.took));
        self.keep_link(&path(id, "adding"), &Taking { secrets, folder, count, bytes: 0, took })
    }

    /// What a link's list is to say of adding. None: it takes no files, or no
    /// more.
    pub(super) fn link_adds(&self, seen: &Seen, id: &str, r: &Record) -> Result<Option<Adds>, String> {
        if !r.adds {
            return Ok(None);
        }
        let taking = self.link_taking(seen, id)?.filter(|t| t.bytes < MOST_ADDED);
        Ok(taking.and_then(|t| owner(t.secrets.first()?)).map(|o| o.adds()))
    }

    /// For the screen: how much came, where it is, and what is in the way.
    pub(super) fn link_added(&self, s: &Sitting, seen: &Seen, id: &str) -> Result<Value, String> {
        let Some(t) = self.link_taking(seen, id)? else { return Ok(Value::Null) };
        let stuck = s.memory(|l: &mut Looking| l.stuck.get(id).cloned()).flatten();
        Ok(json!({ "count": t.count, "folder": t.folder.trim_end_matches('/'), "full": t.bytes >= MOST_ADDED, "most": MOST_ADDED, "failed": stuck }))
    }

    /// Whether the site counts openings: one from before they were counted would
    /// give such a link to anyone, again and again.
    pub(super) fn link_counts(&self) -> Result<(), String> {
        match self.link_waits("GET", &self.account_key()?, "opened", "")?.0 {
            200 => Ok(()),
            404 => Err("the links site does not count openings yet, or does not know this device yet".into()),
            other => Err(format!("the links site answered {other}")),
        }
    }

    fn link_waits(&self, method: &str, account: &[u8; 32], what: &str, at: &str) -> Result<(u16, Vec<u8>), String> {
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let way = Speak(key.as_ref());
        let signature = hex::encode(sign(&*self.users()?, account, &way, &waiting(what)));
        let by = [("link-by", hex::encode(commonty_accounts::Speaker::public(&way))), ("link-signature", signature)];
        let which = if what == "opened" { what } else { "waiting" };
        ask(method, &format!("/v1/{which}/{}{at}", hex::encode(account)), &by, &[])
    }

    /// Whether this device has the key the index in force gives strangers. Two
    /// devices may each have made one, and the other's still be on its way.
    fn link_keys_here(&self, s: &Sitting, id: &str, t: &Taking) -> Result<bool, String> {
        let seen = self.links_seen()?;
        let Some(mut shown) = self.link_kept::<Shown>(&seen, &path(id, "shown"))?.pop() else {
            // it ended, and the index says nothing more: a day for the rest to come
            let since = s.memory(|l: &mut Looking| l.since.entry(format!("{id}/no key")).or_insert_with(Instant::now).elapsed());
            return Ok(since.is_some_and(|t| t.as_secs() > ORPHAN));
        };
        if !self.link_newest(&seen, id, &mut shown)? {
            return Ok(false);
        }
        let has = |adds: &Adds| t.secrets.iter().filter_map(|k| owner(k)).any(|o| o.adds().to == adds.to);
        Ok(shown.adds.as_ref().is_none_or(has))
    }

    pub(super) fn link_collect(&self, s: &Sitting) {
        let Ok(_one) = self.collecting_links.try_lock() else { return };
        if let Err(e) = self.link_opened(s) {
            if s.now() {
                eprintln!("links, what was opened: {e}");
            }
        }
        if let Err(e) = self.link_collects(s) {
            if s.now() {
                eprintln!("links, what was added: {e}");
            }
        }
    }

    /// Ends the links that were opened as often as they may be: their sealed
    /// copies go, and the person is told when it was.
    fn link_opened(&self, s: &Sitting) -> Result<(), String> {
        let seen = self.links_seen()?;
        let some: BTreeMap<String, Record> = self.link_records(&seen)?.into_iter().filter(|(_, r)| r.opens > 0 && !r.ended).collect();
        if some.is_empty() || site().is_empty() {
            return Ok(());
        }
        let (status, told) = self.link_waits("GET", &self.account_key()?, "opened", "")?;
        if status != 200 {
            return Err(format!("the links site answered {status}"));
        }
        let told: BTreeMap<String, (u32, u64)> = serde_json::from_slice(&told).map_err(|e| e.to_string())?;
        for (id, r) in some.iter().filter(|(id, r)| told.get(*id).is_some_and(|t| t.0 >= r.opens)) {
            // whoever opened it gets it again for a while, were it cut short
            if s.memory(|l: &mut Looking| l.since.entry(format!("{id}/opened")).or_insert_with(Instant::now).elapsed() < AGAIN) != Some(false) {
                continue;
            }
            let title = self.link_shown(&seen, id)?.map(|x| x.title).unwrap_or_default();
            // by this device's clock: a box may have another
            self.keep_link(&path(id, "link"), &Record { ended: true, opened: Some((now(), title)), by: self.link_device()?, ..r.clone() })?;
            s.memory(|l: &mut Looking| (l.next, l.again) = (None, true));
        }
        Ok(())
    }

    /// Fetches what waits for this account, one file after another.
    fn link_collects(&self, s: &Sitting) -> Result<(), String> {
        let seen = self.links_seen()?;
        let mut ids: Vec<String> = seen.kept.keys().filter_map(|p| p.strip_prefix(DIR)?.strip_suffix("/adding")).map(str::to_string).collect();
        if ids.is_empty() || site().is_empty() {
            return Ok(());
        }
        let account = self.account_key()?;
        let (status, told) = self.link_waits("GET", &account, "list", "")?;
        if status != 200 {
            return Err(format!("the links site answered {status}"));
        }
        let waits: Vec<Waiting> = serde_json::from_slice(&told).map_err(|e| e.to_string())?;
        let mut wrong = None;
        for one in waits.iter().filter(|w| ids.contains(&w.link)) {
            let got = self.link_fetch(s, &account, one, &waits);
            s.memory(|l: &mut Looking| match &got {
                Ok(()) => l.stuck.remove(&one.link),
                Err(e) => l.stuck.insert(one.link.clone(), e.clone()),
            });
            if !s.now() {
                return Err("locked".into());
            }
            wrong = got.err().or(wrong);
        }
        // the key of a link that ended goes a while after the last file came:
        // one may have been on its way as it ended
        let seen = self.links_seen()?;
        ids.retain(|id| !waits.iter().any(|w| w.link == *id));
        for id in ids {
            let over = self.link_record(&seen, &id)?.is_none_or(|r| r.gone);
            let name = format!("{id}/adding");
            let since = s.memory(|l: &mut Looking| if over { l.since.entry(name.clone()).or_insert_with(Instant::now).elapsed() } else { l.since.remove(&name); Duration::ZERO });
            if since.is_some_and(|t| t > GRACE) {
                self.forget_links(&|p| p == path(&id, "adding"))?;
            }
        }
        if wrong.is_none() && waits.len() >= TOLD {
            s.memory(|l: &mut Looking| l.next = None);
        }
        wrong.map_or(Ok(()), Err)
    }

    fn link_fetch(&self, s: &Sitting, account: &[u8; 32], one: &Waiting, waits: &[Waiting]) -> Result<(), String> {
        let taking = || Ok::<_, String>(self.link_taking(&self.links_seen()?, &one.link)?.ok_or("the key to it is gone")?);
        let t = taking()?;
        let mut from = FromBox { d: self, s, account: *account, one, at: 0, piece: Vec::new(), read: 0, others: false };
        let mut added = false;
        if !t.took.contains(&one.id) {
            // a device that cannot open it leaves it to the others, until it
            // has another key: to ask for it keeps them from it (`FETCHING`)
            let left = |(keys, at): &(usize, Instant)| *keys == t.secrets.len() && at.elapsed().as_secs() < 2 * FETCHING;
            if s.memory(|l: &mut Looking| l.closed.get(&one.id).is_some_and(left)) == Some(true) {
                return Err(NO_KEY.into());
            }
            let mut head = vec![0; HEAD];
            if let Err(e) = from.read_exact(&mut head) {
                return if from.others { Ok(()) } else { Err(e.to_string()) };
            }
            let link = unhex(&one.link)?;
            let opened = t.secrets.iter().filter_map(|k| owner(k)).find_map(|o| o.open(&link, &head));
            // what opens with no key was sealed for nobody, and is let go of:
            // but only once every key the link gave out is surely here
            if opened.is_none() && !self.link_keys_here(s, &one.link, &t).unwrap_or(false) {
                s.memory(|l: &mut Looking| l.closed.insert(one.id.clone(), (t.secrets.len(), Instant::now())));
                return Err(NO_KEY.into());
            }
            if let Some(((name, key), size)) = opened.zip(size_of(one.size)) {
                let name = format!("{}{}", t.folder, safe_name(&name));
                let c = self.read_copy()?;
                let to = self.place(&c, &free(&name, &names_taken(&c)))?;
                drop(c);
                let mut file = Checked { from: Opening::new(key, size, &mut from), damaged: false };
                // a new file whatever is there by then: nothing is written over
                let took = self.by("files").take_new_file(&to, &mut file);
                added = took.is_ok();
                if let Err(e) = took.or_else(|e| if file.damaged { Ok(()) } else { Err(e) }) {
                    return if from.others { Ok(()) } else { Err(e) };
                }
            }
            // read again: it may have been turned on anew meanwhile
            let mut t = taking()?;
            t.count += u64::from(added);
            t.bytes += one.size;
            t.took.retain(|id| waits.iter().any(|w| w.id == *id));
            t.took.push(one.id.clone());
            self.keep_link(&path(&one.link, "adding"), &t)?;
            if t.bytes >= MOST_ADDED {
                // as much as may come: the link takes no more
                s.memory(|l: &mut Looking| (l.next, l.again) = (None, true));
            }
        }
        let what = format!("drop {} {}", one.link, one.id);
        match self.link_waits("DELETE", account, &what, &format!("/{}/{}", one.link, one.id))?.0 {
            204 => Ok(()),
            status => Err(format!("the links site answered {status}")),
        }
    }
}
