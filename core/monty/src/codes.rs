//! Opaque codes (`p12`, `a7`, `i3`, `r4`) for places, actions, routines and
//! items, shuffled for every message, so a title that says "p3" means nothing
//! (monty.md, Threats 2). The table lives in Rust; the model never sees names
//! as choices.

use crate::types::{ItemRef, Registry};
use std::collections::HashMap;

/// xorshift64*: deterministic, no dependency; the shuffle needs no secrecy
/// beyond "not predictable by text in a title", and the seed is drawn per
/// message by the caller from the OS.
#[derive(Clone, Debug)]
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, self.below(i + 1));
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CodeTable {
    /// code -> id
    pub places: HashMap<String, String>,
    pub actions: HashMap<String, String>,
    pub routines: HashMap<String, String>,
    pub items: HashMap<String, ItemRef>,
    /// the lists in code order, for the prompt: (code, index into registry list)
    pub place_order: Vec<(String, usize)>,
    pub action_order: Vec<(String, usize)>,
    pub routine_order: Vec<(String, usize)>,
    pub item_order: Vec<(String, usize)>,
}

fn assign(prefix: &str, n: usize, rng: &mut Rng) -> Vec<(String, usize)> {
    let mut idx: Vec<usize> = (0..n).collect();
    rng.shuffle(&mut idx);
    idx.into_iter().enumerate().map(|(k, i)| (format!("{prefix}{}", k + 1), i)).collect()
}

impl CodeTable {
    pub fn build(reg: &Registry, shortlist: &[ItemRef], seed: u64) -> CodeTable {
        let mut rng = Rng::new(seed);
        let mut t = CodeTable {
            place_order: assign("p", reg.places.len(), &mut rng),
            action_order: assign("a", reg.actions.len(), &mut rng),
            routine_order: assign("r", reg.routines.len(), &mut rng),
            item_order: assign("i", shortlist.len(), &mut rng),
            ..Default::default()
        };
        for (c, i) in &t.place_order {
            t.places.insert(c.clone(), reg.places[*i].id.clone());
        }
        for (c, i) in &t.action_order {
            t.actions.insert(c.clone(), reg.actions[*i].id.clone());
        }
        for (c, i) in &t.routine_order {
            t.routines.insert(c.clone(), reg.routines[*i].id.clone());
        }
        for (c, i) in &t.item_order {
            t.items.insert(c.clone(), shortlist[*i].clone());
        }
        t
    }
}
