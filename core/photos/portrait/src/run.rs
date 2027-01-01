//! The one way from here to what runs a model. Today that is the reader in
//! net.rs; it becomes the shared runner of core/ai/engine, and only this file
//! changes then.
use crate::net::Net;

pub struct Model(Net);

/// A model from its file's bytes: refused if it is no model that can be used.
pub fn open(file: &[u8]) -> Result<Model, String> { Net::read(file).map(Model) }

impl Model {
    /// Each output's numbers, in the file's order, for one picture's.
    pub fn run(&self, x: &[f32]) -> Result<Vec<Vec<f32>>, String> { self.0.run(x) }
    /// The input's sides: one picture, its height, its width, its channels.
    pub fn input(&self) -> &[usize] { self.0.input() }
}
