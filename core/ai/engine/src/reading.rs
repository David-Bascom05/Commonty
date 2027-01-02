//! The reader of text in pictures (commonty-ai-reading) with its two networks run by this engine
use crate::{net, onnx};
use commonty_ai_reading::letters::Letters;
use commonty_ai_reading::reader::{self, Given, Reader};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

// any size does to begin with: each picture, and each line, has its own
const FIRST: [usize; 4] = [1, 3, 32, 32];
const LINE: [usize; 4] = [1, 3, 48, 320];

struct Net(net::Net);

impl reader::Net for Net {
    fn run(&mut self, height: usize, width: usize, input: &[f32]) -> Result<Option<Given>, String> {
        self.0.shape([1, 3, height, width])?;
        let Some(out) = self.0.run(input)? else { return Ok(None) };
        let (_, shape, data) = out.into_iter().next().ok_or("the model says nothing")?;
        Ok(Some(Given { shape, data }))
    }
}

/// The model's files as they were read: what finds lines, what reads one, and the characters that one knows
pub struct Files<'a> {
    pub finds: &'a [u8],
    pub reads: &'a [u8],
    pub letters: &'a [u8],
}

/// Ready to read, with `threads` at once. `stop`, set, ends what is being read
pub fn open(files: &Files, threads: u32, stop: &Arc<AtomicBool>) -> Result<Reader, String> {
    crate::processor()?;
    let letters = Letters::read(std::str::from_utf8(files.letters).map_err(|_| "the model's characters can't be read")?)?;
    let net = |file, shape, threads| Ok::<_, String>(Box::new(Net(net::Net::open(file, shape, threads, stop.clone())?)) as Box<dyn reader::Net>);
    let finds = net(onnx::read(files.finds)?, FIRST, threads)?;
    // lines are short work: each thread reads one of its own
    let file = onnx::read(files.reads)?;
    let reads = (0..threads.max(1)).map(|_| net(file.clone(), LINE, 1)).collect::<Result<_, _>>()?;
    Ok(Reader { finds, reads, letters })
}
