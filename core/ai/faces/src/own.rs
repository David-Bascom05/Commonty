//! A person's own file: a network in the ONNX form that turns a face put
//! straight (112 by 112, as everybody in the field cuts it) into numbers.
//! Two things its picture needs and its numbers mean are seldom said, so
//! they are read from the file where it says them, and otherwise:
//! how it wants its colours, by the sums the file begins with (the rule
//! of InsightFace's own program, whose form most such files have); and at
//! what likeness two faces are one person, by the person's own photos
//! (docs/design/photos.md, People).
use crate::models::Wants;
use crate::Likeness;
use commonty_ai_engine::graph::Graph;
use std::collections::BTreeMap;

/// What a maker may write into the file (ONNX's `metadata_props`), each a number
pub const SURELY: &str = "commonty.surely";
pub const MAYBE: &str = "commonty.maybe";
pub const LESS: &str = "commonty.less";
pub const OVER: &str = "commonty.over";
/// 1 when blue comes before red
pub const BLUE_FIRST: &str = "commonty.blue_first";

fn said(all: &BTreeMap<String, String>, name: &str) -> Option<f32> {
    all.get(name)?.trim().parse().ok().filter(|v: &f32| v.is_finite())
}

pub fn wants(file: &Graph) -> Wants {
    let red_first = said(&file.said, BLUE_FIRST) != Some(1.0);
    if let (Some(less), Some(over)) = (said(&file.said, LESS), said(&file.said, OVER).filter(|v| *v > 0.0)) {
        return Wants { red_first, less, over };
    }
    let begins = |op: &str| file.nodes.iter().take(8).any(|n| n.op == op);
    let (less, over) = if begins("Sub") && begins("Mul") { (0.0, 1.0) } else { (127.5, 127.5) };
    Wants { red_first, less, over }
}

/// None: it does not say, or says what cannot be
pub fn likeness(all: &BTreeMap<String, String>) -> Option<Likeness> {
    let (surely, maybe) = (said(all, SURELY)?, said(all, MAYBE)?);
    (0.0 < maybe && maybe < surely && surely < 1.0).then_some(Likeness { surely, maybe })
}
