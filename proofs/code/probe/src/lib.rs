// One function per Rust feature; extract with Charon + Aeneas to see which translate.
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub fn p_while_loop(v: &Vec<u64>) -> u64 {
    let mut s = 0u64;
    let mut i = 0;
    while i < v.len() { s = s.wrapping_add(v[i]); i += 1; }
    s
}

pub fn p_for_range(n: u32) -> u32 {
    let mut s = 0u32;
    for i in 0..n { s = s.wrapping_add(i); }
    s
}

pub fn p_for_slice_iter(v: &[u64]) -> u64 {
    let mut s = 0u64;
    for x in v.iter() { s = s.wrapping_add(*x); }
    s
}

pub fn p_for_vec_ref(v: &Vec<u64>) -> u64 {
    let mut s = 0u64;
    for x in v { s = s.wrapping_add(*x); }
    s
}

#[cfg(feature = "adapters")]
pub fn p_iter_filter_count(v: &[u64], k: u64) -> usize {
    v.iter().filter(|x| **x >= k).count()
}

#[cfg(feature = "adapters")]
pub fn p_iter_map_sum(v: &[u64]) -> u64 {
    v.iter().map(|x| x + 1).sum()
}

#[cfg(feature = "adapters")]
pub fn p_iter_any(v: &[u64], k: u64) -> bool {
    v.iter().any(|x| *x == k)
}

pub fn p_closure_local(a: u64) -> u64 {
    let f = |x: u64| x.wrapping_mul(2);
    f(a)
}

pub fn p_u128(a: u64, b: u64) -> u128 {
    (a as u128) * (b as u128)
}

pub fn p_checked_add(a: u64, b: u64) -> Option<u64> {
    a.checked_add(b)
}

pub fn p_saturating(a: u64, b: u64) -> u64 {
    a.saturating_sub(b)
}

pub fn p_min_max(a: u64, b: u64) -> u64 {
    a.min(b).max(1)
}

pub fn p_question(a: Option<u64>) -> Option<u64> {
    let x = a?;
    Some(x + 1)
}

pub fn p_result(a: u64) -> Result<u64, u8> {
    if a == 0 { Err(1) } else { Ok(a - 1) }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Id(pub u64);

pub fn p_derive_eq(a: Id, b: Id) -> bool { a == b }

pub fn p_derive_ord(a: Id, b: Id) -> bool { a < b }

#[derive(Clone)]
pub struct Rec { pub a: u64, pub v: Vec<u32> }

pub fn p_clone_struct(r: &Rec) -> Rec { r.clone() }

pub enum E { A, B(u32), C { x: u64 } }

pub fn p_match_enum(e: &E) -> u64 {
    match e { E::A => 0, E::B(x) => *x as u64, E::C { x } => *x }
}

pub fn p_vec_push_pop(v: &mut Vec<u32>) -> Option<u32> {
    v.push(1);
    v.pop()
}

pub fn p_vec_new_with_capacity(n: usize) -> Vec<u32> {
    let mut v = Vec::with_capacity(n);
    v.push(0);
    v
}

pub fn p_vec_contains(v: &Vec<u32>, x: u32) -> bool { v.contains(&x) }

pub fn p_vec_sort(v: &mut Vec<u32>) { v.sort(); }

pub fn p_vec_sort_unstable(v: &mut Vec<u32>) { v.sort_unstable(); }

pub fn p_vec_dedup(v: &mut Vec<u32>) { v.dedup(); }

pub fn p_vec_retain(v: &mut Vec<u32>) { v.retain(|x| *x > 0); }

pub fn p_vec_index_mut(v: &mut Vec<u32>, i: usize) {
    if i < v.len() { v[i] = 7; }
}

pub fn p_vec_get(v: &Vec<u32>, i: usize) -> Option<u32> { v.get(i).copied() }

pub fn p_slice_len(s: &[u32]) -> usize { s.len() }

pub fn p_slice_subslice(s: &[u32]) -> u32 { let t = &s[1..3]; t[0] }

pub fn p_vec_of_vec(v: &Vec<Vec<u32>>) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < v.len() { n += v[i].len(); i += 1; }
    n
}

pub fn p_nested_loop_break(v: &Vec<u32>) -> bool {
    let mut i = 0;
    let mut found = false;
    while i < v.len() {
        let mut j = i + 1;
        while j < v.len() {
            if v[i] == v[j] { found = true; break; }
            j += 1;
        }
        if found { break; }
        i += 1;
    }
    found
}

pub fn p_nested_loop_return(v: &Vec<u32>) -> bool {
    let mut i = 0;
    while i < v.len() {
        let mut j = i + 1;
        while j < v.len() {
            if v[i] == v[j] { return true; }
            j += 1;
        }
        i += 1;
    }
    false
}

pub fn p_labeled_break(v: &Vec<u32>) -> bool {
    let mut found = false;
    'outer: for i in 0..v.len() {
        for j in 0..v.len() {
            if i != j && v[i] == v[j] { found = true; break 'outer; }
        }
    }
    found
}

pub fn p_recursion(n: u32) -> u32 { if n == 0 { 0 } else { 1 + p_recursion(n - 1) } }

pub trait Score { fn score(&self) -> u64; }
impl Score for Id { fn score(&self) -> u64 { self.0 } }
pub fn p_trait_generic<T: Score>(x: &T) -> u64 { x.score() }
pub fn p_trait_dyn(x: &dyn Score) -> u64 { x.score() }

pub fn p_btreemap(m: &BTreeMap<u64, u32>, k: u64) -> Option<u32> { m.get(&k).copied() }

pub fn p_btreeset_insert(s: &mut BTreeSet<u64>, k: u64) -> bool { s.insert(k) }

pub fn p_hashmap(m: &HashMap<u64, u32>, k: u64) -> Option<u32> { m.get(&k).copied() }

pub fn p_string_len(s: &String) -> usize { s.len() }

pub fn p_array(a: [u8; 32]) -> u8 { a[0] ^ a[31] }

pub fn p_array_eq(a: &[u8; 32], b: &[u8; 32]) -> bool { a == b }

pub fn p_tuple(a: (u64, u32)) -> u64 { a.0 + a.1 as u64 }

pub fn p_option_map(a: Option<u64>) -> Option<u64> { a.map(|x| x / 2) }

pub fn p_option_unwrap_or(a: Option<u64>) -> u64 { a.unwrap_or(0) }

pub fn p_bit_ops(a: u64) -> u64 { (a >> 3) & 0xff | (a << 1) }

pub fn p_cast(a: u64) -> u32 { a as u32 }

pub fn p_mut_ref_return(v: &mut Vec<u32>, i: usize) -> &mut u32 { &mut v[i] }

pub fn p_swap(v: &mut Vec<u32>) { v.swap(0, 1); }

pub fn p_iter_enumerate(v: &[u32]) -> usize {
    let mut best = 0;
    for (i, x) in v.iter().enumerate() { if *x > v[best] { best = i; } }
    best
}

#[cfg(feature = "adapters")]
pub fn p_iter_collect(v: &[u32]) -> Vec<u32> { v.iter().map(|x| x + 1).collect() }

pub fn p_vec_extend(v: &mut Vec<u32>, w: &[u32]) { v.extend_from_slice(w); }

pub fn p_vec_insert_remove(v: &mut Vec<u32>) -> u32 { v.insert(0, 5); v.remove(0) }

pub fn p_const_generic<const N: usize>(a: [u32; N]) -> usize { a.len() }

pub fn p_vec_macro() -> Vec<u32> { vec![1, 2, 3] }

pub fn p_vec_repeat(n: usize) -> Vec<u32> { vec![0; n] }

pub fn p_assert(a: u64) -> u64 { assert!(a > 0); a - 1 }

pub fn p_result_question(a: Result<u64, u8>) -> Result<u64, u8> { let x = a?; Ok(x / 2) }

pub fn p_vec_iter(v: &Vec<u64>) -> u64 {
    let mut s = 0u64;
    for x in v.iter() { s = s.wrapping_add(*x); }
    s
}

pub fn p_as_slice_iter(v: &Vec<u64>) -> u64 {
    let mut s = 0u64;
    for x in v.as_slice().iter() { s = s.wrapping_add(*x); }
    s
}

pub fn p_if_let(a: Option<u64>) -> u64 { if let Some(x) = a { x } else { 0 } }

pub fn p_matches(e: &E) -> bool { matches!(e, E::B(_)) }

pub fn p_swap_remove(v: &mut Vec<u32>) -> u32 { v.swap_remove(0) }

pub fn p_cloned(v: &Vec<u32>) -> Option<u32> { v.get(0).cloned() }

pub fn p_truncate_clear(v: &mut Vec<u32>) { v.truncate(1); v.clear(); }

pub fn p_sort_by_key(v: &mut Vec<(u32, u64)>) { v.sort_by_key(|p| p.1); }

pub fn p_last_first(v: &Vec<u32>) -> Option<&u32> { v.first() }

pub fn p_unwrap(a: Option<u64>) -> u64 { a.unwrap() }

pub fn id_generic<T>(x: T) -> T { x }
#[cfg(feature = "adapters")]
pub fn p_mut_generic(v: &mut Vec<u32>) { let w = id_generic(&mut *v); w.push(1); }

pub fn p_struct_method(r: &mut Rec) -> u64 { r.bump(); r.a }
impl Rec { pub fn bump(&mut self) { self.a = self.a.wrapping_add(1); self.v.push(0); } }

pub fn p_vec_struct_field_mut(v: &mut Vec<Rec>, i: usize) {
    if i < v.len() { v[i].a = 0; v[i].v.push(3); }
}

pub fn p_continue(v: &Vec<u32>) -> u32 {
    let mut n = 0u32; let mut i = 0;
    while i < v.len() { i += 1; if v[i - 1] == 0 { continue; } n = n.wrapping_add(1); }
    n
}

pub fn p_loop_break_value(v: &Vec<u32>) -> usize {
    let mut i = 0;
    loop { if i >= v.len() || v[i] == 0 { break i; } i += 1; }
}

pub fn p_u128_div(a: u128, b: u128) -> u128 { if b == 0 { 0 } else { a / b } }

pub fn p_sort_vec_u64_by_hand(v: &mut Vec<u64>) {
    let mut i = 1;
    while i < v.len() {
        let mut j = i;
        while j > 0 && v[j - 1] > v[j] { v.swap(j - 1, j); j -= 1; }
        i += 1;
    }
}

#[cfg(feature = "adapters")]
pub fn p_iter_all(v: &[u64]) -> bool { v.iter().all(|x| *x > 0) }
