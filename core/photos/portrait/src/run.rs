//! The one way from here to what runs a model: the app's shared runner for
//! small networks (core/ai/engine, docs/design/photos-people.md).
use commonty_ai_engine::{net::Net, tflite};
use std::sync::{Arc, Mutex, PoisonError};

pub struct Model { net: Mutex<Net>, input: [usize; 4] }

/// A model from its file's bytes: refused if it is no model that can be used.
pub fn open(file: &[u8]) -> Result<Model, String> {
    let graph = tflite::read(file)?;
    let sides = graph.inputs.first().map(|(_, s)| s.iter().map(|d| d.unwrap_or(0)).collect::<Vec<_>>()).unwrap_or_default();
    let input = <[usize; 4]>::try_from(sides).map_err(|_| "not a model that looks at a picture")?;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8) as u32;
    Ok(Model { net: Mutex::new(Net::open(graph, input, threads, Arc::default())?), input })
}

impl Model {
    /// Each output's numbers, in the file's order, for one picture's.
    pub fn run(&self, x: &[f32]) -> Result<Vec<Vec<f32>>, String> {
        let out = self.net.lock().unwrap_or_else(PoisonError::into_inner).run(x)?.ok_or("stopped")?;
        Ok(out.into_iter().map(|(_, _, v)| v).collect())
    }
    /// The input's sides: one picture, its height, its width, its channels.
    pub fn input(&self) -> &[usize] { &self.input }
}
