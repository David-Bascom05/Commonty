//! The reader of text in pictures (commonty-ai-reading) with its two networks run by this engine
use crate::any::Net;
use commonty_ai_reading::letters::Letters;
use commonty_ai_reading::reader::{self, Given, Reader};
use std::path::Path;
use std::sync::atomic::AtomicI32;
use std::sync::Arc;

impl reader::Net for Net {
    fn run(&mut self, height: usize, width: usize, input: &[f32]) -> Result<Option<Given>, String> {
        Ok(Net::run(self, [1, 3, height, width], input)?.map(|out| Given { shape: out.shape, data: out.data }))
    }
}

/// The model's files: what finds lines, what reads one, and the characters that one knows
pub struct Files<'a> {
    pub finds: &'a Path,
    pub reads: &'a Path,
    pub letters: &'a Path,
}

/// Ready to read, with `threads` at once. Any number but 0 in `hurry` ends what is being read
pub fn open(files: &Files, threads: usize, hurry: &Arc<AtomicI32>) -> Result<Reader, String> {
    crate::cpu_supported()?;
    let said = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let letters = Letters::read(&std::fs::read_to_string(files.letters).map_err(|e| said(files.letters, e))?)?;
    let finds = Box::new(Net::open(files.finds, threads, hurry.clone())?);
    let bytes = std::fs::read(files.reads).map_err(|e| said(files.reads, e))?;
    // lines are short work: each thread reads one of its own
    let reads = (0..threads.max(1)).map(|_| Net::of(&bytes, 1, hurry.clone()).map(|n| Box::new(n) as Box<dyn reader::Net>)).collect::<Result<_, _>>()?;
    Ok(Reader { finds, reads, letters })
}
