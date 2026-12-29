//! A commit's order across the two stores, and what of the staged changes a
//! quit leaves (files-drive.md, Nothing lost, nothing replaced unseen). The
//! platform layers run a batch and keep saves on the disk through this.
use crate::quit::{self, Log};
use crate::stage::{litter, Batch, Op, Stage};
use crate::store::{DriveStore, Root, Spot, StageId, StoreError};
use crate::VersionId;

/// Whether a call touches nothing but the person's own files
pub fn own_only(op: &Op) -> bool {
    op.roots().iter().all(|r| **r == Root::Own)
}

/// First the own files' calls, with the storage client lent. In the batch's
/// order: no further than the first call that touches a space. Each is in
/// `log` before it is made
pub fn run_own(batch: &mut Batch, own: &mut dyn DriveStore, log: &dyn Log) {
    quit::run(batch, own, log, &own_only);
}

/// Then those that touch a space, through the spaces' store: a space away
/// or refusing stops only the calls that touch it. The two in turn while
/// the batch has `more`: each turn goes on where the other stopped
pub fn run_spaces(batch: &mut Batch, spaces: &mut dyn DriveStore, log: &dyn Log) {
    quit::run(batch, spaces, log, &|op| !own_only(op));
}

/// A save that outlives a quit: sealed on the disk with its place and the
/// version it goes on, and landed there at the next start
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub at: Spot,
    pub stage: StageId,
    pub base: Option<VersionId>,
    /// the moved file's version these bytes were made on: they go on it where
    /// its move was made (`quit::after`), and are a file beside it where not
    pub moved: Option<VersionId>,
    /// the version this save may have made before the quit
    pub made: Option<VersionId>,
}

/// The new bytes of every closed file, in the own files and in spaces. All
/// else staged is forgotten by a quit: a rename or a deletion not made
/// leaves the file where it was
pub fn kept(stage: &Stage) -> Vec<Kept> {
    let whole = stage.closed_files().into_iter().filter(|(at, _, _)| !litter(at.name(), false));
    whole.map(|(at, id, base)| Kept { moved: stage.moved_on(&at).filter(|_| base.is_none()), at, stage: id, base, made: None }).collect()
}

/// A kept save landed at the next start through its root's store. Until it
/// is there it stays on the disk: true only then
pub fn land(k: &Kept, store: &mut dyn DriveStore) -> Result<bool, StoreError> {
    let r = match k.made {
        Some(made) => store.put_again(&k.at, k.stage, k.base, made),
        None => store.put_on(&k.at, k.stage, k.base),
    };
    match r {
        Ok(_) => Ok(true),
        Err(StoreError::Later(_)) => Ok(false),
        Err(e) => Err(e),
    }
}
