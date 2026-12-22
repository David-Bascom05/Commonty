// No code: the one feature set every box binary builds the crates below
// with (docs/design/ci.md, VM tests' builds). Each workspace member depends
// on this crate, so each binary's crates resolve to these features, not a
// set of their own, and one job builds each crate once.
