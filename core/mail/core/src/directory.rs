// Who holds each address (docs/design/email.md, Addresses). Usernames come
// from the names table the users Worker signs: an account's name and every
// name it had, kept for good. Aliases are made here by their account's
// devices: at most 100 an account, 10 a day, each switchable off, never
// handed to anyone else.
//
// What is proved (proofs/model/Mail, proofs/code/mail-lean): an address has
// at most one holder, and once it has one, no step gives it another.

use crate::address::{alias_ok, kind, lower, same, username_ok, AddressKind};

pub type Key = [u8; 32];

pub const MAX_ALIASES: u64 = 100;
pub const ALIASES_A_DAY: u64 = 10;
pub const DAY: u64 = 24 * 60 * 60;

#[derive(Clone, Debug)]
pub struct Name {
    pub name: Vec<u8>,
    pub account: Key,
}

#[derive(Clone, Debug)]
pub struct Alias {
    pub name: Vec<u8>,
    pub account: Key,
    pub on: bool,
    // the day it was made: seconds / DAY of the Worker's clock
    pub day: u64,
}

#[derive(Clone, Debug)]
pub struct Directory {
    pub names: Vec<Name>,
    pub aliases: Vec<Alias>,
}

// no Debug: a derived Debug of a field-less enum is a std function Aeneas has no model of
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    // the table holds something that is not a username
    NotAUsername,
    // the table names one username twice
    NameTwice,
    // the table leaves out, or gives to another account, a name it held
    NameMoved,
    NotAnAlias,
    // held now or before, by anyone
    Taken,
    TooMany,
    TooManyToday,
    NoSuchAlias,
    NotYours,
}

pub fn new_directory() -> Directory {
    Directory {
        names: Vec::new(),
        aliases: Vec::new(),
    }
}

pub fn same_key(a: &Key, b: &Key) -> bool {
    let mut i = 0;
    while i < 32 {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

pub fn name_at(names: &[Name], s: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i < names.len() {
        if same(&names[i].name, s) {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn alias_at(aliases: &[Alias], s: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i < aliases.len() {
        if same(&aliases[i].name, s) {
            return Some(i);
        }
        i += 1;
    }
    None
}

// The account an address belongs to, switched off or not: names first, then
// aliases (the two never share an address: a name has no dot, an alias has one).
pub fn holder(d: &Directory, s: &[u8]) -> Option<Key> {
    match name_at(&d.names, s) {
        Some(i) => Some(d.names[i].account),
        None => match alias_at(&d.aliases, s) {
            Some(j) => Some(d.aliases[j].account),
            None => None,
        },
    }
}

// Where mail to an address goes: its holder's account, or nowhere (a bounce)
// when nobody holds it or the alias is switched off.
pub fn deliver(d: &Directory, to: &[u8]) -> Option<Key> {
    let s = lower(to);
    match kind(&s) {
        AddressKind::Username => match name_at(&d.names, &s) {
            Some(i) => Some(d.names[i].account),
            None => None,
        },
        AddressKind::Alias => match alias_at(&d.aliases, &s) {
            Some(j) => {
                if d.aliases[j].on {
                    Some(d.aliases[j].account)
                } else {
                    None
                }
            }
            None => None,
        },
        AddressKind::Neither => None,
    }
}

fn names_shaped(new: &[Name]) -> Result<(), Refusal> {
    let mut i = 0;
    while i < new.len() {
        if !username_ok(&new[i].name) {
            return Err(Refusal::NotAUsername);
        }
        i += 1;
    }
    Ok(())
}

// whether new[i]'s name appears again before i
fn seen_before(new: &[Name], i: usize) -> bool {
    let mut j = 0;
    while j < i {
        if same(&new[j].name, &new[i].name) {
            return true;
        }
        j += 1;
    }
    false
}

fn names_once(new: &[Name]) -> Result<(), Refusal> {
    let mut i = 0;
    while i < new.len() {
        if seen_before(new, i) {
            return Err(Refusal::NameTwice);
        }
        i += 1;
    }
    Ok(())
}

fn names_kept(old: &[Name], new: &[Name]) -> Result<(), Refusal> {
    let mut i = 0;
    while i < old.len() {
        match name_at(new, &old[i].name) {
            Some(j) => {
                if !same_key(&new[j].account, &old[i].account) {
                    return Err(Refusal::NameMoved);
                }
            }
            None => return Err(Refusal::NameMoved),
        }
        i += 1;
    }
    Ok(())
}

// A newer names table: usernames only, each once, and every name the old
// one held still held by the same account (names are never freed).
pub fn check_names(old: &[Name], new: &[Name]) -> Result<(), Refusal> {
    match names_shaped(new) {
        Ok(()) => {}
        Err(e) => return Err(e),
    }
    match names_once(new) {
        Ok(()) => {}
        Err(e) => return Err(e),
    }
    names_kept(old, new)
}

pub fn take_names(d: &mut Directory, new: Vec<Name>) -> Result<(), Refusal> {
    match check_names(&d.names, &new) {
        Ok(()) => {
            d.names = new;
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn alias_of(a: &Alias, account: &Key) -> bool {
    same_key(&a.account, account)
}

fn alias_made(a: &Alias, account: &Key, day: u64) -> bool {
    same_key(&a.account, account) && a.day == day
}

pub fn aliases_of(aliases: &[Alias], account: &Key) -> u64 {
    let mut n = 0;
    let mut i = 0;
    while i < aliases.len() {
        if alias_of(&aliases[i], account) {
            n += 1;
        }
        i += 1;
    }
    n
}

pub fn made_on(aliases: &[Alias], account: &Key, day: u64) -> u64 {
    let mut n = 0;
    let mut i = 0;
    while i < aliases.len() {
        if alias_made(&aliases[i], account, day) {
            n += 1;
        }
        i += 1;
    }
    n
}

// Make an alias for `account`, on day `day`. Every alias ever made counts
// against the 100, switched off or not: none is ever freed or reused.
pub fn make_alias(d: &mut Directory, account: &Key, name: &[u8], day: u64) -> Result<(), Refusal> {
    if !alias_ok(name) {
        return Err(Refusal::NotAnAlias);
    }
    match holder(d, name) {
        Some(_) => return Err(Refusal::Taken),
        None => {}
    }
    if aliases_of(&d.aliases, account) >= MAX_ALIASES {
        return Err(Refusal::TooMany);
    }
    if made_on(&d.aliases, account, day) >= ALIASES_A_DAY {
        return Err(Refusal::TooManyToday);
    }
    let mut copy = Vec::new();
    let mut i = 0;
    while i < name.len() {
        copy.push(name[i]);
        i += 1;
    }
    d.aliases.push(Alias {
        name: copy,
        account: *account,
        on: true,
        day,
    });
    Ok(())
}

// Switch one of the account's own aliases off or back on.
pub fn switch_alias(
    d: &mut Directory,
    account: &Key,
    name: &[u8],
    on: bool,
) -> Result<(), Refusal> {
    match alias_at(&d.aliases, name) {
        Some(j) => {
            if !same_key(&d.aliases[j].account, account) {
                return Err(Refusal::NotYours);
            }
            d.aliases[j].on = on;
            Ok(())
        }
        None => Err(Refusal::NoSuchAlias),
    }
}

// The shape every directory keeps: names are usernames, aliases are aliases
// (so none shares an address with a name), each held once.
fn alias_seen_before(aliases: &[Alias], i: usize) -> bool {
    let mut j = 0;
    while j < i {
        if same(&aliases[j].name, &aliases[i].name) {
            return true;
        }
        j += 1;
    }
    false
}

fn passed(r: Result<(), Refusal>) -> bool {
    match r {
        Ok(()) => true,
        Err(_) => false,
    }
}

pub fn well_kept(d: &Directory) -> bool {
    if !passed(names_shaped(&d.names)) || !passed(names_once(&d.names)) {
        return false;
    }
    let mut i = 0;
    while i < d.aliases.len() {
        if !alias_ok(&d.aliases[i].name) || alias_seen_before(&d.aliases, i) {
            return false;
        }
        i += 1;
    }
    true
}
