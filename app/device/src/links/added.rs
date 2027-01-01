//! What others add through a link (docs/design/links.md, Adding). It waits on
//! the box, sealed to a key only this account has, until a device of the
//! account's fetches it: opened as it comes, stored as a new file in a folder
//! of its own, and dropped by the box only once the account's storage has it
//! on the boxes: until then the box's copy is the one that outlives this
//! device. The key goes the same way before a link gives it out. What a
//! stranger sent decides nothing but the last part of a name, made safe.
use super::*;
use crate::files::{free, names_taken};
use commonty_links::added::{safe_name, size_of, Opening, Owner, HEAD};
use commonty_links::door::MOST_BYTES;
use commonty_links::inbox::{Waiting, Waits, FETCHING, TOLD};
use commonty_links_boxes::waiting;
use zeroize::Zeroizing;

/// Where it goes: `Added by link/<what the link is called>/`.
const FOLDER: &str = "Added by link/";
/// A link opened as often as it may be is ended so long after: longer than a box
/// gives it again (`commonty_links::opens::LASTS`).
const AGAIN: Duration = Duration::from_secs(if cfg!(any(test, feature = "testing")) { 2 } else { 660 });
/// How much may come through one link until the person turns it on again.
const MOST_ADDED: u64 = if cfg!(test) { 3_000_000 } else { 20_000_000_000 };

/// How long another device has to bring what it fetched to the boxes, in
/// seconds. The box has it still, so a device that was lost loses nothing.
const ALONE: u64 = if cfg!(test) { 10 } else { 86_400 };
/// How soon to look whether what was written is sent, and for how long.
const SENT: Duration = Duration::from_secs(3);
const SENDING: Duration = Duration::from_secs(120);

const NO_KEY: &str = "it is sealed to a key of another device's, which is not here yet";

/// A file that was fetched: its path (none: it did not come whole), the device
/// that did, and when.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Here {
    path: Option<String>,
    by: String,
    at: u64,
}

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
    /// How many did not come whole, or were sealed for nobody.
    #[serde(default)]
    broken: u64,
    /// Fetched, and perhaps not yet dropped by the box.
    #[serde(default)]
    took: BTreeMap<String, Here>,
    /// Whose link it is and to what, where its app asks the person about each
    /// (`links_brought`). An older app leaves it out when it writes this: what
    /// came is in the folder then, and only there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    of: Option<(String, Vec<String>)>,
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
        let took: BTreeMap<String, Here> = all.iter().flat_map(|t| t.took.clone()).collect();
        Ok(all.pop().map(|t| Taking { secrets, took, ..t }))
    }

    /// Others may add from now on: with the key there was, if any, and room for
    /// as much again.
    pub(super) fn link_takes(&self, seen: &Seen, id: &str, r: &Record) -> Result<(), String> {
        let was = self.link_taking(seen, id)?;
        let of = (r.app != "files").then(|| (r.app.clone(), r.from.clone()));
        let folder = match &was {
            Some(t) => t.folder.clone(),
            None => {
                let name = safe_name(&seen.of(self, r, &Shown::default())?.0);
                let called = |n: usize| if n == 1 { format!("{FOLDER}{name}/") } else { format!("{FOLDER}{name} ({n})/") };
                // what an app asks about is what came through its link alone:
                // that folder is no other link's, made before it or after
                let mut others: Vec<String> = self.links_taking(seen)?.into_iter().filter(|t| of.is_some() || t.of.is_some()).map(|t| t.folder).collect();
                if of.is_some() {
                    others.extend(names_taken(&seen.c));
                }
                (1..).map(called).find(|f| !others.iter().any(|o| o.to_lowercase().starts_with(&f.to_lowercase()))).ok_or("no name for its folder")?
            }
        };
        let secrets = match &was {
            Some(t) => t.secrets.clone(),
            None => vec![Zeroizing::new(hex::encode(*Owner::new().map_err(|e| e.to_string())?.secret()))],
        };
        let (count, took) = was.map_or_else(Default::default, |t| (t.count, t.took));
        self.keep_link(&path(id, "adding"), &Taking { secrets, folder, count, bytes: 0, broken: 0, took, of })
    }

    fn links_taking(&self, seen: &Seen) -> Result<Vec<Taking>, String> {
        let ids = seen.kept.keys().filter_map(|p| p.strip_prefix(DIR)?.strip_suffix("/adding"));
        ids.filter_map(|id| self.link_taking(seen, id).transpose()).collect()
    }

    /// Where what others added through the links of `app` lies, and what each
    /// link is to: also of one that ended, for as long as something is there.
    pub fn links_brought(&self, app: &str) -> Result<Vec<(Vec<String>, String)>, String> {
        let all = self.links_taking(&self.links_seen()?)?;
        Ok(all.into_iter().filter_map(|t| t.of.filter(|o| o.0 == app).map(|o| (o.1, t.folder))).collect())
    }

    /// One of those files to the trash of Files, once the person answered.
    pub fn links_brought_drop(&self, app: &str, name: &str) -> Result<(), String> {
        if !self.links_brought(app)?.iter().any(|(_, folder)| name.starts_with(folder)) {
            return Err("it did not come through a link".into());
        }
        self.by("links").with_client_mut(|c| c.delete(name).map(drop).map_err(|e| e.to_string()))
    }

    /// Whether this device could be lost now, and what `seen` has under a
    /// path would not be: its bytes are on the boxes, and so is the word of
    /// them. `what` names it. Looked at again soon if not.
    fn link_sent(&self, s: &Sitting, seen: &Seen, what: &str, there: bool) -> bool {
        // `seen` first, then the count: every write it has is counted
        let now = seen.c.writes().now();
        let sent = there && !seen.c.unsent();
        s.memory(|l: &mut Looking| {
            let (count, at) = *l.written.entry(what.to_string()).or_insert((now.count.max(1), Instant::now()));
            let sent = sent || there && now.done >= count;
            if sent {
                l.written.remove(what);
            } else if at.elapsed() < SENDING {
                let soon = Instant::now() + SENT;
                l.next = Some(l.next.map_or(soon, |n| n.min(soon)));
            }
            sent
        }) == Some(true)
    }

    /// The same as `link_adds`, but a key goes out only when it would outlive
    /// this device: what is sealed to one that is lost opens for nobody.
    /// `out`: the one the link gives already.
    pub(super) fn link_adds_now(&self, s: &Sitting, seen: &Seen, id: &str, r: &Record, out: Option<&Adds>) -> Result<Option<Adds>, String> {
        let Some(adds) = self.link_adds(seen, id, r)? else { return Ok(None) };
        let sent = || self.link_sent(s, seen, &format!("{id}/{}", adds.to), seen.c.on_boxes(&path(id, "adding")));
        Ok(if out == Some(&adds) || sent() { Some(adds) } else { None })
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
        Ok(json!({ "count": t.count, "broken": t.broken, "folder": t.folder.trim_end_matches('/'), "full": t.bytes >= MOST_ADDED, "most": MOST_ADDED, "failed": stuck }))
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

    pub(crate) fn link_waits(&self, method: &str, account: &[u8; 32], what: &str, at: &str) -> Result<(u16, Vec<u8>), String> {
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
        let Waits { files: waits, more } = serde_json::from_slice(&told).map_err(|e| e.to_string())?;
        let (mut wrong, mut fetched) = (None, false);
        for one in waits.iter().filter(|w| ids.contains(&w.link)) {
            let got = self.link_fetch(s, &account, one, &waits);
            fetched |= got == Ok(true);
            s.memory(|l: &mut Looking| match &got {
                Ok(_) => l.stuck.remove(&one.link),
                Err(e) => l.stuck.insert(one.link.clone(), e.clone()),
            });
            if !s.now() {
                return Err("locked".into());
            }
            wrong = got.err().or(wrong);
        }
        wrong = self.link_drops(s, &account, &waits).err().or(wrong);
        // the key of a link that ended goes a while after the last file came:
        // one may have been on its way as it ended. Not while the box has more
        // than it names, which may be this link's
        let seen = self.links_seen()?;
        ids.retain(|id| !waits.iter().any(|w| w.link == *id));
        for id in ids {
            // its app still asks the person about some of it (`links_brought`)
            let asks = self.link_taking(&seen, &id)?.is_some_and(|t| t.of.is_some() && seen.c.list().iter().any(|l| l.path.starts_with(&t.folder)));
            let over = !asks && self.link_record(&seen, &id)?.is_none_or(|r| r.gone);
            let name = format!("{id}/adding");
            let since = s.memory(|l: &mut Looking| if over { l.since.entry(name.clone()).or_insert_with(Instant::now).elapsed() } else { l.since.remove(&name); Duration::ZERO });
            if !more && since.is_some_and(|t| t > GRACE) {
                self.forget_links(&|p| p == path(&id, "adding"))?;
            }
        }
        // more waits than the box told of, and some of it was new
        if wrong.is_none() && fetched && waits.len() >= TOLD {
            s.memory(|l: &mut Looking| l.next = None);
        }
        wrong.map_or(Ok(()), Err)
    }

    /// Tells the box to drop what would outlive this device now.
    fn link_drops(&self, s: &Sitting, account: &[u8; 32], waits: &[Waiting]) -> Result<(), String> {
        let seen = self.links_seen()?;
        let mut took = Vec::new();
        let links: BTreeSet<&str> = waits.iter().map(|w| w.link.as_str()).collect();
        for link in links {
            for (id, here) in self.link_taking(&seen, link)?.map(|t| t.took).unwrap_or_default() {
                if waits.iter().any(|w| w.link == link && w.id == id) {
                    took.push((link, id, here.path));
                }
            }
        }
        let paths: BTreeSet<&str> = took.iter().filter_map(|(.., p)| p.as_deref()).collect();
        let away = seen.c.not_on_boxes(|p| paths.contains(p));
        for (link, id, at) in &took {
            // what it says of it (that it did not come whole) is kept too
            if !self.link_sent(s, &seen, id, at.as_ref().is_none_or(|p| !away.contains(p))) {
                continue;
            }
            if !s.now() {
                return Err("locked".into());
            }
            match self.link_waits("DELETE", account, &format!("drop {link} {id}"), &format!("/{link}/{id}"))?.0 {
                204 => {}
                status => return Err(format!("the links site answered {status}")),
            }
        }
        Ok(())
    }

    /// Whether what was taken is another device's to bring to the boxes, and
    /// it has not: this one takes it too then.
    fn link_alone(&self, here: &Here) -> Result<bool, String> {
        let Some(path) = &here.path else { return Ok(false) };
        if now().saturating_sub(here.at) <= ALONE || here.by == self.link_device()? {
            return Ok(false);
        }
        Ok(!self.read_copy()?.not_on_boxes(|p| p == path).is_empty())
    }

    /// True: it came. The box has it until `link_drops`.
    fn link_fetch(&self, s: &Sitting, account: &[u8; 32], one: &Waiting, waits: &[Waiting]) -> Result<bool, String> {
        let taking = || Ok::<_, String>(self.link_taking(&self.links_seen()?, &one.link)?.ok_or("the key to it is gone")?);
        let t = taking()?;
        let again = match t.took.get(&one.id) {
            Some(here) if !self.link_alone(here)? => return Ok(false),
            took => took.is_some(),
        };
        let mut from = FromBox { d: self, s, account: *account, one, at: 0, piece: Vec::new(), read: 0, others: false };
        // a device that cannot open it leaves it to the others, until it
        // has another key: to ask for it keeps them from it (`FETCHING`)
        let left = |(keys, at): &(usize, Instant)| *keys == t.secrets.len() && at.elapsed().as_secs() < 2 * FETCHING;
        if s.memory(|l: &mut Looking| l.closed.get(&one.id).is_some_and(left)) == Some(true) {
            return Err(NO_KEY.into());
        }
        let mut head = vec![0; HEAD];
        if let Err(e) = from.read_exact(&mut head) {
            return if from.others { Ok(false) } else { Err(e.to_string()) };
        }
        let link = unhex(&one.link)?;
        let opened = t.secrets.iter().filter_map(|k| owner(k)).find_map(|o| o.open(&link, &head));
        // what opens with no key was sealed for nobody, and is let go of:
        // but only once every key the link gave out is surely here
        if opened.is_none() && !self.link_keys_here(s, &one.link, &t).unwrap_or(false) {
            s.memory(|l: &mut Looking| l.closed.insert(one.id.clone(), (t.secrets.len(), Instant::now())));
            return Err(NO_KEY.into());
        }
        let mut stored = None;
        if let Some(((name, key), size)) = opened.zip(size_of(one.size)) {
            let name = format!("{}{}", t.folder, safe_name(&name));
            let c = self.read_copy()?;
            let to = self.place(&c, &free(&name, &names_taken(&c)))?;
            drop(c);
            let mut file = Checked { from: Opening::new(key, size, &mut from), damaged: false };
            // a new file whatever is there by then: nothing is written over
            match self.by("files").take_new_file(&to, &mut file) {
                Ok(()) => stored = Some(to),
                Err(_) if file.damaged => {}
                Err(e) => return if from.others { Ok(false) } else { Err(e) },
            }
        }
        // read again: it may have been turned on anew meanwhile
        let mut t = taking()?;
        if !again {
            t.count += u64::from(stored.is_some());
            t.broken += u64::from(stored.is_none());
            t.bytes += one.size;
        }
        // one the box does not tell this device of may be what another fetches
        // (`FETCHING`): that one's note stays, or it would take it again
        t.took.retain(|id, h| waits.iter().any(|w| w.id == *id) || now().saturating_sub(h.at) < 2 * FETCHING);
        t.took.insert(one.id.clone(), Here { path: stored, by: self.link_device()?, at: now() });
        self.keep_link(&path(&one.link, "adding"), &t)?;
        if t.bytes >= MOST_ADDED {
            // as much as may come: the link takes no more
            s.memory(|l: &mut Looking| (l.next, l.again) = (None, true));
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The record as an app from before approval knows it.
    #[derive(Serialize, Deserialize)]
    struct Before {
        secrets: Vec<String>,
        folder: String,
        count: u64,
        bytes: u64,
        #[serde(default)]
        broken: u64,
        #[serde(default)]
        took: BTreeMap<String, Here>,
    }

    #[test]
    fn an_app_from_before_approval_reads_the_record_and_loses_no_key() {
        let of = Some(("photos".to_string(), vec!["album/a".to_string()]));
        let t = Taking { secrets: vec![Zeroizing::new("ab".into())], folder: format!("{FOLDER}Lake/"), count: 3, bytes: 9, broken: 1, took: BTreeMap::new(), of: of.clone() };
        let old: Before = serde_json::from_slice(&serde_json::to_vec(&t).unwrap()).unwrap();
        // what it writes back is read here: the key, the folder and the counts as they were
        let back: Taking = serde_json::from_slice(&serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!((back.secrets[0].as_str(), &back.folder, back.count, back.bytes, back.broken), ("ab", &t.folder, 3, 9, 1));
        assert_eq!(back.of, None);
        // a link of Files is written as it always was
        let files = serde_json::to_string(&Taking { of: None, ..t }).unwrap();
        assert!(!files.contains("\"of\""));
    }
}
