//! Contacts (docs/design/contacts.md): the people a person knows, as far as
//! it needs no storage and no window. Files that others made are read here,
//! so everything is bounded and nothing is ever fetched
mod doubles;
mod names;
mod vcard;

pub use doubles::{doubles, Double, Why};
pub use names::{sort_key, sorted, By};
pub use vcard::{read, write, LeftOut, Read, What};

/// Most people in a file, and in the app
pub const MOST_PEOPLE: usize = 20_000;
/// Most addresses and numbers of one person
pub const MOST_WAYS: usize = 100;
/// Most groups of one person
pub const MOST_GROUPS: usize = 100;
/// Most bytes of one value
pub const MOST_VALUE: usize = 4 * 1024;
/// Most bytes of the lines kept for a person without being shown
pub const MOST_MORE: usize = 8 * 1024;
/// Most bytes of a picture in a file; what is kept is made anew from it
pub const MOST_PICTURE: usize = 8 * 1024 * 1024;
/// Most bytes of a file
pub const MOST_FILE: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Person {
    /// as shown
    pub name: String,
    pub given: String,
    pub family: String,
    pub org: String,
    pub role: String,
    pub note: String,
    /// `1990-03-09`, or `--03-09` without a year
    pub birthday: String,
    pub groups: Vec<String>,
    pub ways: Vec<Way>,
    /// the card's own id
    pub uid: String,
    /// the picture as the file had it, not looked at: it is made anew before
    /// it is kept or shown
    pub picture: Vec<u8>,
    /// lines of the card shown nowhere, one each, so that they go out again
    pub more: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Email,
    Phone,
    /// its value is `POSTAL` lines: box, extra, street, town, region, code, country
    Postal,
    Link,
}

/// The lines of a postal address
pub const POSTAL: usize = 7;

/// An address or a number
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Way {
    pub kind: Kind,
    /// `home`, `work`, `mobile`, ..., or a word of the person's own
    pub label: String,
    pub value: String,
}
