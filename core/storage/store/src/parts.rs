//! What an upload has entered so far (storage.md, Taking in a large file). No
//! version names these chunks until the file is whole, so when it never is,
//! nothing would take them away but a cleanup of everything. A note on this
//! device's disk says which chunks an upload entered itself, and those alone
//! are let go of: at once when it is given up, after a day (`PIN_FOR`) when it
//! failed or was cut off by a lock and never tried again.
//!
//! The note holds chunk names, which say nothing without the account's key.
//! It frees nothing by itself: that is `Client::clean`, with its marks and
//! its wait for every device, over bundles made up of noted chunks alone.
use super::*;

const NOTES: &str = "parts";
const GIVEN_UP: &str = "given-up";

// under way in this program: never let go of, however long it takes
static UNDER_WAY: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// One upload's note, by a name of its own
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parts(String);

impl Parts {
    pub fn new() -> Result<Parts, Error> {
        Ok(Parts(hex(&crypto::random_bytes::<16>()?)))
    }

    pub(super) fn under_way(&self) -> UnderWay {
        UNDER_WAY.lock().unwrap_or_else(|e| e.into_inner()).insert(self.0.clone());
        UnderWay(self.0.clone())
    }
}

pub(super) struct UnderWay(String);

impl Drop for UnderWay {
    fn drop(&mut self) {
        UNDER_WAY.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

pub(super) fn all_of(b: &BundleRec, chunks: &HashSet<Hash>) -> bool {
    !b.chunks.is_empty() && b.chunks.iter().all(|c| chunks.contains(&c.id))
}

// a note: when its last chunk was noted, then the chunks. A torn end is left out
fn read_note(path: &Path) -> Result<(u64, Vec<Hash>), Error> {
    let bytes = kept::read(path)?.unwrap_or_default();
    let Some((at, ids)) = bytes.split_first_chunk::<8>() else { return Ok((0, Vec::new())) };
    Ok((u64::from_le_bytes(*at), ids.chunks_exact(32).filter_map(|c| c.try_into().ok()).collect()))
}

impl Client {
    // `own` added to the upload's note, on the disk when this returns
    pub(super) fn note_parts(&self, parts: &Parts, own: &[Hash]) -> Result<(), Error> {
        if own.is_empty() {
            return Ok(());
        }
        let _turn = self.dir.writing()?;
        let dir = self.dir.join(NOTES);
        fs::create_dir_all(&dir)?;
        let mut f = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(dir.join(&parts.0))?;
        // past a torn end the next would not be read
        let whole = f.metadata()?.len().saturating_sub(8) / 32 * 32;
        f.write_all(&self.now().to_le_bytes())?;
        f.seek(SeekFrom::Start(8 + whole))?;
        f.write_all(&own.concat())?;
        Ok(f.sync_all()?)
    }

    // the file is whole: a version names its chunks. A note a crash leaves
    // frees nothing of them, as they are in use
    pub(super) fn forget_parts(&self, parts: &Parts) {
        let _ = fs::remove_file(self.dir.join(NOTES).join(&parts.0));
    }

    // Chunks of a file being taken in that cleanup has marked since, sealed
    // as they are into another bundle: as many as one step enters
    pub(super) fn enter_again(&mut self, gone: &[Hash], parts: &Parts) -> Result<(), Error> {
        let (mut again, mut bytes) = (Vec::new(), 0);
        for id in gone {
            if bytes >= STEP {
                break;
            }
            let (id, loc, sealed) = self.to_move(id, false).map_err(|_| Error::Refused(CLEANED_UP.into()))?;
            bytes += sealed.len();
            again.push(pipeline::Prepared { id, len: loc.plain as usize, sealed: Some(sealed), key: loc.key });
        }
        let ids: Vec<Hash> = again.iter().map(|p| p.id).collect();
        self.pin(&ids);
        self.note_parts(parts, &ids)?;
        self.write_chunks(again)?;
        self.settle()
    }

    /// An upload is given up: what it entered itself goes at the next
    /// `let_go`, unless something else uses it by then
    pub fn give_up(&mut self, parts: &Parts) -> Result<(), Error> {
        let _turn = self.dir.writing()?;
        let dir = self.dir.join(NOTES);
        match fs::rename(dir.join(&parts.0), dir.join(format!("{}.{GIVEN_UP}", parts.0))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    // the notes of uploads given up, or not gone on with for a day
    fn due(&self) -> Result<Vec<(PathBuf, HashSet<Hash>)>, Error> {
        let dir = match fs::read_dir(self.dir.join(NOTES)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            d => d?,
        };
        let under_way = UNDER_WAY.lock().unwrap_or_else(|e| e.into_inner());
        let mut due = Vec::new();
        for e in dir {
            let (path, name) = { let e = e?; (e.path(), e.file_name()) };
            let Some(name) = name.to_str() else { continue };
            let (of, given_up) = match name.split_once('.') {
                Some((of, GIVEN_UP)) => (of, true),
                Some(_) => continue,
                None => (name, false),
            };
            if under_way.contains(of) {
                continue;
            }
            let (at, ids) = read_note(&path)?;
            if given_up || at.saturating_add(PIN_FOR) <= self.now() {
                due.push((path, ids.into_iter().collect()));
            }
        }
        Ok(due)
    }

    /// Whether parts of an upload wait to be let go of. True too when their
    /// notes cannot be read: `let_go` then says why
    pub fn parts_due(&self) -> bool {
        self.due().map_or(true, |d| !d.is_empty())
    }

    /// The parts of uploads that never became a file, let go of by the rules
    /// of `gc`: first marked, and deleted once every device has seen the mark.
    /// Only bundles made up of such parts alone, none of them in use or
    /// pinned; at most `most` of them, as each takes a while. Parts beside
    /// others in a bundle, and those not sent yet, are left for a later turn
    /// or for cleanup. True: there is more to do at once
    pub fn let_go(&mut self, most: usize) -> Result<bool, Error> {
        let due = self.due()?;
        if due.is_empty() {
            return Ok(false);
        }
        let all: HashSet<Hash> = due.iter().flat_map(|(_, ids)| ids).copied().collect();
        let done = self.clean(Some((&all, most)))?;
        let live = self.live_chunks();
        let left: Vec<HashSet<Hash>> = self.cat.bundles.values()
            .filter(|b| all_of(b, &all) && matches!(self.fate_of(b, &live).0, BundleFate::Delete))
            .map(|b| b.chunks.iter().map(|c| c.id).collect()).collect();
        for (note, ids) in &due {
            if left.iter().all(|b| b.is_disjoint(ids)) {
                let _ = fs::remove_file(note);
            }
        }
        Ok(done.left > 0)
    }
}
