//! The three manifests as JSON, for the evaluation fixture's generator
fn main() {
    println!("{}", serde_json::to_string(&commonty_monty_w5::manifests()).unwrap());
}
