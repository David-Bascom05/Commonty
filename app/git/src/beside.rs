//! Git's storage on this device (docs/design/git.md, Pages): what pages and
//! CI read comes from the device's read copy, beside whatever has the client
//! (`Beside`); a change has the client from its first file to its last, so
//! two never mix, and leaves the sync it asks for to the sync loop (`Held`).
//! Here, not in the device: the device knows no app (docs/design/layers.md)
use commonty_app_device::{device::Device, net::promptly};
use commonty_git::storage::Storage;
use commonty_storage::{
    boxes::PieceStore,
    catalog::BoxRec,
    client::{Client, Listed},
    keys::{DeviceKey, Key, Signers},
};
use std::{io::Read, path::Path, sync::Arc};

struct Beside<'a> {
    device: &'a Device,
    view: Arc<Client>,
    // the view is of a whole sync that ended as a part of this work
    whole: bool,
}

impl Beside<'_> {
    // what little a read leaves to write waits its turn, on the reader's thread
    fn write<T>(&mut self, f: impl FnOnce(&mut Client) -> Result<T, commonty_storage::Error>) -> Result<T, String> {
        let done = self.device.with_client_mut_bg(|c| f(c).map_err(|e| e.to_string()))?;
        self.renew();
        Ok(done)
    }
}

impl Storage for Beside<'_> {
    fn owner(&self) -> Key { self.view.owner() }
    fn signers(&self) -> Signers { self.view.signers_and_left() }
    fn signers_ever(&self) -> Option<Signers> { self.view.signers_ever() }
    fn device_key(&self) -> Arc<dyn DeviceKey> { self.view.device_key() }
    fn dir(&self) -> &Path { self.view.dir() }
    fn boxes(&self) -> &[BoxRec] { &self.view.cat.boxes }
    fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> { self.view.store(place) }
    fn removed(&self, place: u64) -> bool { self.view.drained.contains_key(&place) }
    fn list(&self) -> Vec<Listed> { self.view.list() }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.view.get(name).map_err(|e| e.to_string()) }
    fn get_many(&self, names: &[String]) -> Vec<Result<Vec<u8>, String>> { Storage::get_many(self.view.as_ref(), names) }
    fn get_in_order(&self, name: &str, each: &mut dyn FnMut(Vec<u8>)) -> Result<(), String> { Storage::get_in_order(self.view.as_ref(), name, each) }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> { self.write(|c| c.put(name, data).map(|_| ())) }
    fn delete(&mut self, name: &str) -> Result<(), String> { self.write(|c| c.delete(name)) }
    fn sync(&mut self) -> Result<(), String> {
        self.device.sync_behind();
        Ok(())
    }
    fn put_reader(&mut self, name: &str, reader: &mut dyn Read) -> Result<(), String> {
        self.write(|c| c.put_reader(name, reader).map(|_| ()))
    }
    fn reader(&self, name: &str) -> Result<Box<dyn Read + '_>, String> { Storage::reader(self.view.as_ref(), name) }
    fn current(&self) -> bool { self.whole }
    fn renews(&self) -> bool { true }
    fn renew(&mut self) {
        if let Ok(v) = self.device.read_copy() {
            self.view = v;
        }
    }
    fn on_boxes(&self, prefix: &str) -> bool { self.view.on_boxes(prefix) }
}

struct Held<'a> {
    device: &'a Device,
    c: &'a mut Client,
    whole: bool,
}

impl Storage for Held<'_> {
    fn owner(&self) -> Key { self.c.owner() }
    fn signers(&self) -> Signers { self.c.signers_and_left() }
    fn signers_ever(&self) -> Option<Signers> { self.c.signers_ever() }
    fn device_key(&self) -> Arc<dyn DeviceKey> { self.c.device_key() }
    fn dir(&self) -> &Path { self.c.dir() }
    fn boxes(&self) -> &[BoxRec] { &self.c.cat.boxes }
    fn store(&self, place: u64) -> Option<&Arc<dyn PieceStore>> { self.c.store(place) }
    fn removed(&self, place: u64) -> bool { self.c.drained.contains_key(&place) }
    fn list(&self) -> Vec<Listed> { self.c.list() }
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { Storage::get(self.c, name) }
    fn get_many(&self, names: &[String]) -> Vec<Result<Vec<u8>, String>> { Storage::get_many(&*self.c, names) }
    fn get_in_order(&self, name: &str, each: &mut dyn FnMut(Vec<u8>)) -> Result<(), String> { Storage::get_in_order(&*self.c, name, each) }
    fn put(&mut self, name: &str, data: &[u8]) -> Result<(), String> { Storage::put(self.c, name, data) }
    fn delete(&mut self, name: &str) -> Result<(), String> { Storage::delete(self.c, name) }
    // kept on the device already; the sync loop's next look sends it
    fn sync(&mut self) -> Result<(), String> {
        self.device.sync_soon();
        Ok(())
    }
    fn put_reader(&mut self, name: &str, reader: &mut dyn Read) -> Result<(), String> { Storage::put_reader(self.c, name, reader) }
    fn reader(&self, name: &str) -> Result<Box<dyn Read + '_>, String> { Storage::reader(&*self.c, name) }
    fn current(&self) -> bool { self.whole }
    fn on_boxes(&self, prefix: &str) -> bool { self.c.on_boxes(prefix) }
}

/// Git's storage on the device, as Git reads and changes it
pub trait GitStorage {
    fn git_beside<T>(&self, f: impl FnOnce(&mut dyn Storage) -> Result<T, String>) -> Result<T, String>;
    fn git_now<T>(&self, f: impl FnOnce(&mut dyn Storage) -> Result<T, String>) -> Result<T, String>;
    fn git_ahead(&self, repo: &str, records: bool);
    /// Whether a job may go to another's box, by what every box holds now; an
    /// error, and nothing sent, while one was not heard
    fn may_send(&self, local: &commonty_git::app::Local, repo: &str, commit: &str, fork: Option<u64>) -> Result<bool, String> {
        self.git_now(|c| commonty_git::dispatch::sendable_from(c, local, repo, commit, fork))
    }
    fn git_change<T>(&self, f: impl Fn(&mut dyn Storage) -> Result<T, String>) -> Result<T, String>;
    fn git_held<T>(&self, whole: bool, f: impl FnOnce(&mut dyn Storage) -> Result<T, String>) -> Result<T, String>;
    fn git_behind<T>(&self, f: impl Fn(&mut dyn Storage) -> Result<T, String>) -> Option<Result<T, String>>;
    fn git_away<T>(&self, whole: bool, f: impl FnOnce(&mut dyn Storage) -> Result<T, String>) -> Option<Result<T, String>>;
}

impl GitStorage for Device {
    /// `f` reads Git's storage beside whatever has the client
    fn git_beside<T>(&self, f: impl FnOnce(&mut dyn Storage) -> Result<T, String>) -> Result<T, String> {
        let view = self.read_copy()?;
        promptly(|| f(&mut Beside { device: self, view, whole: false }))
    }

    /// The same on what the boxes hold now, for what goes to others: after a
    /// sync, the client held by nobody meanwhile. An error when a box was not
    /// heard: nothing is said of what it may hold
    fn git_now<T>(&self, f: impl FnOnce(&mut dyn Storage) -> Result<T, String>) -> Result<T, String> {
        if !self.sync_whole()? {
            return Err("not every box was heard just now".into());
        }
        f(&mut Beside { device: self, view: self.read_copy()?, whole: true })
    }

    /// Before a change of `repo` takes the client: what it asks the users
    /// service first. `records`: it writes a record of the repository, else
    /// it asks only where it writes in the clear
    fn git_ahead(&self, repo: &str, records: bool) {
        let Ok(public) = self.git_beside(|c| Ok(commonty_git::repo::locate(c, repo).1)) else { return };
        let Ok(owner) = self.with_client(|c| Ok(c.owner())) else { return };
        if records || public {
            commonty_git::order::ask_ahead(&owner, &commonty_git::order::repo_hash(&owner, repo));
        }
    }

    /// `f` changes Git's storage, on what the device has. Refused for want
    /// of what the boxes hold, it is made again after a sync, the client held
    /// by nobody meanwhile
    #[track_caller]
    fn git_change<T>(&self, f: impl Fn(&mut dyn Storage) -> Result<T, String>) -> Result<T, String> {
        match self.git_held(false, &f) {
            Err(e) if commonty_git::repo::wants_newer(&e) => {
                let whole = self.sync_whole()?;
                if whole {
                    // every box answered just now
                    commonty_app_device::net::heard_all();
                }
                self.git_held(whole, &f)
            }
            done => done,
        }
    }

    /// One turn with the client. `whole`: a whole sync ended as a part of
    /// this very work (`sync_whole`)
    #[track_caller]
    fn git_held<T>(&self, whole: bool, f: impl FnOnce(&mut dyn Storage) -> Result<T, String>) -> Result<T, String> {
        promptly(|| self.with_client_mut(|c| f(&mut Held { device: self, c, whole })))
    }

    /// `git_change` for work behind the window: it gives way to a change as
    /// a sync does, and is gone on with at the next look. None when a sync
    /// has the client, or locked
    #[track_caller]
    fn git_behind<T>(&self, f: impl Fn(&mut dyn Storage) -> Result<T, String>) -> Option<Result<T, String>> {
        match self.git_away(false, &f)? {
            Err(e) if commonty_git::repo::wants_newer(&e) => self.git_away(self.sync_whole().ok()?, &f),
            done => Some(done),
        }
    }

    /// One turn of it, `whole` as for `git_held`
    #[track_caller]
    fn git_away<T>(&self, whole: bool, f: impl FnOnce(&mut dyn Storage) -> Result<T, String>) -> Option<Result<T, String>> {
        self.with_client_away(|c| f(&mut Held { device: self, c, whole }))
    }
}
