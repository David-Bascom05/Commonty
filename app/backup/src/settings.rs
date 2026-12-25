// What every device of the member shares about backups, one file in the
// personal space beside the app's settings (hidden from Files and the drive
// with the rest of `.commonty/`, never under `.commonty/backups/`, which
// cleanup reads as chunk lists): each device's name and kind as it last
// said, its folders, schedule and retention, and the backups pinned. Written
// through storage's own versioned, synced files, so a pin (which decides
// what thinning may remove) is as crash-safe as any file.

use commonty_backup::retention::Policy;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const PATH: &str = ".commonty/backup-settings";

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Shared {
    pub devices: BTreeMap<String, DeviceInfo>,
    // backups the member marked "Keep this backup", by id ("device/time")
    pub pinned: BTreeSet<String>,
    // mass changes the member has seen, by backup id
    pub seen: BTreeSet<String>,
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
    // per kind of backup: "computer", "folders", "phone"
    pub keep: BTreeMap<String, Keep>,
    // the slot of the last scheduled backup that ran, seconds since 1970
    pub last_scheduled: u64,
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
            keep: BTreeMap::new(),
            last_scheduled: 0,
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

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Keep {
    pub all: bool,
    pub newest: u32,
    pub weekly: u32,
    pub monthly: u32,
    pub on_demand: bool,
}

impl Default for Keep {
    fn default() -> Self {
        let p = Policy::default();
        Keep { all: p.keep_all, newest: p.newest, weekly: p.weekly, monthly: p.monthly, on_demand: p.keep_on_demand }
    }
}

impl Keep {
    pub fn policy(&self) -> Policy {
        Policy { keep_all: self.all, newest: self.newest, weekly: self.weekly, monthly: self.monthly, keep_on_demand: self.on_demand }
    }
}

pub const KINDS: &[&str] = &["computer", "folders", "phone"];
// the most of anything a retention number may say
const MOST: u32 = 999;

impl Shared {
    pub fn parse(bytes: &[u8]) -> Shared {
        serde_json::from_slice(bytes).unwrap_or_default()
    }
    pub fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
    pub fn keep(&self, device: &str, kind: &str) -> Keep {
        self.devices.get(device).and_then(|d| d.keep.get(kind)).copied().unwrap_or_default()
    }
    pub fn is_pinned(&self, id: &str) -> bool {
        self.pinned.contains(id)
    }
}

// A change the page asks for, checked here: the window says what, never
// where on the disk (folders are added through the system's dialog, in
// the app)
#[derive(Deserialize, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Change {
    pub schedule: Option<Schedule>,
    pub keep: Option<(String, Keep)>,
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
    if let Some((kind, k)) = &change.keep {
        if !KINDS.contains(&kind.as_str()) {
            return Err("not a kind of backup".into());
        }
        if [k.newest, k.weekly, k.monthly].iter().any(|n| *n > MOST) {
            return Err(format!("at most {MOST}"));
        }
        if !k.all && k.newest == 0 && k.weekly == 0 && k.monthly == 0 {
            return Err("keep at least the newest one".into());
        }
        d.keep.insert(kind.clone(), *k);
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
    fn retention_offered_at_first_is_newest_four_and_twelve_months() {
        let k = one().keep("a1", "computer");
        assert_eq!((k.all, k.newest, k.weekly, k.monthly, k.on_demand), (false, 4, 0, 12, true));
    }

    #[test]
    fn changes_are_checked() {
        let mut s = one();
        let bad = Change { schedule: Some(Schedule { hour: 24, ..Schedule::default() }), ..Change::default() };
        assert!(apply(&mut s, "a1", &bad).is_err());
        let none = Change { keep: Some(("computer".into(), Keep { all: false, newest: 0, weekly: 0, monthly: 0, on_demand: true })), ..Change::default() };
        assert!(apply(&mut s, "a1", &none).is_err());
        let odd = Change { keep: Some(("disk".into(), Keep::default())), ..Change::default() };
        assert!(apply(&mut s, "a1", &odd).is_err());
        assert!(apply(&mut s, "zz", &Change::default()).is_err());
        let ok = Change { schedule: Some(Schedule { on: true, freq: Freq::Daily, day: 0, hour: 3, tz_minutes: -300 }), ..Change::default() };
        apply(&mut s, "a1", &ok).unwrap();
        assert!(s.devices["a1"].schedule.on);
        let back = Shared::parse(&s.bytes());
        assert_eq!(back, s);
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

    #[test]
    fn unknown_or_broken_settings_read_as_none() {
        assert_eq!(Shared::parse(b"not json"), Shared::default());
        let s = Shared::parse(br#"{"devices":{"x":{"name":"P","future":1}}}"#);
        assert_eq!(s.devices["x"].name, "P");
    }
}

// ---- the shared file: read, changed, written over the version that was read ----
//
// Only "there is no such file" is an empty start. A box that did not answer,
// one that refused, a file that does not parse: nothing is written, and the
// page says the settings could not be read. A write goes only over the
// version that was read: another device's change in between is not lost, the
// write is refused and the change made again on what is there now.

/// The file's two ends, as the storage client gives them (and a test fake)
pub trait SettingsFile {
    type Ver: Copy;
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
    type Ver = commonty_storage::VersionId;
    fn read(&self) -> std::result::Result<(Vec<u8>, Self::Ver), commonty_storage::Error> {
        self.get_versioned(PATH)
    }
    fn write_over(&mut self, data: &[u8], base: Option<Self::Ver>) -> std::result::Result<(), commonty_storage::Error> {
        self.put_over(PATH, data, base, &[]).map(|_| ())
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
        s.pinned.insert("laptop/5".into());
        s.devices.insert("a1".into(), DeviceInfo { name: "Laptop".into(), ..DeviceInfo::default() });
        s
    }

    #[test]
    fn a_box_that_does_not_answer_writes_nothing() {
        for fail in [(|| E::BoxesAway { asked: 3 }) as fn() -> E, || E::NotEnoughPieces { have: 1, need: 2 }, || E::OnItsWay("x".into())] {
            let mut f = Fake::with(&mine());
            f.read_fails = Some(fail);
            let r = update(&mut f, |s| {
                s.pinned.insert("x".into());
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
        // and the lenient reader that emptied it is not what the app reads with
        assert_eq!(Shared::parse(b"{ not json"), Shared::default());
        assert!(Shared::parse_strict(b"{ not json").is_err());
    }

    #[test]
    fn no_such_file_is_the_one_empty_start() {
        let mut f = Fake { file: None, read_fails: None, rival: None, wrote: vec![] };
        let (s, v) = load(&f).unwrap();
        assert_eq!((s, v), (Shared::default(), None));
        let s = update(&mut f, |s| {
            s.pinned.insert("p".into());
            Ok(())
        })
        .unwrap();
        assert!(s.pinned.contains("p"));
        assert_eq!(f.wrote.len(), 1);
    }

    #[test]
    fn a_change_is_made_on_what_was_read_and_kept() {
        let mut f = Fake::with(&mine());
        let s = update(&mut f, |s| {
            s.seen.insert("laptop/6".into());
            Ok(())
        })
        .unwrap();
        assert!(s.pinned.contains("laptop/5") && s.seen.contains("laptop/6"), "what was there stays");
    }

    #[test]
    fn two_devices_at_once_never_overwrite_each_other() {
        let mut f = Fake::with(&mine());
        let mut theirs = mine();
        theirs.pinned.insert("phone/9".into());
        f.rival = Some(theirs.bytes());
        // this device read version 1; the other wrote version 2 before this write
        let r = update(&mut f, |s| {
            s.seen.insert("laptop/6".into());
            Ok(())
        });
        assert!(r.unwrap_err().contains("another device"));
        assert!(f.wrote.is_empty(), "the other device's file is untouched");
        // the change made again on what is there now keeps both
        let s = update(&mut f, |s| {
            s.seen.insert("laptop/6".into());
            Ok(())
        })
        .unwrap();
        assert!(s.pinned.contains("phone/9") && s.seen.contains("laptop/6"));
    }
}
