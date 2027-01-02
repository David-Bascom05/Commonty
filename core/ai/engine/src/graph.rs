//! What a network is, apart from the file it came in and from the running of
//! it: its steps, its numbers, its inputs and outputs. A reader of a file
//! format makes one (`onnx::read`); `net::Net` checks it and runs it. A
//! format of another kind needs a reader and nothing else: it says its steps
//! in the words below, which are ONNX's (an operator's name, its inputs in
//! order, its attributes), with shapes the slowest dimension first and a
//! picture's channels before its height; where its maker has the channels
//! last, a `Transpose` says so. Whoever makes one need not check it: that is
//! `Net::open`'s, which trusts nothing here.
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Numbers {
    Real(Vec<f32>),
    Whole(Vec<i64>),
}

/// Numbers and their shape, the slowest dimension first as ONNX writes it
#[derive(Debug, Clone, PartialEq)]
pub struct Tensor {
    pub shape: Vec<usize>,
    pub numbers: Numbers,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Attribute {
    Real(f32),
    Whole(i64),
    Text(String),
    Tensor(Tensor),
    Reals(Vec<f32>),
    Wholes(Vec<i64>),
}

#[derive(Debug, Clone, Default)]
pub struct Node {
    pub op: String,
    pub from: Vec<String>,
    pub to: Vec<String>,
    pub attributes: BTreeMap<String, Attribute>,
}

#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub given: BTreeMap<String, Tensor>,
    /// each input's name and shape; None: any size
    pub inputs: Vec<(String, Vec<Option<usize>>)>,
    pub outputs: Vec<String>,
    /// what the maker wrote beside it (ONNX's `metadata_props`)
    pub said: BTreeMap<String, String>,
}

/// How many numbers a shape has; None: more than any file holds
pub fn count(shape: &[usize]) -> Option<usize> {
    shape.iter().try_fold(1usize, |n, d| n.checked_mul(*d)).filter(|n| *n <= 1 << 30)
}
