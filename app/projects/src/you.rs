//! The person's own file (`commonty_projects::notify::PersonalFile`) on
//! core's saves: one name for the account, `projects/you`. Written on two
//! devices at once it is two texts, read as one and saved as one
use commonty_app_device::saves::{Saves, Stamp};
use commonty_projects::notify::{Personal, PersonalFile};

pub const YOU: &str = "projects/you";

pub struct You {
    saves: Saves,
    read: Result<Option<Vec<u8>>, String>,
    stamp: Option<Stamp>,
    // texts beside the one read, let go once what is read is saved
    others: Vec<Stamp>,
}

impl You {
    /// The file as it is now. May wait for the boxes, so never with the
    /// app's memory in hand; `load` then answers with what was read
    pub fn read(saves: Saves) -> You {
        let mut you = You { saves, read: Ok(None), stamp: None, others: vec![] };
        you.read = you.texts();
        you
    }

    fn texts(&mut self) -> Result<Option<Vec<u8>>, String> {
        let Some(first) = self.saves.read(YOU)? else { return Ok(None) };
        self.stamp = Some(first.stamp);
        if first.others.is_empty() {
            return Ok(Some(first.bytes));
        }
        let mut all = Personal::from_bytes(&first.bytes)?;
        for o in &first.others {
            all.merge(&Personal::from_bytes(&self.saves.read_other(YOU, o.stamp)?)?);
        }
        // saved on this device's own text while that waits for storage: on
        // another's newer one the save would be refused
        let mut stamps: Vec<Stamp> = std::iter::once(first.stamp).chain(first.others.iter().map(|o| o.stamp)).collect();
        let on = stamps.iter().position(Stamp::waits).unwrap_or(0);
        self.stamp = Some(stamps.remove(on));
        self.others = stamps;
        Ok(Some(all.to_bytes()))
    }
}

impl PersonalFile for You {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        self.read.clone()
    }

    fn save(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.stamp = Some(self.saves.save_now(YOU, &bytes, self.stamp).map_err(|e| e.to_string())?);
        for o in self.others.drain(..) {
            // one that stays is only read and merged once more
            if let Err(e) = self.saves.remove(YOU, o) {
                eprintln!("projects: an older copy of your file stays: {e}");
            }
        }
        Ok(())
    }
}
