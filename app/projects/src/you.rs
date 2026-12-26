//! The person's own file (`commonty_projects::notify::PersonalFile`) on
//! core's saves: one name for the account, `projects/you`. Written on two
//! devices at once it is two texts, joined at the next read
use commonty_app_device::saves::Saves;
use commonty_projects::notify::{Personal, PersonalFile};

pub const YOU: &str = "projects/you";

pub struct You {
    saves: Saves,
    // the file as the app's memory has it, and its mark: what its next change
    // is made from
    read: Result<Option<Vec<u8>>, String>,
    mark: Option<String>,
}

fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let (mut a, b) = (Personal::from_bytes(a).ok()?, Personal::from_bytes(b).ok()?);
    match base.and_then(|x| Personal::from_bytes(x).ok()) {
        Some(base) => a.merge_from(&base, &b),
        None => a.merge(&b),
    }
    Some(a.to_bytes())
}

impl You {
    /// The file as it is now. May wait for the boxes, so never with the
    /// app's memory in hand; `load` then answers with what was read
    pub fn read(saves: Saves) -> You {
        match saves.read_marked(YOU, join) {
            Ok(Some((bytes, mark))) => You { saves, read: Ok(Some(bytes)), mark },
            Ok(None) => You { saves, read: Ok(None), mark: None },
            Err(e) => You { saves, read: Err(e), mark: None },
        }
    }
}

impl PersonalFile for You {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        self.read.clone()
    }

    fn save(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.mark = match self.read.clone()? {
            // what other devices' changes made of it is not in the memory
            // before it reads again: then the mark is not that text's either
            Some(was) => Some(self.saves.change(YOU, join, self.mark.as_deref(), &was, &bytes)?).filter(|(_, now)| *now == bytes).map(|(mark, _)| mark),
            None => {
                self.saves.update_here(YOU, join, &mut |now| match now {
                    Some(now) => join(None, now, &bytes).map(Some).ok_or_else(|| "it does not read, so it is left as it is".to_string()),
                    None => Ok(Some(bytes.clone())),
                })?;
                None
            }
        };
        self.read = Ok(Some(bytes));
        Ok(())
    }
}
