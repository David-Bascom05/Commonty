//! The difference between the tree the system was last told and a new one
//! (files-drive.md, From other devices to the folder): only what changed is
//! sent, in batches, folders made before what goes in them and emptied
//! before they go.
use crate::tree::{from_nodes, Id, Node, Tree};

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Create(Node),
    Update(Node),
    Delete(Id),
}

impl Change {
    pub fn id(&self) -> &Id {
        match self {
            Change::Create(n) | Change::Update(n) => &n.id,
            Change::Delete(id) => id,
        }
    }
}

/// What to tell the system to turn `old` into `new`: deletions deepest
/// first (a folder goes once emptied, and a name is free before another
/// takes it), then changes, then creations shallowest first. A node's
/// folder is part of its id, so a change never moves it
pub fn diff(old: &Tree, new: &Tree) -> Vec<Change> {
    let mut creates = Vec::new();
    let mut updates = Vec::new();
    let mut deletes = Vec::new();
    for n in new.nodes() {
        match old.get(&n.id) {
            None => creates.push((new.depth(&n.id), n.clone())),
            Some(o) if o != n => updates.push(n.clone()),
            Some(_) => {}
        }
    }
    for o in old.nodes() {
        if new.get(&o.id).is_none() {
            deletes.push((old.depth(&o.id), o.id.clone()));
        }
    }
    creates.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    updates.sort_by(|a, b| new.depth(&a.id).cmp(&new.depth(&b.id)).then(a.id.cmp(&b.id)));
    deletes.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    deletes
        .into_iter()
        .map(|(_, id)| Change::Delete(id))
        .chain(updates.into_iter().map(Change::Update))
        .chain(creates.into_iter().map(|(_, n)| Change::Create(n)))
        .collect()
}

/// The changes in batches of at most `n` (Windows makes a thousand
/// placeholders a call)
pub fn batches(changes: &[Change], n: usize) -> impl Iterator<Item = &[Change]> {
    changes.chunks(n.max(1))
}

/// `changes` applied to `tree`, as the system holds it after them
pub fn apply(tree: &Tree, changes: &[Change]) -> Tree {
    let sys = tree.system();
    let mut nodes = tree.clone().into_nodes();
    for c in changes {
        match c {
            Change::Create(n) | Change::Update(n) => {
                nodes.insert(n.id.clone(), n.clone());
            }
            Change::Delete(id) => {
                nodes.remove(id);
            }
        }
    }
    from_nodes(nodes, sys)
}
