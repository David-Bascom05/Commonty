//! A device with nothing to look with yet.
use crate::{Blind, Here};
use commonty_app_device::sitting::Sitting;
use commonty_looks::vectors::Small;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct Processes;
impl Processes {
    pub fn end(&self) {}
}

/// None are ever made
pub enum Eyes {}

impl Eyes {
    pub fn look(&self, _: &[u8]) -> Result<Small, Blind> {
        match *self {}
    }
}

pub(crate) fn open(_: &Sitting, _: &Here) -> Result<(), String> {
    Ok(())
}
pub(crate) fn read(_: &Sitting, _: &Here, _: &str) -> Result<Option<Small>, String> {
    Ok(None)
}
pub(crate) fn eyes(_: &Sitting, _: Arc<Here>) -> Result<Option<Eyes>, String> {
    Ok(None)
}
