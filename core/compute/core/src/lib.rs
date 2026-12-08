//! The pure rules of remote computers and sites (docs/design/compute.md).
//! No I/O and no dependencies beyond the accounts rules, written so Aeneas
//! can translate them: bytes, `while` loops, no iterators.
#![allow(clippy::manual_range_contains)]

pub mod sites;
pub mod egress;
pub mod placement;
