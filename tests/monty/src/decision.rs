//! The decision (monty.md, The decision): six shapes, compact keys. The same
//! type is the expectation in a case (real ids) and what the model's output
//! parses to once its codes are looked up (`codes::CodeTable::resolve`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct GoTarget {
    pub p: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub i: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DoTarget {
    pub a: String,
    #[serde(default)]
    pub x: Vec<Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "k", rename_all = "lowercase")]
pub enum Decision {
    Say {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        t: Option<String>,
    },
    Go {
        p: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        i: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alt: Option<GoTarget>,
    },
    Run {
        r: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<Value>,
    },
    Do {
        a: String,
        #[serde(default)]
        x: Vec<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alt: Option<DoTarget>,
    },
    Hand {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        n: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        z: Option<String>,
        #[serde(default)]
        tools: Vec<String>,
    },
    Ctl {
        c: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Say,
    Go,
    Run,
    Do,
    Hand,
    Ctl,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Say => "say",
            Kind::Go => "go",
            Kind::Run => "run",
            Kind::Do => "do",
            Kind::Hand => "hand",
            Kind::Ctl => "ctl",
        }
    }
    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "say" => Kind::Say,
            "go" => Kind::Go,
            "run" => Kind::Run,
            "do" => Kind::Do,
            "hand" => Kind::Hand,
            "ctl" => Kind::Ctl,
            _ => return None,
        })
    }
}

impl<'de> Deserialize<'de> for Kind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Kind, D::Error> {
        let s = String::deserialize(d)?;
        Kind::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("unknown kind {s}")))
    }
}

impl Decision {
    pub fn kind(&self) -> Kind {
        match self {
            Decision::Say { .. } => Kind::Say,
            Decision::Go { .. } => Kind::Go,
            Decision::Run { .. } => Kind::Run,
            Decision::Do { .. } => Kind::Do,
            Decision::Hand { .. } => Kind::Hand,
            Decision::Ctl { .. } => Kind::Ctl,
        }
    }

    /// The thing a decision means, without the free text a model writes
    /// (`say.t`, `hand.n`) and without the order of an `alt` pair: two fits
    /// are two buttons, and which is drawn first is not a decision.
    pub fn same_as(&self, other: &Decision) -> bool {
        match (self, other) {
            (Decision::Say { .. }, Decision::Say { .. }) => true,
            (Decision::Hand { z: z1, .. }, Decision::Hand { z: z2, .. }) => {
                // size is part of the decision only when the expectation names it
                z2.is_none() || z1 == z2
            }
            (Decision::Ctl { c: a }, Decision::Ctl { c: b }) => a == b,
            (Decision::Run { r: a, a: x }, Decision::Run { r: b, a: y }) => a == b && x == y,
            (
                Decision::Go { p: p1, i: i1, alt: a1 },
                Decision::Go { p: p2, i: i2, alt: a2 },
            ) => {
                let one = (p1.as_str(), i1.as_deref());
                let two = (p2.as_str(), i2.as_deref());
                match (a1, a2) {
                    (None, None) => one == two,
                    (Some(x), Some(y)) => {
                        let ax = (x.p.as_str(), x.i.as_deref());
                        let ay = (y.p.as_str(), y.i.as_deref());
                        (one == two && ax == ay) || (one == ay && ax == two)
                    }
                    _ => false,
                }
            }
            (
                Decision::Do { a: a1, x: x1, alt: l1 },
                Decision::Do { a: a2, x: x2, alt: l2 },
            ) => match (l1, l2) {
                (None, None) => a1 == a2 && x1 == x2,
                (Some(m), Some(n)) => {
                    let one = (a1, x1);
                    let two = (a2, x2);
                    let mm = (&m.a, &m.x);
                    let nn = (&n.a, &n.x);
                    (one == two && mm == nn) || (one == nn && mm == two)
                }
                _ => false,
            },
            _ => false,
        }
    }

    pub fn has_alt(&self) -> bool {
        matches!(self, Decision::Go { alt: Some(_), .. } | Decision::Do { alt: Some(_), .. })
    }
}
