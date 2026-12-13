//! Run the same deterministic resource probe used by the release tests.
#[allow(dead_code)]
#[path="../tests/support/hardware_probe.rs"]
mod probe;
fn main(){probe::main();}
