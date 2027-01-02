//! The engine's process as what looks at pictures, or reads the words that
//! look for them (commonty-looks): one file of the model, and then the
//! process is shut in, as a picture's bytes may be anyone's. What breaks the
//! reader ends this process, and the app skips that picture.
use super::{send, Answer, Ask, Turn, LOADING, LOOKING};
use crate::models;
use commonty_looks::model::{Pictures, Words};
use commonty_looks::vectors::Small;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;

/// The largest file of a picture it is given: a picture of the grid or the screen, never an original
pub const MOST_PICTURE: usize = 32 << 20;
/// More processors make one picture hardly faster, and the rest stay the person's
const THREADS: usize = 4;

/// One of the model's two files, checked against its hash by whoever asks
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LooksFile {
    pub path: PathBuf,
    /// it reads words; else it looks at pictures
    pub words: bool,
    /// behind the window: whatever else the computer does goes first
    pub behind: bool,
}

/// What this process is
#[derive(Default)]
pub(super) enum Looking {
    #[default]
    Nothing,
    Pictures(Pictures),
    Words(Box<Words>),
}

impl Looking {
    pub fn open(&mut self, file: &LooksFile) -> Answer {
        let threads = (models::cores() as usize).clamp(1, THREADS);
        // before its threads are there, which take it over
        #[cfg(target_os = "linux")]
        if file.behind {
            let _ = rustix::process::nice(19);
        }
        let opened = if file.words { Words::open(&file.path, threads).map(|w| Looking::Words(Box::new(w))) } else { Pictures::open(&file.path, false, threads).map(Looking::Pictures) };
        match opened {
            Ok(l) => *self = l,
            Err(e) => return Answer::Failed(e),
        }
        #[cfg(target_os = "linux")]
        if let Err(e) = crate::shut::shut() {
            return Answer::Failed(format!("the model's process could not be shut in: {e}"));
        }
        Answer::Looking
    }

    pub fn picture(&mut self, bytes: &[u8]) -> Answer {
        answer(match self {
            Looking::Pictures(p) => p.vector(bytes),
            _ => Err("no model is loaded".into()),
        })
    }

    pub fn words(&mut self, line: &str) -> Answer {
        answer(match self {
            Looking::Words(w) => w.vector(line),
            _ => Err("no model is loaded".into()),
        })
    }
}

fn answer(v: Result<Small, String>) -> Answer {
    v.map_or_else(Answer::Blind, |v| Answer::Numbers(v.by, v.of))
}

/// Why there are no numbers
#[derive(Debug, PartialEq)]
pub enum Not {
    /// this picture is none, or cannot be read: the process goes on
    This(String),
    /// the process ended, or was ended
    Gone(String),
}

impl Turn<'_> {
    /// The model's file, ready. Its process opens nothing after it, so another file is another process
    pub fn looks(&self, file: &LooksFile) -> Result<(), String> {
        let other = self.with(|l| Ok(l.looks.as_ref().is_some_and(|f| f != file) || l.model.is_some() || l.faces.is_some() || l.reader.is_some()))?;
        if other {
            // (an error ends it)
            let _ = self.with(|_| Err::<(), _>(String::new()));
        }
        self.with(|l| {
            if l.looks.is_some() {
                return Ok(());
            }
            send(&mut l.stdin, &Ask::Looks(file.clone())).map_err(|e| e.to_string())?;
            match l.wait(LOADING)? {
                Answer::Looking => {
                    l.looks = Some(file.clone());
                    Ok(())
                }
                _ => Err("not an answer".into()),
            }
        })
    }

    /// What a picture shows, by its file. Never starts a process: one ended since `looks` (a lock) is given no picture
    pub fn picture(&self, file: &[u8]) -> Result<Small, Not> {
        if file.len() > MOST_PICTURE {
            return Err(Not::This("the picture is too large".into()));
        }
        self.numbers(&Ask::Picture(file.len()), file)
    }

    /// What a line of words looks for; as `picture`
    pub fn words(&self, line: &str) -> Result<Small, Not> {
        self.numbers(&Ask::Words(line.into()), &[])
    }

    fn numbers(&self, ask: &Ask, bytes: &[u8]) -> Result<Small, Not> {
        let said = self.with(|l| {
            if l.looks.is_none() {
                return Err("no model is loaded".into());
            }
            send(&mut l.stdin, ask).and_then(|()| l.stdin.write_all(bytes)).and_then(|()| l.stdin.flush()).map_err(|e| e.to_string())?;
            match l.wait(LOOKING)? {
                Answer::Numbers(by, of) => Ok(Ok(Small { by, of })),
                Answer::Blind(e) => Ok(Err(e)),
                _ => Err("not an answer".into()),
            }
        });
        match said {
            Ok(r) => r.map_err(Not::This),
            Err(e) => Err(Not::Gone(e)),
        }
    }
}
