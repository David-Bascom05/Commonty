//! The two processes: what looks at pictures, behind the window, and what
//! reads the words of a search.
use crate::{files, of, store, Blind, Here};
use commonty_ai_device::worker::{this_program, LooksFile, NotLooked, Turn, Worker};
use commonty_ai_runtime::list::ModelFile;
use commonty_app_device::sitting::Sitting;
use commonty_looks::vectors::Small;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) struct Processes {
    pictures: Worker,
    /// how many apps look: the last one ends the process
    eyes: AtomicUsize,
    words: Worker,
    /// the words' file, checked against its hash once a sitting: it is read whole for that
    file: Mutex<Option<PathBuf>>,
}

impl Default for Processes {
    fn default() -> Processes {
        Processes { pictures: Worker::new(this_program()), eyes: AtomicUsize::new(0), words: Worker::new(this_program()), file: Mutex::default() }
    }
}

impl Processes {
    pub fn end(&self) {
        self.pictures.end();
        self.words.end();
        *of(&self.file) = None;
    }
}

fn checked(s: &Sitting, f: &ModelFile) -> Result<PathBuf, String> {
    store(s.device())?.checked(f).map_err(|e| e.to_string())
}

fn turn<'a>(s: &Sitting, h: &'a Here) -> Result<Turn<'a>, String> {
    // the turn first: a lock after it ends it, whatever it is doing
    let turn = h.processes.words.turn();
    if !s.now() {
        return Err("locked".into());
    }
    let path = {
        let mut kept = of(&h.processes.file);
        match &*kept {
            Some(p) => p.clone(),
            None => kept.insert(checked(s, &files().words)?).clone(),
        }
    };
    turn.looks(&LooksFile { path, words: true, behind: false })?;
    Ok(turn)
}

pub(crate) fn open(s: &Sitting, h: &Here) -> Result<(), String> {
    turn(s, h).map(drop)
}

pub(crate) fn read(s: &Sitting, h: &Here, line: &str) -> Result<Option<Small>, String> {
    match turn(s, h)?.words(line) {
        Ok(v) => Ok(Some(v)),
        // (a line that says nothing looks for nothing)
        Err(NotLooked::This(_)) => Ok(None),
        Err(NotLooked::Gone(e)) => Err(e),
    }
}

/// What looks at pictures
pub struct Eyes {
    here: Arc<Here>,
    sitting: Sitting,
    file: LooksFile,
}

pub(crate) fn eyes(s: &Sitting, here: Arc<Here>) -> Result<Option<Eyes>, String> {
    let file = LooksFile { path: checked(s, &files().pictures)?, words: false, behind: true };
    here.processes.eyes.fetch_add(1, Ordering::SeqCst);
    let e = Eyes { here, sitting: s.clone(), file };
    e.ready()?;
    Ok(Some(e))
}

impl Eyes {
    fn ready(&self) -> Result<Turn<'_>, String> {
        let turn = self.here.processes.pictures.turn();
        if !self.sitting.now() {
            return Err("locked".into());
        }
        turn.looks(&self.file)?;
        Ok(turn)
    }

    /// What one picture's file (JPEG, PNG, WebP, GIF) shows
    pub fn look(&self, file: &[u8]) -> Result<Small, Blind> {
        let turn = self.ready().map_err(Blind::Gone)?;
        turn.picture(file).map_err(|e| match e {
            NotLooked::This(e) => Blind::This(e),
            // the process ended on this picture, and nobody asked it to: it is the picture
            NotLooked::Gone(e) if self.sitting.now() && !turn.ended() => Blind::This(e),
            NotLooked::Gone(e) => Blind::Gone(e),
        })
    }
}

impl Drop for Eyes {
    fn drop(&mut self) {
        if self.here.processes.eyes.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.here.processes.pictures.end();
        }
    }
}
