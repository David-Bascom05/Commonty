//! The person's signature (docs/design/email.md, Signature), in a synced file
//! of its own: the window puts it into a new mail as ordinary text.
use crate::records;
use commonty_app_core::commands::{MailSignature, SignatureCopy};
use commonty_app_device::device::Device;
use commonty_storage::merged::Mergeable;
use serde::{Deserialize, Serialize};

pub const SIGNATURE: &str = commonty_app_device::reads::MAIL_SIGNATURE;

const LONGEST: usize = 2000;
/// the texts another device wrote at the same time, the latest of them
const COPIES: usize = 10;

/// A text, and when it was written, in seconds
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Text {
    at: u64,
    text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Signature {
    now: Text,
    /// what two devices wrote at once and did not become the signature, the
    /// latest first: kept until the person takes or deletes it
    #[serde(default)]
    copies: Vec<Text>,
}

impl Signature {
    fn tidy(mut self) -> Signature {
        self.copies.retain(|c| !c.text.is_empty() && c.text != self.now.text);
        self.copies.sort_by(|a, b| b.cmp(a));
        let mut seen = std::collections::BTreeSet::new();
        self.copies.retain(|c| seen.insert(c.text.clone()));
        self.copies.truncate(COPIES);
        self
    }
}

impl Mergeable for Signature {
    fn decode(b: &[u8]) -> Option<Signature> {
        serde_json::from_slice(b).ok()
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
    // what one side changed is taken; of two changes the later, and the other
    // is a copy. A copy stays unless one side let it go
    fn merge(base: Option<&Signature>, a: &Signature, b: &Signature) -> Signature {
        let none = Signature::default();
        let base = base.unwrap_or(&none);
        let mut copies: Vec<Text> = [(a, b), (b, a)].into_iter().flat_map(|(x, y)| x.copies.iter().filter(|c| y.copies.contains(c) || !base.copies.contains(c))).cloned().collect();
        let now = if a.now == base.now {
            &b.now
        } else if b.now == base.now {
            &a.now
        } else {
            copies.push(std::cmp::min(&a.now, &b.now).clone());
            std::cmp::max(&a.now, &b.now)
        };
        Signature { now: now.clone(), copies }.tidy()
    }
}

pub(crate) fn shown(d: &Device) -> MailSignature {
    let s = records::here::<Signature>(d, SIGNATURE);
    MailSignature { text: s.now.text.clone(), copies: s.copies.iter().map(|c| SignatureCopy { at: c.at, text: c.text.clone() }).collect() }
}

/// The signature from now on; a copy that becomes it changes places with it
pub(crate) fn save(d: &Device, text: &str) -> Result<(), String> {
    let text = text.trim_end().replace("\r\n", "\n");
    if text.chars().count() > LONGEST {
        return Err(format!("a signature is at most {LONGEST} characters"));
    }
    if text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err("a signature is plain text".into());
    }
    change(d, |s, read| {
        // (not read, there may be another that this one replaces)
        if read && s.now.text == text {
            return Ok(());
        }
        let was = std::mem::replace(&mut s.now, Text { at: records::now(), text });
        if s.copies.iter().any(|c| c.text == s.now.text) {
            s.copies.push(was);
        }
        Ok(())
    })
}

/// A copy the person has no use for
pub(crate) fn drop_copy(d: &Device, text: &str) -> Result<(), String> {
    change(d, |s, read| {
        if !read {
            return Err(records::UNREAD.into());
        }
        s.copies.retain(|c| c.text != text);
        Ok(())
    })
}

fn change(d: &Device, f: impl FnOnce(&mut Signature, bool) -> Result<(), String>) -> Result<(), String> {
    records::update_seen(d, SIGNATURE, |was: Option<&Signature>, read| {
        let mut now = was.cloned().unwrap_or_default();
        f(&mut now, read)?;
        let now = now.tidy();
        Ok((Some(&now) != was).then_some(now))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(at: u64, text: &str) -> Text {
        Text { at, text: text.into() }
    }

    fn of(now: Text, copies: &[Text]) -> Signature {
        Signature { now, copies: copies.to_vec() }
    }

    fn both_ways(base: Option<&Signature>, a: &Signature, b: &Signature) -> Signature {
        let one = Signature::merge(base, a, b);
        assert_eq!(one, Signature::merge(base, b, a));
        one
    }

    #[test]
    fn of_two_written_at_once_the_later_stands_and_the_other_is_kept() {
        let (ann, a) = (text(5, "Ann"), text(6, "A."));
        assert_eq!(both_ways(None, &of(ann.clone(), &[]), &of(a.clone(), &[])), of(a.clone(), std::slice::from_ref(&ann)));
        let base = of(ann.clone(), &[]);
        // one side alone
        assert_eq!(both_ways(Some(&base), &base, &of(a.clone(), &[])), of(a.clone(), &[]));
        // cleared later than it was changed: the words are a copy
        assert_eq!(both_ways(Some(&base), &of(text(9, ""), &[]), &of(a.clone(), &[])), of(text(9, ""), std::slice::from_ref(&a)));
        // the same words on both: no copy
        assert_eq!(both_ways(Some(&base), &of(a.clone(), &[]), &of(text(7, "A."), &[])), of(text(7, "A."), &[]));
        // a copy let go on one side is gone, one new on the other stays
        let base = of(a.clone(), std::slice::from_ref(&ann));
        let new = text(8, "Ann B.");
        assert_eq!(both_ways(Some(&base), &of(a.clone(), &[]), &of(a.clone(), &[new.clone(), ann])), of(a, &[new]));
    }
}
