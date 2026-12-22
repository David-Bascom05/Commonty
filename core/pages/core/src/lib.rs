//! Commonty Pages' rules that do not depend on the merge engine
//! (docs/design/pages.md). A device runs everything here; boxes only ever
//! hold its results sealed.
pub mod access;
pub mod formula;
pub mod layout;
pub mod seen;
pub mod update;
pub mod view;
