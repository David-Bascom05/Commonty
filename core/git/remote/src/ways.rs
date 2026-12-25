// Who may take part in a public repository (docs/design/git-public.md): the
// owner's setting way by way, read here for the app and the site, and the
// app's own refusal before it writes. A box refuses the same where records
// reach it (commonty-git-box, talk.rs), and every fold leaves them out.

use crate::app::Local;
use crate::collabapp::{self, Held};
use crate::storage::Storage;
use commonty_git_core::collab::{Body, Field, Fold, Rung, Way, ANYONE, MEMBERS, OFF, PEOPLE, WAYS};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const NAMES: [&str; WAYS] = ["openIssues", "commentIssues", "openPulls", "commentPulls", "react"];
const LEVELS: [&str; 4] = ["off", "people", "members", "anyone"];

/// each way's level, as the pages read it
pub fn takes(f: &Fold) -> Value {
    Value::Object(NAMES.iter().zip(f.takes()).map(|(n, l)| (n.to_string(), json!(LEVELS[l as usize]))).collect())
}

/// whether this member may use a way, said in words when not
pub fn may(h: &Held, me: &crate::record::Key, way: Way) -> Result<(), String> {
    if !h.public {
        return Ok(());
    }
    let what = match way {
        Way::OpenIssue => "new issues",
        Way::SpeakIssue => "comments on issues",
        Way::OpenPull => "new pull requests",
        Way::SpeakPull => "comments and reviews on pull requests",
        Way::React => "reactions",
    };
    match h.fold.takes()[way as usize] {
        OFF => Err(format!("this repository takes no {what}")),
        PEOPLE if h.acc.rung(me) < Rung::Comment => Err(format!("this repository takes {what} only from its own people")),
        _ => Ok(()),
    }
}

/// The setting, read, or changed for the ways named. Older apps and boxes
/// know one rule for all ways: it is made to refuse as long as any way does,
/// first when closing and last when opening, so they are never looser
pub fn set(c: &mut dyn Storage, local: &Local, repo: &str, change: Option<BTreeMap<String, String>>) -> Result<Value, String> {
    let mut read = collabapp::held(c, local, &local.username.clone(), repo, change.is_some())?;
    if let (Some(h), Some(change)) = (&mut read, change) {
        if !h.public {
            return Err("this is for public repositories: a private one is written to by its people".into());
        }
        let mut level = h.fold.takes();
        for (name, to) in &change {
            let way = NAMES.iter().position(|n| n == name).ok_or_else(|| format!("{name} is not a way to take part"))?;
            level[way] = match to.as_str() {
                "off" => OFF,
                "people" => PEOPLE,
                "members" => MEMBERS,
                "anyone" => return Err("nobody without an account can write yet".into()),
                _ => return Err(format!("{to} is not who may take part")),
            };
        }
        debug_assert!(level.iter().all(|l| *l < ANYONE));
        let me = c.owner();
        let ways = h.fold.say(level, crate::repo::now());
        let ways = (level != h.fold.takes()).then(|| collabapp::set(h, 0, Field::Ways, vec![], ways.encode(), &me)).transpose()?;
        let posting = u8::from(level.iter().any(|l| *l < MEMBERS));
        let old = (posting != h.fold.posting).then(|| collabapp::set(h, 0, Field::Posting, vec![], vec![posting, 0], &me)).transpose()?;
        let order: [Option<Body>; 2] = if posting != 0 { [old, ways] } else { [ways, old] };
        for b in order.into_iter().flatten() {
            // each in a batch of its own: an app from before drops one whole
            collabapp::write(c, h, repo, &[b])?;
        }
        read = collabapp::held(c, local, &local.username.clone(), repo, false)?;
    }
    Ok(read.map_or(Value::Null, |h| takes(&h.fold)))
}
