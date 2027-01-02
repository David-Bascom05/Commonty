//! Mail in the one search (docs/design/search.md): what Mail's own search
//! finds (asked.rs), from the texts on this device alone, the newest first.
//! Never spam nor the Trash.
use crate::mail::listed;
use commonty_app_core::commands::MailFilter;
use commonty_app_device::find::{Ask, Chip, Finder, Found, Hit, How};
use serde_json::json;
use std::collections::BTreeMap;

/// senders offered as chips
const SENDERS: usize = 3;
pub(crate) const FILE: &str = "With a file";

pub(crate) struct Finds;

impl Finder for Finds {
    fn ready(&self, device: &commonty_app_device::device::Device) {
        commonty_app_looks::ready(device);
    }

    fn find(&self, ask: &Ask) -> Result<Found, String> {
        // mail is the person's own. Mail's signs (from:ann) work here as there
        if !ask.space.is_empty() || ask.ended() {
            return Ok(Found::default());
        }
        let quoted = |sign: &str, v: &str| format!("{sign}\"{}\"", v.replace('"', " "));
        let mut text = ask.words.clone();
        for c in &ask.chips {
            text += " ";
            text += &match (c.kind.as_str(), c.value.as_str()) {
                ("from", who) => quoted("from:", who),
                ("with", FILE) => "has:attachment".into(),
                // another app's chip: nothing of Mail's is of it
                _ => return Ok(Found::default()),
            };
        }
        let (list, _) = listed(ask.device(), &MailFilter { text: Some(text), limit: Some(ask.most + 1), ..MailFilter::default() }, Some(ask.until()))?;
        if ask.ended() {
            return Ok(Found::default());
        }
        let more = list.entries.len() > ask.most || list.next.is_some();
        let shown = || list.entries.iter().take(ask.most);
        let who = |e: &commonty_app_core::commands::MailEntry| if e.from.is_empty() { e.from_address.clone() } else { e.from.clone() };
        // of what is shown: how many there are in all is not known, so no number
        let mut from: BTreeMap<String, usize> = BTreeMap::new();
        shown().filter(|e| !e.sent).for_each(|e| *from.entry(who(e)).or_default() += 1);
        let mut from: Vec<_> = from.into_iter().filter(|(w, n)| !w.is_empty() && *n < shown().count()).collect();
        from.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut chips: Vec<Chip> = from.into_iter().take(SENDERS).map(|(value, _)| Chip { kind: "from".into(), value, n: None }).collect();
        if (1..shown().count()).contains(&shown().filter(|e| e.attachments > 0).count()) {
            chips.push(Chip { kind: "with".into(), value: FILE.into(), n: None });
        }
        chips.retain(|c| ask.of(&c.kind).all(|v| v != c.value));
        // a message with a picture that looks like the words, under those that say them
        let like = if more || ask.words.is_empty() { Vec::new() } else { crate::pictured::like(ask, &shown().map(|e| e.id.as_str()).collect())? };
        let more = more || shown().count() + like.len() > ask.most;
        let hits = shown().map(|e| Hit {
            id: e.id.clone(),
            title: if e.subject.is_empty() { "(no subject)".into() } else { e.subject.clone() },
            under: if e.sent { format!("To {}", e.to) } else { who(e) },
            at: Some(e.received as i64),
            how: if ask.words.is_empty() { How::Named } else { How::Said },
            line: None,
            picture: None,
            open: ("mail".into(), json!({ "open": e.id, "query": ask.words })),
        }).chain(like).take(ask.most).collect();
        Ok(Found { hits, more, chips, ..Found::default() })
    }
}
