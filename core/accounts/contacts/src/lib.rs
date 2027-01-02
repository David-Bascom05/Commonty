//! Recovery contacts: what a person's contact may one day open
//! (docs/design/recovery-contacts.md; the steps in the users log are
//! commonty_accounts_worker::recovery_contacts).
//!
//! - `split`: the boxes' part, cut into shares; the only file that knows the
//!   library doing it.
//! - `parts`: the three parts that make a space's key, and nothing less.
//! - `decide`: the one function that lets a thing in. Only what it let in can
//!   be written to a page: `decide::Admitted` is made nowhere else.
//! - `space`: the pages, the root that names them, the door, and the record
//!   the person's device signs of what may be read.
//! - `deal`: what one box holds of it, and the contact's device opening it.
//! - `keep`: the person's device keeping a space: pages, parts, and when it may
//!   say done.
//!
//! Nothing here talks to a box or a Worker itself, and nothing here is switched on.
pub mod deal;
pub mod decide;
pub mod keep;
pub mod parts;
pub mod space;
pub mod split;

pub type Key = [u8; 32];
