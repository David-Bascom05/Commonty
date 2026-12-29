//! A computer's saves against its box's own side (saves/run.rs): on Linux, as
//! boxes are; elsewhere there is nothing to run
#[cfg(target_os = "linux")]
#[path = "saves/run.rs"]
mod run;

fn main() {
    #[cfg(target_os = "linux")]
    run::main();
}
