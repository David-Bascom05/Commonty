//! What a TV reads (docs/design/tv.md, On the TV): its list, the items the
//! list names, and its films, from the person's boxes, with what its letter
//! gave it and nothing else. What a box lets it have is `tv.rs`.
//!
//! A box is believed in nothing: the list and its items open only as sealed
//! under the shelf's key, a film's chunks under their own.
use crate::film::Film;
use crate::tv::REMOVED;
use crate::tv_give::Stores;
use crate::wire::Key;
use commonty_storage::boxes::PieceStore;
use commonty_storage::shared::{self, RefReader};
use commonty_storage::shelf::{ShelfKey, LIST, MOST};
use commonty_storage::stripe::hex;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// How long the other boxes are waited for once one has given its list: they
/// may hold a newer one, and one that is off answers nothing for much longer.
const OTHERS: Duration = Duration::from_secs(1);

/// What the boxes say of a TV's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// The newest there is, never older than one seen before.
    List { number: u64, list: Vec<u8> },
    /// Boxes answer and none has a list for it now: nothing was given yet, or
    /// they cannot check it. What the TV has stays as it is.
    Nothing,
    /// The person removed this TV.
    Removed,
}

/// The person's boxes, as one TV reaches them.
pub struct Watching {
    owner: Key,
    dir: String,
    note: String,
    key: ShelfKey,
    boxes: Vec<Arc<dyn PieceStore>>,
    stores: Stores,
    /// the box that last gave an item: asked first
    first: AtomicUsize,
}

impl Watching {
    /// `owner`: the space the shelf is in; `tv`: this TV's own key; `stores`:
    /// the boxes by their place, each in that space.
    pub fn new(owner: Key, tv: &Key, key: ShelfKey, stores: Stores) -> Watching {
        Watching { owner, dir: format!("tv/{}/shelf/", hex(tv)), note: format!("tv/{}/note", hex(tv)), key, boxes: stores.values().cloned().collect(), stores, first: AtomicUsize::new(0) }
    }

    /// The list now. `seen`: the highest number this TV has met. An error: no
    /// box answers.
    pub fn list(&self, seen: u64) -> Result<News, String> {
        let (tx, rx) = mpsc::channel();
        let name = format!("{}{LIST}", self.dir);
        for store in &self.boxes {
            let (tx, store, name) = (tx.clone(), store.clone(), name.clone());
            // left to end by itself where nobody waits for it any more
            std::thread::spawn(move || tx.send(read(store.as_ref(), &name)));
        }
        drop(tx);
        let (mut best, mut removed, mut answered) = (None::<(u64, Vec<u8>)>, false, false);
        let mut said = "this TV knows no box".to_string();
        let mut until = None::<Instant>;
        loop {
            let got = match until {
                None => rx.recv().ok(),
                Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())).ok(),
            };
            match got {
                None => break,
                Some(Ok(bytes)) => {
                    answered = true;
                    if let Ok(l) = self.key.open_list(&bytes, seen) {
                        until.get_or_insert_with(|| Instant::now() + OTHERS);
                        if best.as_ref().is_none_or(|b| b.0 < l.0) {
                            best = Some(l);
                        }
                    }
                }
                Some(Err(e)) => match e.kind() {
                    io::ErrorKind::PermissionDenied if e.to_string() == REMOVED => {
                        (answered, removed) = (true, true);
                        until.get_or_insert_with(|| Instant::now() + OTHERS);
                    }
                    io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound => answered = true,
                    _ => said = e.to_string(),
                },
            }
        }
        match best {
            // a box that still serves it asked the Worker itself: another that
            // says it is removed is not believed alone
            Some((number, list)) => Ok(News::List { number, list }),
            None if removed => Ok(News::Removed),
            None if answered => Ok(News::Nothing),
            None => Err(said),
        }
    }

    /// An item of the list, as sealed: to keep as it is, and to open with
    /// `open`. A box that lacks it or holds another in its place is passed by.
    pub fn item(&self, name: &str) -> Result<Vec<u8>, String> {
        let full = format!("{}{name}", self.dir);
        let start = self.first.load(Relaxed);
        let mut said = "this TV knows no box".to_string();
        for i in (0..self.boxes.len()).map(|i| (start + i) % self.boxes.len()) {
            match read(self.boxes[i].as_ref(), &full) {
                Ok(bytes) => match self.open(name, &bytes) {
                    Ok(_) => {
                        self.first.store(i, Relaxed);
                        return Ok(bytes);
                    }
                    Err(e) => said = e,
                },
                Err(e) => said = e.to_string(),
            }
        }
        Err(said)
    }

    /// The one thing a TV writes: its note (`ShelfKey::seal_note`), over the
    /// one before, on every box that answers. Ok: at least one has it.
    pub fn leave(&self, sealed: &[u8]) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        let sealed = Arc::new(sealed.to_vec());
        for store in &self.boxes {
            let (tx, store, name, sealed) = (tx.clone(), store.clone(), self.note.clone(), sealed.clone());
            std::thread::spawn(move || tx.send(store.put(&name, &sealed).map_err(|e| e.to_string())));
        }
        drop(tx);
        let (mut left, mut said) = (false, "this TV knows no box".to_string());
        // each is waited for: two notes on their way at once could change places
        for r in rx {
            match r {
                Ok(()) => left = true,
                Err(e) => said = e,
            }
        }
        if left { Ok(()) } else { Err(said) }
    }

    pub fn open(&self, name: &str, sealed: &[u8]) -> Result<Vec<u8>, String> {
        self.key.open_item(name, sealed).map_err(|e| e.to_string())
    }

    /// A video, by its keys (an item, opened), to read by range. It is held in
    /// memory a few chunks at a time and never saved.
    pub fn film(&self, keys: &[u8]) -> Result<Film, String> {
        let file = shared::decode(keys).map_err(|e| e.to_string())?;
        if file.signers.owner != self.owner {
            return Err("another owner's film".into());
        }
        shared::length(&file).map_err(|e| e.to_string())?;
        let lens = file.chunks.iter().map(|c| c.len).collect();
        let reader = RefReader::new(self.owner, self.stores.clone());
        Ok(Film::new(lens, Arc::new(move |i| reader.chunk_keyed(&file, i).map_err(|e| e.to_string()))))
    }
}

fn read(store: &dyn PieceStore, name: &str) -> io::Result<Vec<u8>> {
    let bytes = store.get(name)?;
    if bytes.len() > MOST {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "too large for a TV's shelf"));
    }
    Ok(bytes)
}
