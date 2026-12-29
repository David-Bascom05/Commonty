// What every device of the member shares about backups, one file in the
// personal space beside the app's settings (hidden from Files and the drive
// with the rest of `.commonty/`, never under `.commonty/backups/`, which
// cleanup reads as chunk lists): each device's name and kind as it last
// said, its folders and its schedule. Written through storage's own versioned,
// synced files. What a later version adds is kept as it is by this one.

use serde::{Deserialize, Serialize};
use commonty_storage::merged;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub const PATH: &str = ".commonty/backup-settings";

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Shared {
    pub devices: BTreeMap<String, DeviceInfo>,
    // what this version does not know, written back as it was
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceInfo {
    pub name: String,
    // a backup was begun here and has not ended by itself or been stopped by the
    // member: a lock ends the work, and the next unlock begins it again
    pub running: bool,
    // "computer" or "phone"
    pub kind: String,
    // "windows", "macos", "linux", "android"
    pub system: String,
    // the line under the name: system and version, disks
    pub meta: String,
    pub folders: Vec<String>,
    pub schedule: Schedule,
    // the slot of the last scheduled backup that ran, seconds since 1970
    pub last_scheduled: u64,
    // the ids this computer had before it was set up again (again.rs)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<String>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for DeviceInfo {
    fn default() -> Self {
        DeviceInfo {
            running: false,
            name: String::new(),
            kind: "computer".into(),
            system: String::new(),
            meta: String::new(),
            folders: vec![],
            schedule: Schedule::default(),
            last_scheduled: 0,
            was: vec![],
            other: Map::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Freq {
    Weekly,
    Daily,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Schedule {
    pub on: bool,
    pub freq: Freq,
    // 0 Monday .. 6 Sunday
    pub day: u8,
    pub hour: u8,
    // the member's clock as the page last saw it: minutes east of UTC
    pub tz_minutes: i32,
}

impl Default for Schedule {
    // off by default; offered as Sundays at two in the morning
    fn default() -> Self {
        Schedule { on: false, freq: Freq::Weekly, day: 6, hour: 2, tz_minutes: 0 }
    }
}

impl Shared {
    pub fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
}

// A change the page asks for, checked here: the window says what, never
// where on the disk (folders are added through the system's dialog, in
// the app)
#[derive(Deserialize, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Change {
    pub schedule: Option<Schedule>,
    pub remove_folder: Option<String>,
}

pub fn apply(shared: &mut Shared, device: &str, change: &Change) -> Result<(), String> {
    let d = shared.devices.get_mut(device).ok_or("no such device")?;
    if let Some(s) = change.schedule {
        if s.day > 6 || s.hour > 23 || s.tz_minutes.abs() > 14 * 60 {
            return Err("not a time of the week".into());
        }
        d.schedule = s;
    }
    if let Some(f) = &change.remove_folder {
        d.folders.retain(|x| x != f);
    }
    Ok(())
}

pub fn add_folders(shared: &mut Shared, device: &str, picked: &[std::path::PathBuf]) -> Result<(), String> {
    let d = shared.devices.get_mut(device).ok_or("no such device")?;
    for p in picked {
        if !p.is_absolute() {
            return Err("pick a folder on this computer".into());
        }
        let s = p.to_string_lossy().into_owned();
        // a folder inside one already chosen adds nothing; one around
        // chosen ones takes their place
        if d.folders.iter().any(|f| p.starts_with(f)) {
            continue;
        }
        d.folders.retain(|f| !std::path::Path::new(f).starts_with(p));
        d.folders.push(s);
    }
    d.folders.sort();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one() -> Shared {
        let mut s = Shared::default();
        s.devices.insert("a1".into(), DeviceInfo { name: "Desk PC".into(), ..DeviceInfo::default() });
        s
    }

    #[test]
    fn changes_are_checked() {
        let mut s = one();
        let bad = Change { schedule: Some(Schedule { hour: 24, ..Schedule::default() }), ..Change::default() };
        assert!(apply(&mut s, "a1", &bad).is_err());
        assert!(apply(&mut s, "zz", &Change::default()).is_err());
        let ok = Change { schedule: Some(Schedule { on: true, freq: Freq::Daily, day: 0, hour: 3, tz_minutes: -300 }), ..Change::default() };
        apply(&mut s, "a1", &ok).unwrap();
        assert!(s.devices["a1"].schedule.on);
        assert_eq!(Shared::parse_strict(&s.bytes()).unwrap(), s);
    }

    #[test]
    fn folders_inside_chosen_ones_are_not_added_twice() {
        let mut s = one();
        let root = std::env::temp_dir();
        add_folders(&mut s, "a1", &[root.join("a/b"), root.join("c")]).unwrap();
        add_folders(&mut s, "a1", &[root.join("a/b/c")]).unwrap();
        assert_eq!(s.devices["a1"].folders.len(), 2);
        add_folders(&mut s, "a1", &[root.join("a")]).unwrap();
        let f = &s.devices["a1"].folders;
        assert_eq!(f.len(), 2, "{f:?}");
        assert!(add_folders(&mut s, "a1", &["relative".into()]).is_err());
    }

    // an older version that changes a schedule must not take away what a later
    // one wrote, such as which backups are to be kept
    #[test]
    fn what_a_later_version_wrote_stays() {
        let mut s = Shared::parse_strict(br#"{"devices":{"x":{"name":"P","keep":{"folders":9}}},"pinned":["x/1"]}"#).unwrap();
        apply(&mut s, "x", &Change { schedule: Some(Schedule::default()), ..Change::default() }).unwrap();
        let v: Value = serde_json::from_slice(&s.bytes()).unwrap();
        assert_eq!((&v["pinned"][0], &v["devices"]["x"]["keep"]["folders"]), (&Value::from("x/1"), &Value::from(9)));
    }
}

// ---- the shared file: read, changed, written over the version that was read ----
//
// Only "there is no such file" is an empty start. A box that did not answer,
// one that refused, a file that does not parse: nothing is written, and the
// page says the settings could not be read. A write goes only over the
// version that was read: another device's change in between is not lost, the
// write is refused and the change made again on what is there now. What two
// devices wrote without knowing of each other is joined (storage's merged.rs):
// neither hides the other's folders or schedule.

/// The file's two ends, as the storage client gives them (and a test fake)
pub trait SettingsFile {
    type Ver;
    /// the bytes and the version they are
    fn read(&self) -> std::result::Result<(Vec<u8>, Self::Ver), commonty_storage::Error>;
    /// `data` as the file's next version, over `base` (none: the file is new)
    fn write_over(&mut self, data: &[u8], base: Option<Self::Ver>) -> std::result::Result<(), commonty_storage::Error>;
}

impl Shared {
    /// `bytes` as settings; a file that does not parse is an error, not empty settings
    pub fn parse_strict(bytes: &[u8]) -> std::result::Result<Shared, String> {
        serde_json::from_slice(bytes).map_err(|e| format!("the settings file is damaged: {e}"))
    }
}

/// The settings and the version they were read at; none for a file that does not exist yet
pub fn load<F: SettingsFile>(f: &F) -> std::result::Result<(Shared, Option<F::Ver>), String> {
    match f.read() {
        Ok((bytes, v)) => Ok((Shared::parse_strict(&bytes)?, Some(v))),
        Err(commonty_storage::Error::NotFound(_)) => Ok((Shared::default(), None)),
        Err(e) => Err(format!("the settings could not be read: {e}")),
    }
}

/// Reads, changes and writes the settings in one step, over what was read
pub fn update<F: SettingsFile>(f: &mut F, change: impl FnOnce(&mut Shared) -> std::result::Result<(), String>) -> std::result::Result<Shared, String> {
    let (mut s, base) = load(f)?;
    change(&mut s)?;
    f.write_over(&s.bytes(), base).map_err(|e| match e {
        commonty_storage::Error::Refused(_) => "the settings changed on another device meanwhile: try again".to_string(),
        e => format!("the settings were not saved: {e}"),
    })?;
    Ok(s)
}

impl SettingsFile for commonty_storage::client::Client {
    type Ver = merged::Merged<Shared>;
    fn read(&self) -> std::result::Result<(Vec<u8>, Self::Ver), commonty_storage::Error> {
        let m = merged::read::<Shared>(self, PATH)?;
        let bytes = m.value.as_ref().map(Shared::bytes).ok_or_else(|| commonty_storage::Error::NotFound(PATH.into()))?;
        Ok((bytes, m))
    }
    fn write_over(&mut self, data: &[u8], base: Option<Self::Ver>) -> std::result::Result<(), commonty_storage::Error> {
        let value = Shared::parse_strict(data).map_err(commonty_storage::Error::Refused)?;
        match base {
            Some(m) => merged::write(self, PATH, &m, &value).map(|_| ()),
            None => self.put_over(PATH, data, None, &[]).map(|_| ()),
        }
    }
}

impl merged::Mergeable for Shared {
    fn decode(bytes: &[u8]) -> Option<Self> {
        Shared::parse_strict(bytes).ok()
    }
    fn encode(&self) -> Vec<u8> {
        self.bytes()
    }
    fn merge(base: Option<&Self>, a: &Self, b: &Self) -> Self {
        let v = |s: &Self| serde_json::to_value(s).unwrap_or_default();
        serde_json::from_value(join(base.map(v).as_ref(), &v(a), &v(b))).unwrap_or_else(|_| a.clone())
    }
}

// Two sides of one value, `base` what both were made from: the side that changed
// it, and where both did, entry by entry in lists and maps, else the later number
// or one of the two, the same on every device
fn join(base: Option<&Value>, a: &Value, b: &Value) -> Value {
    if a == b || base == Some(b) {
        return a.clone();
    }
    if base == Some(a) {
        return b.clone();
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let was = |k: &str| base.and_then(|v| v.get(k));
            let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            let one = |k: &String| match (x.get(k), y.get(k)) {
                (Some(p), Some(q)) => Some(join(was(k), p, q)),
                // taken away on the other side, unless this one changed it
                (Some(p), None) | (None, Some(p)) => (was(k) != Some(p)).then(|| p.clone()),
                (None, None) => None,
            };
            Value::Object(keys.into_iter().filter_map(|k| Some((k.clone(), one(k)?))).collect())
        }
        (Value::Array(x), Value::Array(y)) => {
            let was = base.and_then(|v| v.as_array());
            let kept = |v: &&Value| (x.contains(v) && y.contains(v)) || !was.is_some_and(|w| w.contains(v));
            let mut all: Vec<Value> = x.iter().chain(y).filter(kept).cloned().collect();
            all.sort_by_key(|v| v.to_string());
            all.dedup();
            Value::Array(all)
        }
        (Value::Number(x), Value::Number(y)) if x.as_f64() != y.as_f64() => if x.as_f64() > y.as_f64() { a.clone() } else { b.clone() },
        _ => std::cmp::max_by_key(a, b, |v| v.to_string()).clone(),
    }
}

#[cfg(test)]
mod shared_file_tests {
    use super::*;
    use commonty_storage::Error as E;

    // a file that answers as told, and keeps what was written
    struct Fake {
        file: Option<(Vec<u8>, u32)>,
        read_fails: Option<fn() -> E>,
        // another device writes just before this one does
        rival: Option<Vec<u8>>,
        wrote: Vec<Vec<u8>>,
    }
    impl Fake {
        fn with(s: &Shared) -> Fake {
            Fake { file: Some((s.bytes(), 1)), read_fails: None, rival: None, wrote: vec![] }
        }
    }
    impl SettingsFile for Fake {
        type Ver = u32;
        fn read(&self) -> Result<(Vec<u8>, u32), E> {
            if let Some(f) = self.read_fails {
                return Err(f());
            }
            self.file.clone().ok_or_else(|| E::NotFound(PATH.into()))
        }
        fn write_over(&mut self, data: &[u8], base: Option<u32>) -> Result<(), E> {
            if let Some(r) = self.rival.take() {
                self.file = Some((r, self.file.as_ref().map_or(1, |f| f.1) + 1));
            }
            if self.file.as_ref().map(|f| f.1) != base {
                return Err(E::Refused("changed".into()));
            }
            self.wrote.push(data.to_vec());
            self.file = Some((data.to_vec(), base.unwrap_or(0) + 1));
            Ok(())
        }
    }

    fn mine() -> Shared {
        let mut s = Shared::default();
        s.other.insert("a".into(), 5.into());
        s.devices.insert("a1".into(), DeviceInfo { name: "Laptop".into(), ..DeviceInfo::default() });
        s
    }

    #[test]
    fn a_box_that_does_not_answer_writes_nothing() {
        for fail in [(|| E::BoxesAway { asked: 3 }) as fn() -> E, || E::NotEnoughPieces { have: 1, need: 2 }, || E::OnItsWay("x".into())] {
            let mut f = Fake::with(&mine());
            f.read_fails = Some(fail);
            let r = update(&mut f, |s| {
                s.other.insert("x".into(), 1.into());
                Ok(())
            });
            assert!(r.unwrap_err().contains("could not be read"));
            assert!(f.wrote.is_empty(), "nothing is written over what was not read");
        }
    }

    #[test]
    fn a_box_that_refuses_writes_nothing() {
        let mut f = Fake::with(&mine());
        f.read_fails = Some(|| E::Refused("no".into()));
        assert!(load(&f).is_err());
        assert!(update(&mut f, |_| Ok(())).is_err());
        assert!(f.wrote.is_empty());
    }

    #[test]
    fn a_damaged_file_is_not_empty_settings() {
        let mut f = Fake::with(&mine());
        f.file = Some((b"{ not json".to_vec(), 1));
        assert!(load(&f).unwrap_err().contains("damaged"));
        assert!(update(&mut f, |_| Ok(())).is_err());
        assert!(f.wrote.is_empty());
    }

    #[test]
    fn no_such_file_is_the_one_empty_start() {
        let mut f = Fake { file: None, read_fails: None, rival: None, wrote: vec![] };
        let (s, v) = load(&f).unwrap();
        assert_eq!((s, v), (Shared::default(), None));
        let s = update(&mut f, |s| {
            s.other.insert("p".into(), 1.into());
            Ok(())
        })
        .unwrap();
        assert!(s.other.contains_key("p"));
        assert_eq!(f.wrote.len(), 1);
    }

    #[test]
    fn a_change_is_made_on_what_was_read_and_kept() {
        let mut f = Fake::with(&mine());
        let s = update(&mut f, |s| {
            s.other.insert("b".into(), 6.into());
            Ok(())
        })
        .unwrap();
        assert!(s.other.contains_key("a") && s.other.contains_key("b"), "what was there stays");
    }

    #[test]
    fn two_devices_at_once_never_overwrite_each_other() {
        let mut f = Fake::with(&mine());
        let mut theirs = mine();
        theirs.other.insert("c".into(), 9.into());
        f.rival = Some(theirs.bytes());
        // this device read version 1; the other wrote version 2 before this write
        let r = update(&mut f, |s| {
            s.other.insert("b".into(), 6.into());
            Ok(())
        });
        assert!(r.unwrap_err().contains("another device"));
        assert!(f.wrote.is_empty(), "the other device's file is untouched");
        // the change made again on what is there now keeps both
        let s = update(&mut f, |s| {
            s.other.insert("b".into(), 6.into());
            Ok(())
        })
        .unwrap();
        assert!(s.other.contains_key("c") && s.other.contains_key("b"));
    }

    #[test]
    fn what_two_devices_wrote_apart_is_joined() {
        use merged::Mergeable;
        let base = mine();
        let (mut a, mut b) = (base.clone(), base.clone());
        a.devices.get_mut("a1").unwrap().schedule.on = true;
        a.devices.get_mut("a1").unwrap().folders = vec!["/x".into()];
        b.devices.insert("b2".into(), DeviceInfo { name: "Desk".into(), folders: vec!["/y".into()], ..DeviceInfo::default() });
        b.devices.get_mut("a1").unwrap().last_scheduled = 9;
        let both = Shared::merge(Some(&base), &a, &b);
        assert_eq!(both, Shared::merge(Some(&base), &b, &a));
        assert!(both.devices["a1"].schedule.on && both.devices["a1"].last_scheduled == 9);
        assert_eq!((both.devices["a1"].folders.len(), both.devices["b2"].folders.len()), (1, 1));
        assert_eq!(Shared::merge(Some(&base), &a, &a), a);
        // a folder taken away on one side stays away
        let mut less = a.clone();
        less.devices.get_mut("a1").unwrap().folders.clear();
        assert!(Shared::merge(Some(&a), &less, &both).devices["a1"].folders.is_empty());
        // nothing known of what both came from: neither is lost
        let all = Shared::merge(None, &a, &b);
        assert!(all.devices["a1"].schedule.on && all.devices.contains_key("b2"));
    }
}
