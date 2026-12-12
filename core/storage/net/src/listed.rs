//! The fleet's storing boxes as the storage Worker last signed them
//! (arbiter::boxes_signed): boxes are data, so a box's settings name no
//! peers, and this list is how its repair reaches the others and how its
//! piece server knows them as boxes. Replaced whole on each refresh: a box
//! the Worker no longer lists is no peer from then on.
use crate::arbiter::FleetBox;
use crate::wire::Key;
use std::sync::RwLock;

#[derive(Default)]
pub struct Listed {
    boxes: RwLock<Vec<FleetBox>>,
}

impl Listed {
    pub fn new(boxes: Vec<FleetBox>) -> Listed {
        Listed { boxes: RwLock::new(boxes) }
    }

    pub fn replace(&self, boxes: Vec<FleetBox>) {
        *self.boxes.write().unwrap_or_else(|e| e.into_inner()) = boxes;
    }

    pub fn boxes(&self) -> Vec<FleetBox> {
        self.boxes.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn has(&self, key: &Key) -> bool {
        self.boxes.read().unwrap_or_else(|e| e.into_inner()).iter().any(|b| &b.key == key)
    }
}
