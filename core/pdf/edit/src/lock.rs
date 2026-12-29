//! A PDF locked with a password, and one it was opened with taken away: a file written anew, as an update cannot
//! be of another kind than what it follows. AES with 256 bits (ISO 32000-2, 7.6.4), which programs of the last
//! fifteen years open. Whoever has the password may do everything: the rights a PDF can deny are for a program
//! to keep, not something the file enforces, so none is offered.
use crate::append::{may_read, OF_ITS_SECTION};
use crate::arrange::{whole_tree, Placed};
use crate::rewrite::{file, plan, Lock, Plan};
use crate::Refused;
use commonty_pdf::crypt::Sealer;
use commonty_pdf::{Cancel, Dict, Document, Name, Object, Stream, StreamData};
use std::collections::HashSet;

/// What `lock` wants of the system's random numbers
pub use commonty_pdf::crypt::SEAL_RANDOM;

/// The longest password the format has, in bytes
pub const MOST_PASSWORD: usize = 127;

/// `doc` as a file that opens with `password` alone, read back with it
pub fn lock(doc: &Document, password: &str, random: &[u8; SEAL_RANDOM], cancel: &Cancel) -> Result<Document, Refused> {
    if password.is_empty() || password.len() > MOST_PASSWORD {
        return Err(Refused::TooMuch);
    }
    let mut plan = whole(doc, cancel)?;
    // before 2.0 this cipher is Adobe's extension of 1.7
    if doc.header().major < 2 {
        let key = |s: &str| Name::new(s);
        let root = plan.trailer.get(&key("Root")).and_then(Object::as_ref).ok_or(Refused::Damaged("no document catalog"))?;
        if let Some((_, Object::Dict(d))) = plan.objects.get_mut(root.num as usize - 1) {
            let level = Dict::from([(key("BaseVersion"), Object::Name(key("1.7"))), (key("ExtensionLevel"), Object::Int(8))]);
            d.insert(key("Extensions"), Object::Dict(Dict::from([(key("ADBE"), Object::Dict(level))])));
            d.remove(&key("Version"));
        }
    }
    let sealer = Sealer::new(password, random).ok_or(Refused::TooMuch)?;
    let bytes = file(doc, &plan, Lock::New(&sealer), cancel)?;
    let shut = matches!(Document::open(bytes.clone(), doc.limits().clone(), cancel), Err(commonty_pdf::Error::Encrypted));
    if !shut {
        return Err(Refused::ReadBack("its lock"));
    }
    same(&plan, doc, Document::open_with(bytes, password, doc.limits().clone(), cancel)?, cancel)
}

/// `doc`, opened with its password, as a file that wants none, read back
pub fn unlock(doc: &Document, cancel: &Cancel) -> Result<Document, Refused> {
    if !doc.trailer().contains_key(&Name::new("Encrypt")) {
        return Err(Refused::Unchanged);
    }
    let plan = whole(doc, cancel)?;
    let bytes = file(doc, &plan, Lock::None, cancel)?;
    same(&plan, doc, Document::open(bytes, doc.limits().clone(), cancel)?, cancel)
}

// all the file still uses, its streams as they are without a lock
pub fn whole(doc: &Document, cancel: &Cancel) -> Result<Plan, Refused> {
    may_read(doc)?;
    let (root, pages) = whole_tree(doc, cancel)?;
    let all: Vec<Placed> = (0..pages.len()).map(|page| Placed { page, quarters: 0 }).collect();
    let mut plan = plan(doc, root, &pages, &all, HashSet::new(), cancel)?;
    if doc.trailer().contains_key(&Name::new("Encrypt")) {
        for (was, o) in &mut plan.objects {
            cancel.check()?;
            let Object::Stream(s) = o else { continue };
            let held = doc.get(commonty_pdf::ObjId::new(*was, 0))?;
            let data = doc.stream_opened(&held).ok_or(Refused::Damaged("a stream was not read whole"))?.into_owned();
            s.dict.insert(Name::new("Length"), Object::Int(data.len() as i64));
            *s = Stream { dict: std::mem::take(&mut s.dict), data: StreamData::Owned(data) };
        }
    }
    Ok(plan)
}

// `new` has every object the plan has
pub fn same(plan: &Plan, doc: &Document, new: Document, cancel: &Cancel) -> Result<Document, Refused> {
    let wrong = Refused::ReadBack("an object is not as it should be");
    may_read(&new).map_err(|_| Refused::ReadBack("its cross-reference data"))?;
    let plain = |d: &Dict| -> Dict { d.iter().filter(|(k, _)| **k != *"Length").map(|(k, v)| (k.clone(), v.clone())).collect() };
    for (i, (_, o)) in plan.objects.iter().enumerate() {
        cancel.check()?;
        let got = new.get(commonty_pdf::ObjId::new(i as u32 + 1, 0)).map_err(|_| wrong.clone())?;
        let is = match (&*got, o) {
            (Object::Stream(a), Object::Stream(b)) => {
                let data = match &b.data { StreamData::Owned(d) => Some(std::borrow::Cow::Borrowed(&d[..])), StreamData::InFile(_) => doc.stream_opened(o) };
                plain(&a.dict) == plain(&b.dict) && data.is_some() && new.stream_opened(&got) == data
            }
            (a, b) => a == b,
        };
        if !is {
            return Err(wrong);
        }
    }
    let there: Dict = new.trailer().iter().filter(|(k, _)| !OF_ITS_SECTION.iter().any(|s| **k == **s) && **k != *"Encrypt" && **k != *"ID").map(|(k, v)| (k.clone(), v.clone())).collect();
    let want: Dict = plan.trailer.iter().filter(|(k, _)| **k != *"ID").map(|(k, v)| (k.clone(), v.clone())).collect();
    if there != want || whole_tree(&new, cancel).map_err(|_| Refused::ReadBack("its pages"))?.1.len() != plan.pages.len() {
        return Err(Refused::ReadBack("its pages"));
    }
    Ok(new)
}
