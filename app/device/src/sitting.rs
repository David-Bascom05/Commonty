//! What an app does and holds within one sitting, from an unlock to a lock
//! (docs/design/layers.md). An app starts work of its own only by
//! `Device::behind`, and keeps what it holds of a sitting in a `Held`
//! (.github/layers.py refuses other threads): then nothing begun before a
//! lock puts anything back after it, and nobody has to remember to ask
use crate::device::Device;
pub use commonty_held::Held;

/// The sitting a piece of work belongs to
#[derive(Clone)]
pub struct Sitting {
    device: Device,
    number: u64,
}

impl Sitting {
    pub fn device(&self) -> &Device {
        &self.device
    }

    /// Whether it still is the sitting: work asks before each step
    pub fn now(&self) -> bool {
        self.stands().is_some()
    }

    /// Its number while it stands: what `Held` asks for
    pub fn stands(&self) -> Option<u64> {
        self.device.sitting().filter(|n| *n == self.number)
    }
}

impl Device {
    /// The sitting now; None while locked
    pub fn this_sitting(&self) -> Option<Sitting> {
        Some(Sitting { number: self.sitting()?, device: self.clone() })
    }

    /// Work of the service `name` behind the window, on a thread of its own,
    /// for this sitting: not begun while locked. If the sitting ended while
    /// it ran, the service forgets once more after it. Whether it began
    pub fn behind(&self, name: &'static str, f: impl FnOnce(&Sitting) + Send + 'static) -> bool {
        match self.this_sitting() {
            Some(s) => crate::hooks::behind(name, s, f),
            None => false,
        }
    }
}
