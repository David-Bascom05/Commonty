//! agent.md's request names, which are the only things an action may map to
//! ("What a program may ask"): Monty gets no second, private way to change
//! anything. Each name has the lowest effect class an action over it may
//! claim, so a delete cannot be published as a read.

use crate::manifest::Effect;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestSet {
    floors: BTreeMap<String, Effect>,
}

impl RequestSet {
    /// agent.md's list as it stands. `asks every time` there is `Risky` here.
    pub fn agent() -> RequestSet {
        use Effect::*;
        let list: &[(&str, Effect)] = &[
            ("git.repos", Read),
            ("git.list", Read),
            ("git.fetch", Read),
            ("git.lfsDownload", Read),
            ("git.push", Risky),
            ("git.lfsUpload", Change),
            ("git.public", Risky),
            ("git.private", Change),
            ("git.describe", Change),
            ("git.delete", Risky),
            ("files.list", Read),
            ("files.get", Read),
            ("files.put", Change),
            ("files.delete", Risky),
            ("mail.list", Read),
            ("mail.read", Read),
            ("mail.send", Risky),
            ("photos.list", Read),
            ("photos.get", Read),
            ("photos.text", Read),
            ("photos.import", Change),
            ("photos.export", Read),
            ("photos.albums", Read),
            ("fonts.list", Read),
            ("photos.memories", Read),
            ("photos.video", Change),
            ("photos.collages", Read),
            ("photos.collage", Change),
            ("photos.stickers", Read),
            ("photos.albumAdd", Change),
            ("photos.albumRemove", Change),
            ("photos.trash", Risky),
            ("photos.edit", Change),
            ("photos.restore", Change),
            ("photos.favourite", Change),
            ("photos.archive", Change),
            ("photos.hide", Risky),
            ("photos.select", Read),
            ("photos.looks", Change),
            ("photos.faces", Read),
            ("photos.cutout", Change),
            ("photos.similar", Read),
            ("photos.compare", Read),
            ("photos.propose", Change),
            ("translate.text", Read),
            ("computers.list", Read),
            ("computers.reach", Read),
            ("computers.connect", Change),
            ("computers.key", Read),
            ("computers.sign", Change),
        ];
        RequestSet {
            floors: list.iter().map(|(n, e)| (n.to_string(), *e)).collect(),
        }
    }

    /// A request a service adds to agent.md's list in its own pull request
    /// (the three places agent.md names). Used by the fixtures for the
    /// requests the design page's examples need that are not there yet.
    pub fn with(mut self, name: &str, floor: Effect) -> RequestSet {
        self.floors.insert(name.to_string(), floor);
        self
    }

    pub fn floor(&self, name: &str) -> Option<Effect> {
        self.floors.get(name).copied()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.floors.keys().map(|s| s.as_str())
    }
}
