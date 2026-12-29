//! A family space's Files: the one copy the members share, under the real
//! drive's space store (core/drive/src/space.rs, its save targets, moves and
//! deletions).
use crate::content::Content;
use crate::remote::{Fate, Files, Trouble};
use commonty_drive::space::{SharedFiles, Spaces, NO_FILE};
use commonty_drive::store::StoreError;
use commonty_drive::VersionId;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::Read;

pub const RECORD: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
pub const THING: &str = "files";

#[derive(Clone, Debug, Default)]
pub struct SpaceFiles {
    /// each file and when it was saved
    pub files: BTreeMap<String, (Content, u64)>,
    /// every change in order: the device that made it, the name, and what
    /// was there before and after
    pub log: Vec<Change>,
    /// the name each change was at
    pub names: Vec<String>,
    saved: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Change {
    pub device: usize,
    pub was: Option<Content>,
    pub now: Option<Content>,
}


/// What one device's calls on the space go through
pub struct Call<'a> {
    pub space: RefCell<&'a mut SpaceFiles>,
    pub own: RefCell<&'a mut dyn Files>,
    pub trouble: &'a Cell<Trouble>,
    pub lost: RefCell<&'a mut u64>,
    pub device: usize,
    pub now: u64,
}

impl SpaceFiles {
    fn log(&mut self, device: usize, name: &str, was: Option<Content>, now: Option<Content>) {
        self.log.push(Change { device, was, now });
        self.names.push(name.into());
    }
}

struct Open<'b, 'a>(&'b Call<'a>);

impl SharedFiles for Open<'_, '_> {
    fn head(&self, name: &str) -> Result<Option<([u8; 32], u64)>, String> {
        Ok(self.0.space.borrow().files.get(name).map(|(c, t)| (c.bytes_hash(), *t)))
    }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> {
        self.0.space.borrow().files.get(name).map(|(c, _)| c.token()).ok_or_else(|| NO_FILE.into())
    }
    fn put(&mut self, name: &str, from: &mut dyn Read, time: u64) -> Result<(), String> {
        let mut b = Vec::new();
        from.read_to_end(&mut b).map_err(|e| e.to_string())?;
        let c = Content::of_token(&b).ok_or("not a token")?;
        let mut s = self.0.space.borrow_mut();
        // the simulated clock stands still between steps; a real one does not
        // between one save and the next
        s.saved = time.max(s.saved + 1);
        let t = s.saved;
        let was = s.files.insert(name.into(), (c, t)).map(|x| x.0);
        s.log(self.0.device, name, was, Some(c));
        Ok(())
    }
    fn remove(&mut self, name: &str) -> Result<(), String> {
        let mut s = self.0.space.borrow_mut();
        let (c, _) = s.files.remove(name).ok_or(NO_FILE)?;
        s.log(self.0.device, name, Some(c), None);
        Ok(())
    }
    fn commit(&mut self) -> Result<(), String> {
        Ok(())
    }
}

impl Spaces for Call<'_> {
    fn open(&self, _record: &str, _thing: &str, _writing: bool, run: &mut dyn FnMut(&mut dyn SharedFiles) -> Result<(), String>) -> Result<(), String> {
        let fate = Trouble::call(self.trouble);
        if fate == Fate::Refused {
            return Err("offline".into());
        }
        let before = (fate == Fate::Dropped).then(|| self.space.borrow().clone());
        let r = run(&mut Open(self));
        Trouble::over(self.trouble);
        if let Some(before) = before {
            **self.space.borrow_mut() = before;
            return Err("it never arrived".into());
        }
        if fate == Fate::Lost {
            **self.lost.borrow_mut() += 1;
            return Err("the answer was lost".into());
        }
        r
    }
    fn new_thing(&self, _: &str, _: &str) -> Result<String, String> {
        Ok(THING.into())
    }
    fn own_get(&self, path: &str, base: Option<VersionId>) -> Result<Vec<u8>, StoreError> {
        let own = self.own.borrow();
        let here = own.read(path);
        // the version meant, under the name it is listed by now
        let meant = match base {
            Some(b) => own.listing().files.iter().any(|f| f.version == Some(b)).then(|| own.content(b)).flatten(),
            None => here,
        };
        meant.map(Content::token).ok_or_else(|| if here.is_some() { StoreError::Changed(path.into()) } else { StoreError::Missing(path.into()) })
    }
    fn own_put(&self, path: &str, bytes: &[u8], over: Option<VersionId>) -> Result<VersionId, String> {
        use commonty_drive::store::{Spot, StageId};
        let c = Content::of_token(bytes).ok_or("not a token")?;
        let staged = BTreeMap::from([(StageId(0), c)]);
        let mut out = Err("not made".to_string());
        self.own.borrow_mut().with_store(&staged, &mut |s| out = s.put_on(&Spot::own(path), StageId(0), over).map_err(|e| e.to_string()));
        out
    }
    fn own_delete(&self, path: &str, base: Option<VersionId>) -> Result<bool, String> {
        use commonty_drive::store::Spot;
        let mut out = Err("not made".to_string());
        self.own.borrow_mut().with_store(&BTreeMap::new(), &mut |s| {
            out = match s.delete(&Spot::own(path), base) {
                Ok(()) => Ok(true),
                Err(StoreError::Changed(_)) => Ok(false),
                Err(e) => Err(e.to_string()),
            }
        });
        out
    }
    fn now(&self) -> u64 {
        self.now
    }
}
