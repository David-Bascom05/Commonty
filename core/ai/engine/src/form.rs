//! What `any` works from: the graph a file's reader gave (`graph::Graph`), its numbers shared and its names at hand
use crate::graph;
use std::collections::HashMap;

/// Numbers and how they are arranged, the last dimension the closest together
#[derive(Debug, Clone, PartialEq)]
pub struct Const {
    pub shape: Vec<usize>,
    pub data: Data,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    F(std::sync::Arc<Vec<f32>>),
    I(Vec<i64>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Attribute {
    F(f32),
    I(i64),
    S(String),
    Is(Vec<i64>),
    T(Const),
}

#[derive(Debug, Clone, Default)]
pub struct Node {
    pub op: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub attributes: HashMap<String, Attribute>,
}

impl Node {
    pub fn int(&self, name: &str, default: i64) -> i64 {
        if let Some(Attribute::I(i)) = self.attributes.get(name) { *i } else { default }
    }

    pub fn float(&self, name: &str, default: f32) -> f32 {
        if let Some(Attribute::F(f)) = self.attributes.get(name) { *f } else { default }
    }

    pub fn ints(&self, name: &str) -> Option<&[i64]> {
        if let Some(Attribute::Is(v)) = self.attributes.get(name) { Some(v) } else { None }
    }

    pub fn text(&self, name: &str) -> &str {
        if let Some(Attribute::S(s)) = self.attributes.get(name) { s } else { "" }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub consts: HashMap<String, Const>,
    pub input: String,
    pub output: String,
}

impl From<graph::Tensor> for Const {
    fn from(t: graph::Tensor) -> Const {
        let data = match t.numbers {
            graph::Numbers::Real(v) => Data::F(v.into()),
            graph::Numbers::Whole(v) => Data::I(v),
        };
        Const { shape: t.shape, data }
    }
}

/// A network with one picture in and one thing out
pub fn of(file: graph::Graph) -> Result<Graph, String> {
    let one = |mut v: Vec<String>| if v.len() == 1 { v.pop().ok_or_else(String::new) } else { Err("the model takes or gives more than one thing".to_string()) };
    let mut g = Graph { input: one(file.inputs.into_iter().map(|i| i.0).collect())?, output: one(file.outputs)?, ..Graph::default() };
    g.consts = file.given.into_iter().map(|(n, t)| (n, t.into())).collect();
    for n in file.nodes {
        if n.to.is_empty() {
            return Err(format!("the model has a step that makes nothing ({})", n.op));
        }
        let attributes: HashMap<String, Attribute> = n
            .attributes
            .into_iter()
            .filter_map(|(name, a)| {
                let a = match a {
                    graph::Attribute::Real(f) => Attribute::F(f),
                    graph::Attribute::Whole(i) => Attribute::I(i),
                    graph::Attribute::Text(s) => Attribute::S(s),
                    graph::Attribute::Wholes(v) => Attribute::Is(v),
                    graph::Attribute::Tensor(t) => Attribute::T(t.into()),
                    graph::Attribute::Reals(_) => return None,
                };
                Some((name, a))
            })
            .collect();
        if n.op == "Constant" {
            let Some(Attribute::T(c)) = attributes.get("value") else { return Err("the model has a number in a form Commonty can't read".into()) };
            g.consts.insert(n.to[0].clone(), c.clone());
            continue;
        }
        g.nodes.push(Node { op: n.op, inputs: n.from, outputs: n.to, attributes });
    }
    Ok(g)
}
