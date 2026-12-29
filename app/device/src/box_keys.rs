//! The account's box keys (docs/design/box-keys.md): the key each box's owner
//! signs with and an admin's secrets for ownership records, in one file of the
//! account's own storage, so every current device has them. This device keeps a
//! sealed copy of its own; the two are joined at each sync, never replaced
use crate::control::Added;
use crate::device::Device;
use commonty_storage::keys::DeviceKey;
use commonty_storage::{Client, VersionId};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::MutexGuard;
use zeroize::Zeroizing;

/// In the account's storage; Files hides the folder (core's names.rs)
pub const FILE: &str = ".commonty/box-keys";
const VERSION: u32 = 1;
/// this device's own copy (ownership.rs)
const KEPT: &str = "box-keys";
/// what an earlier version kept: the boxes this device added, still written
/// (which of them are its own), and its admin secret, still read
pub(crate) const ADDED: &str = "control-boxes";
pub(crate) const ADMIN_SECRET: &str = "control-admin-key";

/// An admin's secret for ownership records, and the generation of the
/// storage's keys it was made under: a removal moves that on, and whoever was
/// removed could read those made before
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Secret {
    secret: Zeroizing<String>,
    generation: u64,
}

impl Secret {
    pub(crate) fn open(&self) -> Result<crypto_box::SecretKey, String> {
        Ok(crypto_box::SecretKey::from(*Zeroizing::new(commonty_accounts::users::hex32(&self.secret)?)))
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct BoxKeys {
    version: u32,
    account: String,
    /// by the public half of the key made for the box: every adding makes one
    boxes: BTreeMap<String, Added>,
    /// by their public halves
    admin: BTreeMap<String, Secret>,
    /// public halves of keys and secrets that are done with
    gone: BTreeSet<String>,
    /// public halves an older app published, which the person asked to have
    /// replaced by the shared one
    #[serde(default)]
    replace: BTreeSet<String>,
    /// public halves of the keys of boxes a person took off the list. Kept,
    /// not gone: a claim made with one may still arrive, and the box is then
    /// listed again
    #[serde(default)]
    off: BTreeSet<String>,
}

/// What a stored file is to this account
enum Stored {
    Ours(BoxKeys),
    /// empty, damaged or another account's: nothing in it is taken
    Nothing,
    /// a later version's, left as it is
    Later,
}

/// What of a file and its conflict copies could be read
struct TakenIn<V> {
    keys: BoxKeys,
    /// the file itself
    head: Option<Zeroizing<Vec<u8>>>,
    /// the copies read whole, which may go once the file has what they hold
    copies: Vec<V>,
    /// copies not read this time: left where they are, for the next
    left: usize,
}

/// What is to be done about the admin secret (box-keys.md, points 9 to 12)
#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    /// the one held is the account's and nobody removed has it
    Nothing,
    Make,
    /// made, and not on a box yet
    Wait,
    Publish { public: String, at: u64 },
    /// an older app published a secret of its own
    Other,
}

pub(crate) fn public_of(seed: &str) -> Result<String, String> {
    let seed = Zeroizing::new(commonty_accounts::users::hex32(seed)?);
    Ok(hex::encode(SigningKey::from_bytes(&seed).verifying_key().to_bytes()))
}

impl BoxKeys {
    pub(crate) fn of(account: &str) -> BoxKeys {
        BoxKeys { version: VERSION, account: account.into(), boxes: BTreeMap::new(), admin: BTreeMap::new(), gone: BTreeSet::new(), replace: BTreeSet::new(), off: BTreeSet::new() }
    }

    fn is_empty(&self) -> bool {
        self.boxes.is_empty() && self.admin.is_empty() && self.gone.is_empty() && self.replace.is_empty() && self.off.is_empty()
    }

    fn read(bytes: &[u8], account: &str) -> Stored {
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }
        match serde_json::from_slice::<Version>(bytes) {
            Ok(v) if v.version > VERSION => return Stored::Later,
            _ => {}
        }
        match serde_json::from_slice::<BoxKeys>(bytes) {
            Ok(k) if k.account == account => Stored::Ours(k),
            _ => Stored::Nothing,
        }
    }

    /// A file and its conflict copies (whether each is the file itself, its
    /// version, what was read), joined. One copy that cannot be read holds
    /// up none of the rest; without the file itself nothing is joined, since
    /// writing it would replace what was not read
    fn take_in<V>(account: &str, all: impl IntoIterator<Item = (bool, V, Result<Zeroizing<Vec<u8>>, String>)>) -> Result<TakenIn<V>, String> {
        let mut t = TakenIn { keys: BoxKeys::of(account), head: None, copies: Vec::new(), left: 0 };
        for (is_file, version, read) in all {
            let bytes = match read {
                Ok(b) => b,
                Err(e) if is_file => return Err(e),
                Err(e) => {
                    eprintln!("box keys: a conflict copy left for the next sync: {e}");
                    t.left += 1;
                    continue;
                }
            };
            match BoxKeys::read(&bytes, account) {
                Stored::Ours(k) => {
                    t.keys.join(&k);
                    if !is_file {
                        t.copies.push(version);
                    }
                }
                Stored::Later => return Err("written by a later version of the app, left as it is".into()),
                Stored::Nothing => {}
            }
            if is_file {
                t.head = Some(bytes);
            }
        }
        Ok(t)
    }

    fn bytes(&self) -> Result<Zeroizing<Vec<u8>>, String> {
        serde_json::to_vec(self).map(Zeroizing::new).map_err(|e| e.to_string())
    }

    pub(crate) fn add_box(&mut self, a: Added) -> Result<(), String> {
        let public = public_of(&a.seed)?;
        if !self.gone.contains(&public) {
            self.boxes.entry(public).or_insert(a);
        }
        Ok(())
    }

    pub(crate) fn add_secret(&mut self, secret: &[u8; 32], generation: u64) -> String {
        let public = hex::encode(crypto_box::SecretKey::from(*secret).public_key().as_bytes());
        if !self.gone.contains(&public) {
            let s = self.admin.entry(public.clone()).or_insert(Secret { secret: Zeroizing::new(hex::encode(secret)), generation });
            // as early as anyone says: whoever was removed since may have it
            s.generation = s.generation.min(generation);
        }
        public
    }

    /// Everything of both; what either says is gone, is
    fn join(&mut self, other: &BoxKeys) {
        for a in other.boxes.values() {
            // one that does not read is dropped, never kept under a wrong name
            let _ = self.add_box(a.clone());
        }
        for s in other.admin.values() {
            if let Ok(k) = commonty_accounts::users::hex32(&s.secret) {
                self.add_secret(&Zeroizing::new(k), s.generation);
            }
        }
        self.gone.extend(other.gone.iter().cloned());
        self.replace.extend(other.replace.iter().cloned());
        self.off.extend(other.off.iter().cloned());
        self.boxes.retain(|k, _| !self.gone.contains(k));
        self.admin.retain(|k, _| !self.gone.contains(k));
    }

    pub(crate) fn drop_key(&mut self, public: &str) {
        self.boxes.remove(public);
        self.admin.remove(public);
        self.gone.insert(public.into());
    }

    /// The older app's key, to be replaced by the shared one
    pub(crate) fn replace(&mut self, public: &str) {
        self.replace.insert(public.into());
    }

    /// A box the controller does not know as the account's, off the list. A
    /// later adding makes a new key, and lists it again
    pub(crate) fn take_off(&mut self, box_key: &str) {
        let keys: Vec<String> = self.keys_of(box_key).into_iter().map(|(public, _)| public).collect();
        self.off.extend(keys);
    }

    pub(crate) fn is_off(&self, box_key: &str) -> bool {
        self.keys_of(box_key).iter().all(|(public, _)| self.off.contains(public))
    }

    /// The key a claim of the box is made with again: the latest that no mark
    /// takes off the list. With none the claim makes a new one, so a box that
    /// is added again is on the list on every device; a mark is never taken
    /// back, since another device's copy would only bring it again
    pub(crate) fn to_claim_with(&self, box_key: &str) -> Option<String> {
        self.keys_of(box_key).into_iter().map(|(public, _)| public).find(|public| !self.off.contains(public))
    }

    /// The keys made for one box, by their public halves, the latest first
    pub(crate) fn keys_of(&self, box_key: &str) -> Vec<(String, Added)> {
        let mut all: Vec<_> = self.boxes.iter().filter(|(_, a)| a.box_key == box_key).map(|(k, a)| (k.clone(), a.clone())).collect();
        all.sort_by_key(|(_, a)| std::cmp::Reverse(a.added));
        all
    }

    /// Each box once, as it was added
    pub(crate) fn list(&self) -> Vec<Added> {
        let boxes: BTreeSet<&str> = self.boxes.values().map(|a| a.box_key.as_str()).collect();
        let mut list: Vec<Added> = boxes.into_iter().filter_map(|b| self.keys_of(b).into_iter().next()).map(|(_, a)| a).collect();
        list.sort_by_key(|a| a.added);
        list
    }

    /// The admin secrets by their public halves, each with its generation
    pub(crate) fn generations(&self) -> BTreeMap<String, u64> {
        self.admin.iter().map(|(k, s)| (k.clone(), s.generation)).collect()
    }

    pub(crate) fn secrets(&self) -> &BTreeMap<String, Secret> {
        &self.admin
    }

    /// `held`: the account's own key at the controller and the time it was
    /// signed for; `generation`: the storage's now; `landed`: the secrets
    /// that are on a box
    pub(crate) fn step(&self, held: Option<(&str, u64)>, generation: u64, landed: &BTreeSet<String>, now: u64) -> Step {
        if let Some((k, _)) = held {
            match self.admin.get(k) {
                Some(s) if s.generation >= generation => return Step::Nothing,
                Some(_) => {}
                None if self.gone.contains(k) || self.replace.contains(k) => {}
                None => return Step::Other,
            }
        }
        // the first by name: two devices with the same file choose alike
        let Some((public, _)) = self.admin.iter().find(|(_, s)| s.generation >= generation) else { return Step::Make };
        if !landed.contains(public) {
            return Step::Wait;
        }
        // later than the one held, whatever this device's clock says
        Step::Publish { public: public.clone(), at: held.map_or(now, |(_, at)| now.max(at.saturating_add(1))) }
    }

    /// Secrets that are done with: made before the last removal, not the one
    /// held, and no record is sealed to them
    pub(crate) fn unused(&self, held: &str, generation: u64, sealed_to: &BTreeSet<String>) -> Vec<String> {
        self.admin.iter()
            .filter(|(k, s)| *k != held && s.generation < generation && !sealed_to.contains(*k))
            .map(|(k, _)| k.clone())
            .collect()
    }
}

/// What this sitting knows beside the keys themselves
#[derive(Default)]
pub(crate) struct Known {
    /// which of a box's keys the controller took last
    pub(crate) stands: BTreeMap<String, String>,
    /// the admin secrets known to be on a box
    pub(crate) landed: BTreeSet<String>,
    /// syncs begun, and the last of them that took in all the boxes had
    begun: u64,
    whole: u64,
    /// keys at the controller whose secret was not in the file, and the
    /// syncs begun when each was first seen
    strange: BTreeMap<String, u64>,
    /// what the last look at the admin secret had before it: with the same
    /// again nothing is asked
    pub(crate) looked: Option<Looked>,
}

/// The storage's generation, the secrets held with theirs (another device may
/// know of an earlier one), and those on a box
pub(crate) type Looked = (u64, BTreeMap<String, u64>, BTreeSet<String>);

impl Known {
    /// Whether a key whose secret is not in the file is an older app's: a
    /// device of ours publishes only what it left on a box before, so a whole
    /// sync begun after the key was seen has it. And whether it is seen for
    /// the first time
    pub(crate) fn an_older_apps(&mut self, public: &str) -> (bool, bool) {
        let first = !self.strange.contains_key(public);
        let seen = *self.strange.entry(public.into()).or_insert(self.begun);
        (self.whole > seen, first)
    }
}

/// One change of this device's copy at a time. Never held over a call to the
/// client or the network
static KEEPING: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Device {
    pub(crate) fn known_keys(&self) -> MutexGuard<'_, Known> {
        self.box_keys.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// This device's copy, with what an earlier version of the app kept. The
    /// copy is written here whenever it lacks some of that, whatever storage
    /// has: the generation an earlier version's secret is given is the one it
    /// was first seen under, never a later one. Under `KEEPING`
    fn kept_keys(&self, key: &dyn DeviceKey, generation: u64) -> Result<BoxKeys, String> {
        let account = hex::encode(self.account_key()?);
        let mut keys = BoxKeys::of(&account);
        let mut own = None;
        if let Some(b) = self.ownership_open(key, KEPT)? {
            match BoxKeys::read(&b, &account) {
                Stored::Ours(k) => {
                    keys.join(&k);
                    own = Some(k);
                }
                Stored::Later => return Err("this device's box keys were written by a later version of the app".into()),
                Stored::Nothing => {}
            }
        }
        if let Some(b) = self.ownership_open(key, ADDED)? {
            for a in serde_json::from_slice::<Vec<Added>>(&b).map_err(|e| e.to_string())? {
                keys.add_box(a)?;
            }
        }
        if let Some(b) = self.ownership_open(key, ADMIN_SECRET)? {
            let s: [u8; 32] = b.as_slice().try_into().map_err(|_| "the admin key kept here is damaged")?;
            keys.add_secret(&Zeroizing::new(s), generation);
        }
        if !keys.is_empty() && own.as_ref() != Some(&keys) {
            self.ownership_save(key, KEPT, &keys.bytes()?)?;
        }
        Ok(keys)
    }

    /// The boxes this device itself added: only it can sign their records
    /// again (`seal_to_old_boxes`)
    pub(crate) fn own_boxes(&self) -> Result<Vec<Added>, String> {
        let (key, _) = self.key_and_generation()?;
        match self.ownership_open(key.as_ref(), ADDED)? {
            Some(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
            None => Ok(vec![]),
        }
    }

    /// A key made for a box this device adds, kept before the claim: one
    /// whose answer is lost still has its key
    pub(crate) fn add_own_box(&self, a: &Added) -> Result<(), String> {
        self.change_box_keys(|keys, _| keys.add_box(a.clone()))?;
        let (key, _) = self.key_and_generation()?;
        let _one = KEEPING.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = self.own_boxes()?;
        list.retain(|o| o.box_key != a.box_key);
        list.push(a.clone());
        let bytes = Zeroizing::new(serde_json::to_vec(&list).map_err(|e| e.to_string())?);
        self.ownership_save(key.as_ref(), ADDED, &bytes)
    }

    fn key_and_generation(&self) -> Result<(std::sync::Arc<dyn DeviceKey>, u64), String> {
        self.with_client(|c| Ok((c.device_key(), c.ring().current().0)))
    }

    /// The account's box keys as this device has them, and the storage's
    /// generation now
    pub(crate) fn box_keys(&self) -> Result<(BoxKeys, u64), String> {
        let (key, generation) = self.key_and_generation()?;
        let _one = KEEPING.lock().unwrap_or_else(|e| e.into_inner());
        Ok((self.kept_keys(key.as_ref(), generation)?, generation))
    }

    /// A change, kept on this device at once and in storage behind it: when
    /// the client is out, the next sync takes it there
    pub(crate) fn change_box_keys<T>(&self, change: impl FnOnce(&mut BoxKeys, u64) -> Result<T, String>) -> Result<T, String> {
        let (key, generation) = self.key_and_generation()?;
        let out = {
            let _one = KEEPING.lock().unwrap_or_else(|e| e.into_inner());
            let mut keys = self.kept_keys(key.as_ref(), generation)?;
            let out = change(&mut keys, generation)?;
            self.ownership_save(key.as_ref(), KEPT, &keys.bytes()?)?;
            out
        };
        if let Some(Err(e)) = self.with_client_if_home(|c| self.join_box_keys(c)) {
            eprintln!("box keys: kept here, saved at the next sync: {e}");
        }
        Ok(out)
    }

    /// The file and every conflict copy of it joined with this device's copy,
    /// both written where that changed them. The file's version when it had
    /// everything already, and whether every copy could be read
    fn join_box_keys(&self, client: &mut Client) -> Result<(Option<VersionId>, bool), String> {
        let text = |e: commonty_storage::Error| e.to_string();
        let account = hex::encode(self.account_key()?);
        let conflict = format!("{FILE} (conflict from ");
        let all: Vec<_> = client.list_under(FILE).into_iter().filter(|l| l.name == FILE || l.name.starts_with(&conflict)).collect();
        let TakenIn { keys: stored, head, copies, left } =
            BoxKeys::take_in(&account, all.iter().map(|l| (l.name == FILE, l.version, client.get(&l.name).map(Zeroizing::new).map_err(text))))?;
        let key = client.device_key();
        let keys = {
            let _one = KEEPING.lock().unwrap_or_else(|e| e.into_inner());
            let kept = self.kept_keys(key.as_ref(), client.ring().current().0)?;
            let mut keys = kept.clone();
            keys.join(&stored);
            if keys != kept {
                self.ownership_save(key.as_ref(), KEPT, &keys.bytes()?)?;
            }
            keys
        };
        let whole = keys.bytes()?;
        if head.is_none() && keys.is_empty() {
            return Ok((None, left == 0));
        }
        let there = head.is_some_and(|h| *h == *whole);
        if !there {
            client.put(FILE, &whole).map_err(text)?;
        }
        // only those read whole, which the file has now; by version, since a
        // copy's name passes to another
        for v in &copies {
            client.delete_version(FILE, *v).map_err(text)?;
        }
        if !there || !copies.is_empty() {
            client.save().map_err(text)?;
            return Ok((None, left == 0));
        }
        client.resolve(FILE).map(|v| (Some(v.id), left == 0)).map_err(text)
    }

    /// Before a sync takes anything in: the file's version, for
    /// `box_keys_synced`
    pub(crate) fn box_keys_before(&self, client: &Client) -> Option<VersionId> {
        self.known_keys().begun += 1;
        client.resolve(FILE).ok().map(|v| v.id)
    }

    /// After a sync: the two joined. `told`: a box has this device's catalog;
    /// `whole`: all the boxes had was taken in. The secrets in a file that was
    /// there before the sync began, and that it left on a box, have landed
    pub(crate) fn box_keys_synced(&self, client: &mut Client, before: Option<VersionId>, told: bool, whole: bool) {
        let (at, all_read) = match self.join_box_keys(client) {
            Ok(done) => done,
            Err(e) => {
                eprintln!("box keys: left for the next sync: {e}");
                return;
            }
        };
        // a key not in a copy that was not read may be in it
        if whole && all_read {
            let mut known = self.known_keys();
            known.whole = known.begun;
        }
        if !told || at.is_none() || at != before || !client.on_boxes(FILE) {
            return;
        }
        // read from the file itself: a change since is not on a box
        let Ok(account) = self.account_key() else { return };
        let Ok(bytes) = client.get(FILE).map(Zeroizing::new) else { return };
        if let Stored::Ours(there) = BoxKeys::read(&bytes, &hex::encode(account)) {
            self.known_keys().landed.extend(there.admin.into_keys());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "aa";

    fn a_box(b: &str, seed: u8, added: u64) -> Added {
        serde_json::from_value(serde_json::json!({ "box_key": b, "seed": hex::encode([seed; 32]), "added": added })).unwrap()
    }
    fn with(boxes: &[Added], secrets: &[(u8, u64)]) -> BoxKeys {
        let mut k = BoxKeys::of(ME);
        boxes.iter().for_each(|a| k.add_box(a.clone()).unwrap());
        secrets.iter().for_each(|(s, g)| drop(k.add_secret(&[*s; 32], *g)));
        k
    }
    fn secret(s: u8) -> String {
        hex::encode(crypto_box::SecretKey::from([s; 32]).public_key().as_bytes())
    }
    fn joined(a: &BoxKeys, b: &BoxKeys) -> BoxKeys {
        let mut j = a.clone();
        j.join(b);
        let mut other = b.clone();
        other.join(a);
        assert!(j == other, "the same whichever is joined to the other");
        let mut again = j.clone();
        again.join(b);
        assert!(again == j, "and joined twice");
        j
    }
    fn boxes(k: &BoxKeys) -> Vec<String> {
        k.list().into_iter().map(|a| a.box_key).collect()
    }

    #[test]
    fn two_devices_that_wrote_at_once_keep_everything() {
        let j = joined(&with(&[a_box("b1", 1, 1)], &[(11, 0)]), &with(&[a_box("b2", 2, 2)], &[(12, 0)]));
        assert_eq!(boxes(&j), ["b1", "b2"]);
        assert_eq!(j.admin.len(), 2);
    }

    #[test]
    fn what_is_gone_does_not_come_back_and_a_later_adding_wins() {
        let offline = with(&[a_box("b1", 1, 1), a_box("b2", 2, 2)], &[(11, 0)]);
        let mut here = offline.clone();
        here.drop_key(&public_of(&a_box("b1", 1, 1).seed).unwrap());
        here.drop_key(&secret(11));
        let j = joined(&here, &offline);
        assert_eq!(boxes(&j), ["b2"]);
        assert!(j.admin.is_empty());
        // the same box added again, by a clock that is behind the first time
        let again = with(&[a_box("b1", 3, 0)], &[]);
        assert_eq!(boxes(&joined(&joined(&here, &again), &offline)), ["b1", "b2"]);
        // nor is it taken from a copy an earlier version of the app kept
        let mut k = here.clone();
        k.add_box(a_box("b1", 1, 1)).unwrap();
        k.add_secret(&[11; 32], 5);
        assert!(k == here);
    }

    #[test]
    fn two_keys_for_one_box_are_both_kept_and_the_box_is_listed_once() {
        let j = joined(&with(&[a_box("b1", 1, 1)], &[]), &with(&[a_box("b1", 2, 2)], &[]));
        assert_eq!(boxes(&j), ["b1"]);
        assert_eq!(j.keys_of("b1").iter().map(|(_, a)| a.added).collect::<Vec<_>>(), [2, 1]);
    }

    #[test]
    fn a_box_taken_off_is_claimed_with_a_new_key_and_no_old_copy_hides_it() {
        let mut here = with(&[a_box("b1", 1, 1)], &[]);
        let first = public_of(&a_box("b1", 1, 1).seed).unwrap();
        // a claim whose answer was lost is made again with the same key
        assert_eq!(here.to_claim_with("b1"), Some(first));
        here.take_off("b1");
        let marked = here.clone();
        assert_eq!(here.to_claim_with("b1"), None);
        // added again by a clock that is behind: still that key, not the marked one
        here.add_box(a_box("b1", 3, 0)).unwrap();
        let again = public_of(&a_box("b1", 3, 0).seed).unwrap();
        assert_eq!(here.to_claim_with("b1"), Some(again));
        for j in [joined(&here, &marked), joined(&marked, &here)] {
            assert!(!j.is_off("b1"));
            assert_eq!(j.keys_of("b1").len(), 2);
        }
    }

    #[test]
    fn a_box_taken_off_the_list_keeps_its_key_and_a_new_adding_lists_it() {
        let mut here = with(&[a_box("b1", 1, 1), a_box("b2", 2, 2)], &[]);
        let offline = here.clone();
        here.take_off("b1");
        let mut j = joined(&here, &offline);
        assert_eq!((j.is_off("b1"), j.is_off("b2")), (true, false));
        // a claim still on its way was made with it
        assert_eq!(j.keys_of("b1").len(), 1);
        j.add_box(a_box("b1", 3, 3)).unwrap();
        assert!(!j.is_off("b1"));
        // a file written before there was such a list
        let mut old: serde_json::Value = serde_json::from_slice(&offline.bytes().unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("off");
        assert!(matches!(BoxKeys::read(old.to_string().as_bytes(), ME), Stored::Ours(k) if k == offline));
    }

    #[test]
    fn one_copy_that_does_not_read_holds_up_none_of_the_others() {
        let file = |k: &BoxKeys| Ok(k.bytes().unwrap());
        let away = || Err("no box has it".to_string());
        let (a, b) = (with(&[a_box("b1", 1, 1)], &[]), with(&[a_box("b2", 2, 2)], &[]));
        let t = BoxKeys::take_in(ME, [(true, 1, file(&a)), (false, 2, away()), (false, 3, file(&b))]).unwrap();
        assert_eq!(boxes(&t.keys), ["b1", "b2"]);
        // it is not among those that may go, and is counted
        assert_eq!((t.copies, t.left, t.head.is_some()), (vec![3], 1, true));
        // the next time it reads
        let t = BoxKeys::take_in(ME, [(true, 1, file(&a)), (false, 2, file(&b))]).unwrap();
        assert_eq!((boxes(&t.keys).len(), t.copies, t.left), (2, vec![2], 0));
        // the file itself: never written over unread
        assert!(BoxKeys::take_in(ME, [(true, 1, away()), (false, 2, file(&b))]).is_err());
    }

    #[test]
    fn an_empty_a_damaged_a_later_and_anothers_file() {
        let k = with(&[a_box("b1", 1, 1)], &[(11, 0)]);
        let bytes = k.bytes().unwrap();
        assert!(matches!(BoxKeys::read(&bytes, ME), Stored::Ours(r) if r == k));
        assert!(matches!(BoxKeys::read(&bytes, "bb"), Stored::Nothing), "another account's");
        for bad in [&b""[..], b"{", b"[]", &bytes[..bytes.len() / 2]] {
            assert!(matches!(BoxKeys::read(bad, ME), Stored::Nothing));
        }
        assert!(matches!(BoxKeys::read(br#"{"version":2,"other":1}"#, ME), Stored::Later));
    }

    #[test]
    fn the_admin_secret_is_published_only_once_it_is_on_a_box_and_later_than_the_one_held() {
        let none = BTreeSet::new();
        let k = with(&[], &[(11, 0)]);
        let one = secret(11);
        let landed = BTreeSet::from([one.clone()]);
        assert_eq!(with(&[], &[]).step(None, 0, &none, 100), Step::Make);
        assert_eq!(k.step(None, 0, &none, 100), Step::Wait);
        assert_eq!(k.step(None, 0, &landed, 100), Step::Publish { public: one.clone(), at: 100 });
        assert_eq!(k.step(Some((&one, 100)), 0, &none, 200), Step::Nothing);
        // a removal moved the generation on: the one held is due
        assert_eq!(k.step(Some((&one, 100)), 1, &landed, 200), Step::Make);
        let k = with(&[], &[(11, 0), (12, 1)]);
        let two = secret(12);
        assert_eq!(k.step(Some((&one, 100)), 1, &landed, 200), Step::Wait);
        let landed = BTreeSet::from([one.clone(), two.clone()]);
        // held from the future: signed for the second after it
        assert_eq!(k.step(Some((&one, 9_000)), 1, &landed, 200), Step::Publish { public: two.clone(), at: 9_001 });
        assert_eq!(k.step(Some((&two, 9_001)), 1, &landed, 200), Step::Nothing);
        // the earlier one goes once no record is sealed to it
        assert!(k.unused(&two, 1, &BTreeSet::from([one.clone()])).is_empty());
        assert_eq!(k.unused(&two, 1, &none), [one]);
        // one made under the same generation, another device's: stays
        assert!(with(&[], &[(12, 1), (13, 1)]).unused(&two, 1, &none).is_empty());
        // whoever says it was made earlier is believed
        assert!(joined(&k, &with(&[], &[(12, 0)])).step(Some((&two, 1)), 1, &landed, 200) != Step::Nothing);
    }

    #[test]
    fn an_older_apps_key_is_noticed_and_replaced_only_when_asked() {
        let mut k = with(&[], &[(11, 0)]);
        let landed = BTreeSet::from([secret(11)]);
        let theirs = secret(50);
        assert_eq!(k.step(Some((&theirs, 100)), 0, &landed, 200), Step::Other);
        let mut known = Known::default();
        assert_eq!(known.an_older_apps(&theirs), (false, true), "its file may be on its way");
        (known.begun, known.whole) = (1, 1);
        assert_eq!(known.an_older_apps(&theirs), (true, false));
        k.replace(&theirs);
        assert_eq!(k.step(Some((&theirs, 100)), 0, &landed, 200), Step::Publish { public: secret(11), at: 200 });
        // that device updated: its secret joins, and opens what is sealed to it
        assert!(joined(&k, &with(&[], &[(50, 0)])).secrets().contains_key(&theirs));
    }
}
