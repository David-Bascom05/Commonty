// Issues, pull requests, comments and reviews (git.md, Collaboration): small
// records, written in batches with one signature each, beside a repository's
// tip records. Each issue or pull request is the fold of its records, and the
// fold has the property the tip fold has: it depends only on the set of
// records held, whatever order they came in, and holding more never moves a
// value backwards (proofs/model/Git/Collab.lean).
//
// Here are the records' bytes and the fold. Signatures, compression and the
// counter's tickets are checked by the caller (`commonty-git`, the box)
// before a record reaches the fold: a `Rec` is the fact "this account's
// device signed it, in this repository".
//
// Changing values are registers. The rule, once (proofs/model/Git/Collab.lean,
// Registers):
//
// - A write names its register (thread, field, key) and a number, one past
//   the value its writer saw.
// - It is allowed when its author's rung allows it at its judging index: the
//   access record change the users Worker stamped the batch with, or, with no
//   stamp, the newest change the reader holds. The writer picks neither: a
//   stamp is the Worker's signature over the batch's records and the record's
//   length when it signed, so a write made after a demotion is judged after it.
// - It counts when allowed and its number is 1 or a counted write holds the
//   number before it. Numbers therefore grow by one at a time, so nobody
//   pins a register with a huge number, and writes that are not allowed are
//   passed over without moving anything.
// - The value is the counted write with the highest (number, record); ties
//   are concurrent writes, the higher record winning, as for tips.
//
// So: no write that is not allowed changes a value (`unauthorized_ignored`);
// once someone is demoted or removed, their later writes never count
// (`demoted_never_counts`); anyone allowed can always move it on, by writing
// one past it (`next_write_counts`); and a counted number is never more than
// the writes held (`no_pinning`).

use crate::wire::{line_ok, text_ok, In, Out};

pub type Key = [u8; 32];

pub const VERSION: u8 = 1;
pub const MOST_TITLE: usize = 256;
pub const MOST_TEXT: usize = 65536;
pub const MOST_PATH: usize = 4096;
pub const MOST_NAME: usize = 255;
pub const MOST_OID: usize = 32;
// a batch's records, decompressed
pub const MOST_PAYLOAD: usize = 1 << 20;
pub const MOST_RECORDS: usize = 1000;

// A record: its batch (the first 16 bytes of the batch's id, the hash of its
// bytes) and its place in the batch. 16 bytes keep two batches from sharing
// a prefix even when someone tries (2^64 work).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Ref {
    pub batch: [u8; 16],
    pub index: u16,
}

impl Ref {
    pub fn write(&self, o: &mut Out) {
        o.raw(&self.batch);
        o.var(self.index as u64);
    }

    pub fn read(i: &mut In) -> Option<Ref> {
        let batch = i.arr::<16>()?;
        let index = i.small(MOST_RECORDS as u64)? as u16;
        Some(Ref { batch, index })
    }
}

// the access ladder (accounts.md, Access)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rung {
    None = 0,
    Read = 1,
    Comment = 2,
    Write = 3,
    Manage = 4,
    Owner = 5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Issue = 0,
    Pull = 1,
}

// where a pull request's commits come from: a branch here, or one of a fork
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    pub base: Vec<u8>,
    pub branch: Vec<u8>,
    // the fork's owner and repository; none for this repository
    pub fork: Option<(Key, Vec<u8>)>,
    pub draft: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub number: u64,
    pub kind: Kind,
    // random: the counter sees only a hash of the record (git.md, Numbers)
    pub salt: [u8; 16],
    // the counter's signature giving `number` to this very record
    pub ticket: [u8; 64],
    pub title: Vec<u8>,
    pub body: Vec<u8>,
    pub head: Option<Head>,
}

// what a register holds; meaning by field (Field)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Title = 0,
    Body = 1,
    // 0 open, 1 closed as done, 2 closed as not planned, 3 closed as a duplicate
    State = 2,
    Draft = 3,
    // 0 unlocked, else locked (1 off topic, 2 too heated, 3 resolved, 4 spam)
    Locked = 4,
    // a pull request's base branch (retargeting; stacks)
    Base = 5,
    Milestone = 6,
    // key: a label's name; 1 on, 0 off
    Label = 7,
    // key: an account; 1 on, 0 off
    Assignee = 8,
    // key: an account asked to review; 1 on, 0 off
    Reviewer = 9,
    Pinned = 10,
    // key: a comment or review; its new text (the record itself is number 0)
    Edit = 11,
    // key: a record, or empty for the thread; 0 shown, 1 hidden, 2 deleted
    Hidden = 12,
    // key: the first line comment of a conversation; 1 resolved
    Resolved = 13,
    // key: a record then a reaction (0..8); 1 on. One register per author.
    Reaction = 14,
    // key: a review; its dismissal message
    Dismissed = 15,
    // 0 off, else the merge method (Method) to use once the rules allow
    AutoMerge = 16,
    // a pull request in the merge queue: the head it was queued at, empty
    // when not queued (queue.rs)
    Queue = 17,
    // repository-wide (thread 0)
    // key: a label's name; 3 colour bytes then its description, empty deletes it
    LabelDef = 32,
    // key: a milestone's title; open or closed byte, due date varint, description
    MilestoneDef = 33,
    // who may open and comment (Posting), then whether guests may (later)
    Posting = 34,
    // key: an account; 1 blocked
    Block = 35,
    // key: a ruleset's name; its encoded rules (protect.rs), empty deletes it
    Ruleset = 36,
    // a member's star on the repository, one register per account: 0 none,
    // 1 starred, 2 starred and left out of the list on their own page. In a
    // batch of its own: a reader from before it drops the whole batch
    Star = 37,
    // who may take part in a public repository, way by way (Ways). In a
    // batch of its own, as stars are; Posting is set beside it for readers
    // from before it, never looser
    Ways = 38,
}

impl Field {
    pub fn from(b: u8) -> Option<Field> {
        Some(match b {
            0 => Field::Title,
            1 => Field::Body,
            2 => Field::State,
            3 => Field::Draft,
            4 => Field::Locked,
            5 => Field::Base,
            6 => Field::Milestone,
            7 => Field::Label,
            8 => Field::Assignee,
            9 => Field::Reviewer,
            10 => Field::Pinned,
            11 => Field::Edit,
            12 => Field::Hidden,
            13 => Field::Resolved,
            14 => Field::Reaction,
            15 => Field::Dismissed,
            16 => Field::AutoMerge,
            17 => Field::Queue,
            32 => Field::LabelDef,
            33 => Field::MilestoneDef,
            34 => Field::Posting,
            35 => Field::Block,
            36 => Field::Ruleset,
            37 => Field::Star,
            38 => Field::Ways,
            _ => return None,
        })
    }

    // set on the repository (thread 0), not on an issue or pull request
    pub fn repo_wide(self) -> bool {
        (self as u8) >= 32
    }

    // one register per author (reactions, stars), not one shared
    pub fn per_author(self) -> bool {
        matches!(self, Field::Reaction | Field::Star)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
    pub thread: u64,
    pub field: Field,
    pub key: Vec<u8>,
    pub seq: u64,
    pub value: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Comment = 0,
    Approve = 1,
    Changes = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Merge = 1,
    Squash = 2,
    Rebase = 3,
}

impl Method {
    pub fn from(b: u64) -> Option<Method> {
        match b {
            1 => Some(Method::Merge),
            2 => Some(Method::Squash),
            3 => Some(Method::Rebase),
            _ => None,
        }
    }
}

// a line comment's place in a revision's diff
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub path: Vec<u8>,
    pub line: u32,
    // lines from `start` to `line`; 0 for one line
    pub start: u32,
    // false: the old side of the diff
    pub new_side: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    Open(Open),
    Comment { thread: u64, text: Vec<u8> },
    // on a pull request's revision; a reply names the conversation's first
    // comment and has no place of its own
    Line { thread: u64, rev: u64, at: Option<Place>, reply: Option<Ref>, text: Vec<u8> },
    Set(Set),
    // a pull request's commits: number n follows n - 1. `patch` is the
    // change's own id (git patch-id): a rebase that changes nothing keeps it
    Revision { thread: u64, n: u64, head: Vec<u8>, base: Vec<u8>, patch: Vec<u8> },
    Review { thread: u64, rev: u64, verdict: Verdict, text: Vec<u8> },
    Merged { thread: u64, rev: u64, method: Method, commit: Vec<u8> },
}

const K_OPEN: u8 = 0;
const K_COMMENT: u8 = 1;
const K_LINE: u8 = 2;
const K_SET: u8 = 3;
const K_REVISION: u8 = 4;
const K_REVIEW: u8 = 5;
const K_MERGED: u8 = 6;

fn oid_ok(b: &[u8]) -> bool {
    b.len() == 20 || b.len() == 32
}

impl Body {
    pub fn thread(&self) -> u64 {
        match self {
            Body::Open(o) => o.number,
            Body::Comment { thread, .. }
            | Body::Line { thread, .. }
            | Body::Revision { thread, .. }
            | Body::Review { thread, .. }
            | Body::Merged { thread, .. } => *thread,
            Body::Set(s) => s.thread,
        }
    }

    pub fn write(&self, o: &mut Out) {
        match self {
            Body::Open(op) => {
                o.u8(K_OPEN);
                write_open(op, o, true);
            }
            Body::Comment { thread, text } => {
                o.u8(K_COMMENT);
                o.var(*thread);
                o.bytes(text);
            }
            Body::Line { thread, rev, at, reply, text } => {
                o.u8(K_LINE);
                o.var(*thread);
                o.var(*rev);
                match (at, reply) {
                    (_, Some(r)) => {
                        o.u8(1);
                        r.write(o);
                    }
                    (Some(p), None) => {
                        o.u8(if p.new_side { 2 } else { 3 });
                        o.bytes(&p.path);
                        o.var(p.line as u64);
                        o.var(p.start as u64);
                    }
                    (None, None) => o.u8(0),
                }
                o.bytes(text);
            }
            Body::Set(s) => {
                o.u8(K_SET);
                o.var(s.thread);
                o.u8(s.field as u8);
                o.bytes(&s.key);
                o.var(s.seq);
                o.bytes(&s.value);
            }
            Body::Revision { thread, n, head, base, patch } => {
                o.u8(K_REVISION);
                o.var(*thread);
                o.var(*n);
                o.bytes(head);
                o.bytes(base);
                o.bytes(patch);
            }
            Body::Review { thread, rev, verdict, text } => {
                o.u8(K_REVIEW);
                o.var(*thread);
                o.var(*rev);
                o.u8(*verdict as u8);
                o.bytes(text);
            }
            Body::Merged { thread, rev, method, commit } => {
                o.u8(K_MERGED);
                o.var(*thread);
                o.var(*rev);
                o.u8(*method as u8);
                o.bytes(commit);
            }
        }
    }

    pub fn read(i: &mut In) -> Option<Body> {
        let b = match i.u8()? {
            K_OPEN => Body::Open(read_open(i)?),
            K_COMMENT => {
                let thread = number(i)?;
                let text = i.bytes(MOST_TEXT)?.to_vec();
                Body::Comment { thread, text }
            }
            K_LINE => {
                let thread = number(i)?;
                let rev = i.var()?;
                let (at, reply) = match i.u8()? {
                    0 => (None, None),
                    1 => (None, Some(Ref::read(i)?)),
                    s @ (2 | 3) => {
                        let path = i.bytes(MOST_PATH)?.to_vec();
                        let line = i.small(u32::MAX as u64)? as u32;
                        let start = i.small(u32::MAX as u64)? as u32;
                        (Some(Place { path, line, start, new_side: s == 2 }), None)
                    }
                    _ => return None,
                };
                let text = i.bytes(MOST_TEXT)?.to_vec();
                Body::Line { thread, rev, at, reply, text }
            }
            K_SET => {
                let thread = i.var()?;
                let field = Field::from(i.u8()?)?;
                let key = i.bytes(MOST_NAME)?.to_vec();
                let seq = i.var()?;
                let value = i.bytes(MOST_TEXT)?.to_vec();
                Body::Set(Set { thread, field, key, seq, value })
            }
            K_REVISION => {
                let thread = number(i)?;
                let n = i.var()?;
                let head = i.bytes(MOST_OID)?.to_vec();
                let base = i.bytes(MOST_OID)?.to_vec();
                let patch = i.bytes(MOST_OID)?.to_vec();
                Body::Revision { thread, n, head, base, patch }
            }
            K_REVIEW => {
                let thread = number(i)?;
                let rev = i.var()?;
                let verdict = match i.u8()? {
                    0 => Verdict::Comment,
                    1 => Verdict::Approve,
                    2 => Verdict::Changes,
                    _ => return None,
                };
                let text = i.bytes(MOST_TEXT)?.to_vec();
                Body::Review { thread, rev, verdict, text }
            }
            K_MERGED => {
                let thread = number(i)?;
                let rev = i.var()?;
                let method = Method::from(i.u8()? as u64)?;
                let commit = i.bytes(MOST_OID)?.to_vec();
                Body::Merged { thread, rev, method, commit }
            }
            _ => return None,
        };
        Some(b)
    }

    // Well formed on its own: text is text, ids are ids, numbers start at 1.
    // What a register's value means is checked by the fold.
    pub fn shape_ok(&self) -> bool {
        match self {
            Body::Open(o) => {
                o.number > 0
                    && !o.title.is_empty()
                    && o.title.len() <= MOST_TITLE
                    && line_ok(&o.title)
                    && text_ok(&o.body)
                    && match (&o.head, o.kind) {
                        (None, Kind::Issue) => true,
                        (Some(h), Kind::Pull) => {
                            crate::name::branch_ok(&h.base)
                                && crate::name::branch_ok(&h.branch)
                                && h.fork.as_ref().is_none_or(|(_, r)| crate::name::repo_ok(r))
                        }
                        _ => false,
                    }
            }
            Body::Comment { thread, text } => *thread > 0 && !text.is_empty() && text_ok(text),
            Body::Line { thread, rev, at, reply, text } => {
                *thread > 0
                    && *rev > 0
                    && !text.is_empty()
                    && text_ok(text)
                    && (reply.is_some() || at.as_ref().is_some_and(|p| {
                        !p.path.is_empty() && line_ok(&p.path) && p.line > 0 && p.start <= p.line
                    }))
            }
            Body::Set(s) => {
                s.seq > 0 && (s.field.repo_wide() == (s.thread == 0)) && value_ok(s)
            }
            Body::Revision { thread, n, head, base, patch } => {
                *thread > 0 && *n > 0 && oid_ok(head) && oid_ok(base) && oid_ok(patch)
            }
            Body::Review { thread, rev, text, .. } => *thread > 0 && *rev > 0 && text_ok(text),
            Body::Merged { thread, rev, commit, .. } => *thread > 0 && *rev > 0 && oid_ok(commit),
        }
    }
}

fn number(i: &mut In) -> Option<u64> {
    let n = i.var()?;
    if n == 0 {
        return None;
    }
    Some(n)
}

fn write_open(op: &Open, o: &mut Out, ticket: bool) {
    if ticket {
        o.var(op.number);
    }
    // kind, whether it has a fork and whether it is a draft, in one byte
    let mut flags = op.kind as u8;
    if let Some(h) = &op.head {
        if h.fork.is_some() {
            flags |= 2;
        }
        if h.draft {
            flags |= 4;
        }
    }
    o.u8(flags);
    o.raw(&op.salt);
    if ticket {
        o.raw(&op.ticket);
    }
    o.bytes(&op.title);
    o.bytes(&op.body);
    if let Some(h) = &op.head {
        o.bytes(&h.base);
        o.bytes(&h.branch);
        if let Some((owner, repo)) = &h.fork {
            o.raw(owner);
            o.bytes(repo);
        }
    }
}

fn read_open(i: &mut In) -> Option<Open> {
    let number = number(i)?;
    let flags = i.u8()?;
    if flags & !7 != 0 {
        return None;
    }
    let kind = if flags & 1 == 1 { Kind::Pull } else { Kind::Issue };
    let salt = i.arr::<16>()?;
    let ticket = i.arr::<64>()?;
    let title = i.bytes(MOST_TITLE)?.to_vec();
    let body = i.bytes(MOST_TEXT)?.to_vec();
    let head = if kind == Kind::Pull {
        let base = i.bytes(MOST_NAME)?.to_vec();
        let branch = i.bytes(MOST_NAME)?.to_vec();
        let fork = if flags & 2 == 2 {
            let owner = i.arr::<32>()?;
            let repo = i.bytes(crate::name::MOST_REPO)?.to_vec();
            Some((owner, repo))
        } else {
            None
        };
        Some(Head { base, branch, fork, draft: flags & 4 == 4 })
    } else {
        if flags & 6 != 0 {
            return None;
        }
        None
    };
    Some(Open { number, kind, salt, ticket, title, body, head })
}

// What the counter's ticket covers, hashed by the caller: the author and the
// record without its number and ticket (the counter gives the number to
// this hash). The salt makes the hash say nothing of the title or text, and
// one ticket fits one record only.
pub fn ticket_subject(author: &Key, op: &Open) -> Vec<u8> {
    let mut o = Out::default();
    o.raw(b"commonty git open v1\0");
    o.raw(author);
    write_open(op, &mut o, false);
    o.buf
}

fn one_byte(v: &[u8], most: u8) -> bool {
    v.len() == 1 && v[0] <= most
}

fn value_ok(s: &Set) -> bool {
    let (k, v) = (&s.key, &s.value);
    match s.field {
        Field::Title => k.is_empty() && !v.is_empty() && v.len() <= MOST_TITLE && line_ok(v),
        Field::Body => k.is_empty() && text_ok(v),
        Field::State => k.is_empty() && one_byte(v, 3),
        Field::Draft | Field::Pinned => k.is_empty() && one_byte(v, 1),
        Field::Locked => k.is_empty() && one_byte(v, 4),
        Field::Base => k.is_empty() && crate::name::branch_ok(v),
        Field::Milestone => k.is_empty() && v.len() <= MOST_TITLE && line_ok(v),
        Field::Label => !k.is_empty() && k.len() <= 50 && line_ok(k) && one_byte(v, 1),
        Field::Assignee | Field::Reviewer | Field::Block => k.len() == 32 && one_byte(v, 1),
        Field::Edit => ref_key(k).is_some() && text_ok(v),
        Field::Hidden => (k.is_empty() || ref_key(k).is_some()) && one_byte(v, 2),
        Field::Resolved => ref_key(k).is_some() && one_byte(v, 1),
        Field::Reaction => {
            k.len() >= 18 && ref_key(&k[..k.len() - 1]).is_some() && k[k.len() - 1] < 8 && one_byte(v, 1)
        }
        Field::Dismissed => ref_key(k).is_some() && text_ok(v),
        Field::AutoMerge => k.is_empty() && one_byte(v, 3),
        Field::Queue => k.is_empty() && (v.is_empty() || oid_ok(v)),
        Field::LabelDef => {
            !k.is_empty() && k.len() <= 50 && line_ok(k) && (v.is_empty() || (v.len() >= 3 && line_ok(&v[3..]) && v.len() <= 3 + 100))
        }
        Field::MilestoneDef => {
            !k.is_empty() && k.len() <= MOST_TITLE && line_ok(k) && (v.is_empty() || milestone(v).is_some())
        }
        Field::Star => k.is_empty() && one_byte(v, 2),
        Field::Ways => k.is_empty() && Ways::decode(v).is_some(),
        Field::Posting => v.len() == 2 && v[0] <= 3 && v[1] <= 1 && k.is_empty(),
        Field::Ruleset => !k.is_empty() && k.len() <= 100 && line_ok(k) && (v.is_empty() || crate::protect::Ruleset::decode(v).is_some()),
    }
}

// a Ref written as a register's key
pub fn ref_key(k: &[u8]) -> Option<Ref> {
    let mut i = In::new(k);
    let r = Ref::read(&mut i)?;
    i.done().then_some(r)
}

pub fn key_of(r: &Ref) -> Vec<u8> {
    let mut o = Out::default();
    r.write(&mut o);
    o.buf
}

pub fn milestone(v: &[u8]) -> Option<(bool, u64, Vec<u8>)> {
    let mut i = In::new(v);
    let open = match i.u8()? {
        0 => true,
        1 => false,
        _ => return None,
    };
    let due = i.var()?;
    let text = i.bytes(1000)?.to_vec();
    (i.done() && text_ok(&text)).then_some((open, due, text))
}

// A batch's records, as written inside it (before compression)
pub fn encode_records(records: &[Body]) -> Vec<u8> {
    let mut o = Out::default();
    for r in records {
        r.write(&mut o);
    }
    o.buf
}

// Only the one encoding of each record, each well formed; none for anything else.
pub fn decode_records(bytes: &[u8]) -> Option<Vec<Body>> {
    if bytes.len() > MOST_PAYLOAD {
        return None;
    }
    let mut i = In::new(bytes);
    let mut out = Vec::new();
    while !i.done() {
        if out.len() == MOST_RECORDS {
            return None;
        }
        let b = Body::read(&mut i)?;
        if !b.shape_ok() {
            return None;
        }
        out.push(b);
    }
    if out.is_empty() || encode_records(&out) != bytes {
        return None;
    }
    Some(out)
}

// A batch as stored (git.md, Size): its header, its records (compressed or
// not, as `compressed` says) and one signature over all of it, made by a
// device of the author's account. The author is left out when it is the
// owner of the space the batch is stored in, and the device is named by the
// first four bytes of its key; both are in what is signed all the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub compressed: bool,
    pub author: Option<Key>,
    pub device: [u8; 4],
    pub time: u64,
    // the users Worker's stamp (access record index, signature over
    // stamp_message): what the batch's register writes are judged at
    pub stamp: Option<(u64, [u8; 64])>,
}

pub const SIG: usize = 64;
pub const BATCH_CONTEXT: &[u8] = b"commonty git talk v1\0";
pub use commonty_accounts_order::{number_message, NUMBER_CONTEXT};
pub const STAMP_CONTEXT: &[u8] = b"commonty git stamp v1\0";

pub fn write_header(h: &Header, o: &mut Out) {
    o.u8(VERSION);
    let mut flags = 0u8;
    if h.compressed {
        flags |= 1;
    }
    if h.author.is_some() {
        flags |= 2;
    }
    if h.stamp.is_some() {
        flags |= 4;
    }
    o.u8(flags);
    if let Some(a) = &h.author {
        o.raw(a);
    }
    o.raw(&h.device);
    o.var(h.time);
    if let Some((index, sig)) = &h.stamp {
        o.var(*index);
        o.raw(sig);
    }
}

// header, the stored records, and the signature, of a batch's bytes
pub fn split_batch(bytes: &[u8]) -> Option<(Header, &[u8], [u8; 64])> {
    if bytes.len() < SIG + 7 {
        return None;
    }
    let (signed, sig) = bytes.split_at(bytes.len() - SIG);
    let mut i = In::new(signed);
    if i.u8()? != VERSION {
        return None;
    }
    let flags = i.u8()?;
    if flags & !7 != 0 {
        return None;
    }
    let author = if flags & 2 == 2 { Some(i.arr::<32>()?) } else { None };
    let device = i.arr::<4>()?;
    let time = i.var()?;
    let stamp = if flags & 4 == 4 { Some((i.var()?, i.arr::<64>()?)) } else { None };
    let n = i.left();
    let payload = i.raw(n)?;
    if payload.is_empty() {
        return None;
    }
    let mut s = [0u8; 64];
    s.copy_from_slice(sig);
    Some((Header { compressed: flags & 1 == 1, author, device, time, stamp }, payload, s))
}

// What the device signs: the context, the repository's opaque id (so a
// batch counts in one repository only), the author, and the batch's bytes
// up to the signature.
pub fn signed_message(rid: &[u8; 16], author: &Key, signed: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(BATCH_CONTEXT.len() + 48 + signed.len());
    m.extend_from_slice(BATCH_CONTEXT);
    m.extend_from_slice(rid);
    m.extend_from_slice(author);
    m.extend_from_slice(signed);
    m
}

// What a stamp is for, hashed by the caller: the whole batch but its stamp
// and signature (version, author, device, time, the records as stored), with
// the repository id and the author, so a stamp fits that batch alone and no
// other author, device, time, repository or records.
pub fn stamp_subject(rid: &[u8; 16], author: &Key, h: &Header, stored: &[u8]) -> Vec<u8> {
    let mut o = Out::default();
    o.raw(b"commonty git stamped v1\0");
    o.raw(rid);
    o.raw(author);
    let mut bare = h.clone();
    bare.stamp = None;
    write_header(&bare, &mut o);
    o.raw(stored);
    o.buf
}

// What the users Worker signs to stamp a batch: the access record, its length
// when it signed, and the hash of stamp_subject.
pub fn stamp_message(record: &Key, index: u64, subject_hash: &[u8; 32]) -> Vec<u8> {
    let mut m = STAMP_CONTEXT.to_vec();
    m.extend_from_slice(record);
    m.extend_from_slice(&index.to_be_bytes());
    m.extend_from_slice(subject_hash);
    m
}

// A record that checked out: who wrote it, when they said, where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rec {
    pub at: Ref,
    pub author: Key,
    // the author's clock: for people to read and to order comments, nothing else
    pub time: u64,
    // its batch's stamp, checked: the access record index it is judged at
    pub stamp: Option<u64>,
    pub body: Body,
}

// Who may do what, for the fold: each account's rung in the newest access
// record the reader holds, and for register writes, at their judging index
// (`history`). On a public repository every member reads, and
// may open and comment (who may post, and blocks, are checked when a record
// is taken in, not here: what was taken stays, as on GitHub).
#[derive(Clone, Debug, Default)]
pub struct Access {
    pub public: bool,
    pub rungs: Vec<(Key, Rung)>,
    // (account, rung, from, until): the rung held from the access record's
    // change `from` up to (not including) `until`, for everyone with a rung.
    // Empty: no access record, the rungs above stand for every index.
    pub history: Vec<(Key, Rung, u64, u64)>,
    // the newest index the reader holds: unstamped writes are judged here,
    // and a stamp past it waits until the reader holds that far
    pub newest: u64,
}

impl Access {
    pub fn rung(&self, k: &Key) -> Rung {
        let mut i = 0;
        while i < self.rungs.len() {
            if self.rungs[i].0 == *k {
                return self.rungs[i].1;
            }
            i += 1;
        }
        if self.public {
            Rung::Read
        } else {
            Rung::None
        }
    }

    // may write things of their own: issues, comments, reviews, reactions
    pub fn posts(&self, k: &Key) -> bool {
        self.posts_as(self.rung(k))
    }

    pub fn posts_as(&self, r: Rung) -> bool {
        r >= Rung::Comment || (self.public && r >= Rung::Read)
    }

    // the rung at access record index `at`; none for an index not held yet
    pub fn rung_at(&self, k: &Key, at: u64) -> Rung {
        if self.history.is_empty() {
            return self.rung(k);
        }
        if at > self.newest {
            return Rung::None;
        }
        let mut i = 0;
        while i < self.history.len() {
            let (who, r, from, until) = self.history[i];
            if who == *k && from <= at && at < until {
                return r;
            }
            i += 1;
        }
        if self.public {
            Rung::Read
        } else {
            Rung::None
        }
    }
}

// A register: one value of one thread (or of the repository), with the
// writer for per-author fields.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Reg {
    pub thread: u64,
    pub field: u8,
    pub key: Vec<u8>,
    pub scope: Option<Key>,
}

pub fn reg_of(r: &Rec, s: &Set) -> Reg {
    Reg {
        thread: s.thread,
        field: s.field as u8,
        key: s.key.clone(),
        scope: if s.field.per_author() { Some(r.author) } else { None },
    }
}

// A register's value among its writes, each with whether it is allowed: the
// counted writes are the allowed ones at number 1, then at each number while
// a counted one holds the number before; the value is the highest (number,
// record) of those. The allowed writes are put in that order once and walked
// to the first gap: n log n for n writes, however many anyone sends.
pub fn register(writes: &[(u64, Ref, bool)]) -> Option<usize> {
    let mut order: Vec<usize> = (0..writes.len()).filter(|&i| writes[i].2).collect();
    order.sort_by_key(|&i| (writes[i].0, writes[i].1));
    let mut reached = 0u64;
    let mut best = None;
    for i in order {
        let seq = writes[i].0;
        if seq == 0 || seq > reached.saturating_add(1) {
            break;
        }
        reached = reached.max(seq);
        best = Some(i);
    }
    best
}

// the most writes one author's are taken of in one register; the rest of
// theirs (past their lowest numbers) are passed over, so nobody makes a
// register slow for everyone
pub const MOST_WRITES: usize = 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub at: Ref,
    pub author: Key,
    pub time: u64,
    pub text: Vec<u8>,
    pub edited: bool,
    // 0 shown, 1 hidden, 2 deleted (its text is gone)
    pub hidden: u8,
    // a line comment's place and revision; a reply's conversation
    pub line: Option<(u64, Option<Place>, Option<Ref>)>,
    pub resolved: bool,
    // per reaction (0..8): who
    pub reactions: Vec<(u8, Vec<Key>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revision {
    pub n: u64,
    pub at: Ref,
    pub author: Key,
    pub time: u64,
    pub head: Vec<u8>,
    pub base: Vec<u8>,
    pub patch: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    pub at: Ref,
    pub author: Key,
    pub time: u64,
    pub rev: u64,
    pub verdict: Verdict,
    pub text: Vec<u8>,
    pub edited: bool,
    pub dismissed: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    pub at: Ref,
    pub by: Key,
    pub time: u64,
    pub rev: u64,
    pub method: Method,
    pub commit: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub number: u64,
    pub kind: Kind,
    pub author: Key,
    pub opened: Ref,
    pub time: u64,
    pub title: Vec<u8>,
    pub body: Vec<u8>,
    pub edited: bool,
    // 0 open, 1 done, 2 not planned, 3 duplicate
    pub state: u8,
    pub state_by: Option<Key>,
    pub draft: bool,
    pub locked: u8,
    pub pinned: bool,
    // 0 shown, 1 hidden, 2 deleted
    pub hidden: u8,
    pub base: Vec<u8>,
    pub head: Option<Head>,
    pub milestone: Vec<u8>,
    pub labels: Vec<Vec<u8>>,
    pub assignees: Vec<Key>,
    pub reviewers: Vec<Key>,
    pub auto_merge: u8,
    // in the merge queue: the head queued and when
    pub queued: Option<(Vec<u8>, u64)>,
    // every head ever queued by someone allowed to: a merge the queue made is
    // judged by these, so later records never undo it
    pub queued_heads: Vec<Vec<u8>>,
    pub revisions: Vec<Revision>,
    pub comments: Vec<Comment>,
    pub reviews: Vec<Review>,
    pub merged: Option<Merged>,
    // the last time anything happened (its writers' clocks)
    pub updated: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub name: Vec<u8>,
    pub color: [u8; 3],
    pub description: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Milestone {
    pub title: Vec<u8>,
    pub open: bool,
    pub due: u64,
    pub description: Vec<u8>,
}

// A way to take part in a public repository, as an index into Ways
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    OpenIssue = 0,
    SpeakIssue = 1,
    OpenPull = 2,
    SpeakPull = 3,
    React = 4,
}

pub const WAYS: usize = 5;

// who may use a way: nobody, the repository's people, any member, anyone.
// Anyone counts as any member: what people without an account write is not a
// record here
pub const OFF: u8 = 0;
pub const PEOPLE: u8 = 1;
pub const MEMBERS: u8 = 2;
pub const ANYONE: u8 = 3;

// Who may take part, way by way, and what was here when it was said: a
// narrower rule stops what comes after it and takes away nothing before it.
// `last` is the highest number given by then; numbers are the counter's, so
// no opening passes for an older one. `since` is when it was said: other
// records have only the time their writer gave them, so a reader leaves out
// what says it came later, and the box refuses what reaches it later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ways {
    pub level: [u8; WAYS],
    pub last: u64,
    pub since: u64,
}

// clocks that run ahead by this much (seconds) lose nothing
const AHEAD: u64 = 600;

impl Ways {
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Out::default();
        o.raw(&self.level);
        o.var(self.last);
        o.var(self.since);
        o.buf
    }

    pub fn decode(v: &[u8]) -> Option<Ways> {
        let mut i = In::new(v);
        let mut level = [0u8; WAYS];
        let mut n = 0;
        while n < WAYS {
            level[n] = i.u8()?;
            // reacting needs an account
            if level[n] > if n == Way::React as usize { MEMBERS } else { ANYONE } {
                return None;
            }
            n += 1;
        }
        let last = i.var()?;
        let since = i.var()?;
        i.done().then_some(Ways { level, last, since })
    }

    // whether someone who is not of the repository may use it now
    pub fn open(&self, w: Way) -> bool {
        self.level[w as usize] >= MEMBERS
    }

    fn opened(&self, kind: Kind, number: u64) -> bool {
        number <= self.last || self.open(if kind == Kind::Pull { Way::OpenPull } else { Way::OpenIssue })
    }

    fn at(&self, w: Way, time: u64) -> bool {
        self.open(w) || time <= self.since.saturating_add(AHEAD)
    }
}

pub fn speak(kind: Kind) -> Way {
    if kind == Kind::Pull {
        Way::SpeakPull
    } else {
        Way::SpeakIssue
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Star {
    pub who: Key,
    pub time: u64,
    // whether the member's own page lists it
    pub listed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fold {
    pub threads: Vec<Thread>,
    // numbers the counter gave twice: shown as such, never as a thread
    pub disputed: Vec<u64>,
    pub labels: Vec<Label>,
    pub milestones: Vec<Milestone>,
    // 0 any member, 1 collaborators only, 2 members the owner follows, 3 closed
    pub posting: u8,
    pub guests: bool,
    // who may take part, once the owner said it way by way
    pub ways: Option<Ways>,
    pub blocked: Vec<Key>,
    // (name, encoded ruleset)
    pub rulesets: Vec<(Vec<u8>, Vec<u8>)>,
    // who starred it, each account once, by key: none who is blocked
    pub stars: Vec<Star>,
    // the highest number taken, by any record held
    pub last_number: u64,
    // every register's counted winner: (register, number, record)
    pub regs: Vec<(Reg, u64, Ref)>,
}

// the rung a register write needs, and whether the thread's author (or the
// target record's author) may write it anyway
#[allow(clippy::too_many_arguments)]
fn may_set(acc: &Access, r: Rung, who: &Key, f: Field, value: &[u8], thread_author: Option<&Key>, target_author: Option<&Key>, kind: Option<Kind>) -> bool {
    let own_thread = thread_author == Some(who);
    let own_target = target_author == Some(who);
    match f {
        Field::Title | Field::Body | Field::State => own_thread || r >= Rung::Comment,
        Field::Draft | Field::AutoMerge => kind == Some(Kind::Pull) && (own_thread || r >= Rung::Write),
        Field::Base => kind == Some(Kind::Pull) && (own_thread || r >= Rung::Write),
        // queueing is merging: never the author's by itself
        Field::Queue => kind == Some(Kind::Pull) && r >= Rung::Write,
        Field::Locked | Field::Milestone | Field::Label | Field::Assignee | Field::Reviewer => r >= Rung::Comment,
        Field::Pinned | Field::Dismissed => r >= Rung::Write,
        Field::Edit => own_target || r >= Rung::Write,
        Field::Hidden => match value.first() {
            Some(0) | Some(1) => r >= Rung::Write,
            // deleting: its author, or Manage; a whole thread only by Manage
            _ => (own_target && target_author.is_some()) || r >= Rung::Manage,
        },
        Field::Resolved => own_thread || own_target || r >= Rung::Write,
        Field::Reaction => acc.posts_as(r),
        // whoever may read it
        Field::Star => r >= Rung::Read,
        Field::LabelDef | Field::MilestoneDef => r >= Rung::Comment,
        Field::Posting | Field::Ways | Field::Block | Field::Ruleset => r >= Rung::Manage,
    }
}

// the threads are sorted by number once made
fn find_thread(ts: &[Thread], n: u64) -> Option<usize> {
    ts.binary_search_by_key(&n, |t| t.number).ok()
}

// The fold of every record held. A function of the set alone: the records
// are put in one order (by record) and repeats dropped before anything is
// decided.
pub fn fold(acc: &Access, records: &[Rec]) -> Fold {
    let mut recs: Vec<&Rec> = records.iter().collect();
    recs.sort_by_key(|a| a.at);
    recs.dedup_by(|a, b| a.at == b.at);
    let mut out = Fold::default();
    let ways = ways_of(acc, &recs);
    let people = |k: &Key| acc.rung(k) >= Rung::Comment;
    let mut made: std::collections::BTreeMap<u64, usize> = std::collections::BTreeMap::new();

    // the threads: each number's opening record, given once
    for r in &recs {
        if let Body::Open(o) = &r.body {
            if o.number > out.last_number {
                out.last_number = o.number;
            }
            if !acc.posts(&r.author) || ways.is_some_and(|w| !people(&r.author) && !w.opened(o.kind, o.number)) {
                continue;
            }
            match made.get(&o.number).copied() {
                None => {
                    made.insert(o.number, out.threads.len());
                    out.threads.push(Thread {
                    number: o.number,
                    kind: o.kind,
                    author: r.author,
                    opened: r.at,
                    time: r.time,
                    title: o.title.clone(),
                    body: o.body.clone(),
                    edited: false,
                    state: 0,
                    state_by: None,
                    draft: o.head.as_ref().is_some_and(|h| h.draft),
                    locked: 0,
                    pinned: false,
                    hidden: 0,
                    base: o.head.as_ref().map(|h| h.base.clone()).unwrap_or_default(),
                    head: o.head.clone(),
                    milestone: vec![],
                    labels: vec![],
                    assignees: vec![],
                    reviewers: vec![],
                    auto_merge: 0,
                    queued: None,
                    queued_heads: vec![],
                    revisions: vec![],
                    comments: vec![],
                    reviews: vec![],
                    merged: None,
                    updated: r.time,
                    })
                }
                Some(t) => {
                    // the same record written twice is one thread; another
                    // record with the number means the counter gave it twice
                    let same = out.threads[t].author == r.author
                        && out.threads[t].title == o.title
                        && out.threads[t].body == o.body
                        && out.threads[t].kind == o.kind
                        && out.threads[t].head == o.head;
                    if !same {
                        out.disputed.push(o.number);
                    }
                }
            }
        }
    }
    out.disputed.sort();
    out.disputed.dedup();
    out.threads.retain(|t| out.disputed.binary_search(&t.number).is_err());
    out.threads.sort_by_key(|t| t.number);
    for r in &recs {
        let n = r.body.thread();
        if n > out.last_number {
            out.last_number = n;
        }
    }

    // who wrote each record, for edits and deletions of one's own
    let author_of = |at: &Ref| -> Option<Key> {
        recs.binary_search_by(|x| x.at.cmp(at)).ok().map(|i| recs[i].author)
    };

    // a pull request's revisions: n counts while n - 1 does, the higher
    // record at each n; sorted once and walked, as registers are
    let mut revs: Vec<(usize, u64, Ref, &Rec)> = Vec::new();
    for r in &recs {
        if let Body::Revision { thread, n, .. } = &r.body {
            let Some(t) = find_thread(&out.threads, *thread) else { continue };
            let th = &out.threads[t];
            if th.kind == Kind::Pull && (r.author == th.author || acc.rung_at(&r.author, r.stamp.unwrap_or(acc.newest)) >= Rung::Write) {
                revs.push((t, *n, r.at, r));
            }
        }
    }
    revs.sort_by_key(|x| (x.0, x.1, x.2));
    let mut k = 0;
    while k < revs.len() {
        let t = revs[k].0;
        let mut level = 1u64;
        while k < revs.len() && revs[k].0 == t {
            // the last of this thread's revisions at `level`
            let mut last = None;
            while k < revs.len() && revs[k].0 == t && revs[k].1 == level {
                last = Some(revs[k].3);
                k += 1;
            }
            let Some(r) = last else { break };
            if let Body::Revision { n, head, base, patch, .. } = &r.body {
                out.threads[t].revisions.push(Revision { n: *n, at: r.at, author: r.author, time: r.time, head: head.clone(), base: base.clone(), patch: patch.clone() });
            }
            level += 1;
        }
        // past a gap: the rest of this thread's
        while k < revs.len() && revs[k].0 == t {
            k += 1;
        }
    }

    // comments, line comments, reviews and merges
    for r in &recs {
        let Some(t) = find_thread(&out.threads, r.body.thread()) else { continue };
        let revs = out.threads[t].revisions.len() as u64;
        let speaks = matches!(r.body, Body::Comment { .. } | Body::Line { .. } | Body::Review { .. });
        if speaks && ways.is_some_and(|w| !people(&r.author) && !w.at(speak(out.threads[t].kind), r.time)) {
            continue;
        }
        match &r.body {
            Body::Comment { text, .. } if acc.posts(&r.author) => {
                out.threads[t].comments.push(comment(r, text.clone(), None));
            }
            Body::Line { rev, at, reply, text, .. } if acc.posts(&r.author) && *rev <= revs => {
                out.threads[t].comments.push(comment(r, text.clone(), Some((*rev, at.clone(), *reply))));
            }
            Body::Review { rev, verdict, text, .. } if acc.posts(&r.author) && *rev <= revs && r.author != out.threads[t].author => {
                out.threads[t].reviews.push(Review {
                    at: r.at,
                    author: r.author,
                    time: r.time,
                    rev: *rev,
                    verdict: *verdict,
                    text: text.clone(),
                    edited: false,
                    dismissed: None,
                });
            }
            // judged where the Worker stamped it, as register writes are
            Body::Merged { rev, method, commit, .. } if acc.rung_at(&r.author, r.stamp.unwrap_or(acc.newest)) >= Rung::Write && *rev <= revs => {
                // merged once: the highest record of those held, as for a tie of tips
                let better = out.threads[t].merged.as_ref().is_none_or(|m| r.at > m.at);
                if better {
                    out.threads[t].merged = Some(Merged { at: r.at, by: r.author, time: r.time, rev: *rev, method: *method, commit: commit.clone() });
                }
            }
            _ => continue,
        }
        if r.time > out.threads[t].updated {
            out.threads[t].updated = r.time;
        }
    }

    for t in out.threads.iter_mut() {
        t.comments.sort_by_key(|c| c.at);
        t.reviews.sort_by_key(|v| v.at);
    }

    // registers: grouped, each folded by itself
    let mut regs: Vec<(Reg, &Rec, &Set)> = Vec::new();
    for r in &recs {
        if let Body::Set(s) = &r.body {
            regs.push((reg_of(r, s), r, s));
        }
    }
    regs.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.at.cmp(&b.1.at)));
    let mut i = 0;
    while i < regs.len() {
        let mut j = i;
        while j < regs.len() && regs[j].0 == regs[i].0 {
            j += 1;
        }
        let group = &regs[i..j];
        let reg = &group[0].0;
        let field = group[0].2.field;
        let thread = if reg.thread == 0 { None } else { find_thread(&out.threads, reg.thread) };
        let in_thread = reg.thread == 0 || thread.is_some();
        let thread_author = thread.map(|t| out.threads[t].author);
        let kind = thread.map(|t| out.threads[t].kind);
        let target_author = match field {
            Field::Edit | Field::Resolved | Field::Dismissed => ref_key(&reg.key).and_then(|k| author_of(&k)),
            Field::Hidden => {
                if reg.key.is_empty() {
                    None
                } else {
                    ref_key(&reg.key).and_then(|k| author_of(&k))
                }
            }
            _ => None,
        };
        let allowed: Vec<bool> = group
            .iter()
            .map(|(_, r, s)| {
                let rung = acc.rung_at(&r.author, r.stamp.unwrap_or(acc.newest));
                let late = field == Field::Reaction && ways.is_some_and(|w| !people(&r.author) && !w.at(Way::React, r.time));
                in_thread && !late && may_set(acc, rung, &r.author, field, &s.value, thread_author.as_ref(), target_author.as_ref(), kind)
            })
            .collect();
        let writes = counted(group, &allowed);
        if field == Field::Queue {
            if let Some(t) = thread {
                for ((_, _, s), (_, _, counted)) in group.iter().zip(&writes) {
                    if *counted && !s.value.is_empty() {
                        out.threads[t].queued_heads.push(s.value.clone());
                    }
                }
            }
        }
        if let Some(w) = register(&writes) {
            let (_, r, s) = group[w];
            out.regs.push((reg.clone(), s.seq, r.at));
            apply(&mut out, thread, field, &s.key, &s.value, r);
        }
        i = j;
    }

    // comments in their writers' order, then by record
    for t in out.threads.iter_mut() {
        t.comments.sort_by_key(|a| (a.time, a.at));
        t.reviews.sort_by_key(|a| (a.time, a.at));
        t.labels.sort();
        t.labels.dedup();
        t.assignees.sort();
        t.assignees.dedup();
        t.reviewers.sort();
        t.reviewers.dedup();
        for c in t.comments.iter_mut() {
            c.reactions.sort();
            for (_, who) in c.reactions.iter_mut() {
                who.sort();
                who.dedup();
            }
        }
        t.queued_heads.sort();
        t.queued_heads.dedup();
        if t.merged.is_some() {
            t.queued = None;
            t.state = 1;
        }
    }
    out.labels.sort_by(|a, b| a.name.cmp(&b.name));
    out.milestones.sort_by(|a, b| a.title.cmp(&b.title));
    out.blocked.sort();
    out.rulesets.sort();
    let blocked = std::mem::take(&mut out.blocked);
    out.stars.retain(|s| blocked.binary_search(&s.who).is_err());
    out.blocked = blocked;
    out.stars.sort_by_key(|s| s.who);
    out
}

impl Fold {
    // who may take part now: as the owner said way by way, else as Posting
    // says for all of them
    pub fn takes(&self) -> [u8; WAYS] {
        match (self.ways, self.posting) {
            (Some(w), _) => w.level,
            (None, 0) => [MEMBERS; WAYS],
            (None, 3) => [OFF; WAYS],
            (None, _) => [PEOPLE; WAYS],
        }
    }

    // `level` said now, at `since`, over what is held: the highest number is
    // an issue's or a pull request's that is here, never one that a record
    // merely mentions
    pub fn say(&self, level: [u8; WAYS], since: u64) -> Ways {
        let last = self.threads.last().map_or(0, |t| t.number).max(self.disputed.last().copied().unwrap_or(0));
        Ways { level, last, since }
    }
}

// A register's writes, each with whether it counts: each author's lowest
// MOST_WRITES allowed writes only (by number, then record), counted among
// allowed writes alone, so writes that are not allowed never push anyone's
// past it
fn counted(group: &[(Reg, &Rec, &Set)], allowed: &[bool]) -> Vec<(u64, Ref, bool)> {
    let mut mine: Vec<(Key, u64, Ref)> = group.iter().zip(allowed).filter(|(_, ok)| **ok).map(|((_, r, s), _)| (r.author, s.seq, r.at)).collect();
    mine.sort();
    let mut over: std::collections::BTreeSet<Ref> = std::collections::BTreeSet::new();
    let mut run = 0;
    for x in 0..mine.len() {
        run = if x > 0 && mine[x].0 == mine[x - 1].0 { run + 1 } else { 1 };
        if run > MOST_WRITES {
            over.insert(mine[x].2);
        }
    }
    group.iter().zip(allowed).map(|((_, r, s), ok)| (s.seq, r.at, *ok && !over.contains(&r.at))).collect()
}

// who may take part, read before anything it decides on; a private
// repository's people are its access record's, whatever this says. `recs`
// are in record order
fn ways_of(acc: &Access, recs: &[&Rec]) -> Option<Ways> {
    if !acc.public {
        return None;
    }
    let group: Vec<(Reg, &Rec, &Set)> = recs
        .iter()
        .filter_map(|r| match &r.body {
            Body::Set(s) if s.field == Field::Ways => Some((reg_of(r, s), *r, s)),
            _ => None,
        })
        .collect();
    let allowed: Vec<bool> = group
        .iter()
        .map(|(_, r, s)| may_set(acc, acc.rung_at(&r.author, r.stamp.unwrap_or(acc.newest)), &r.author, Field::Ways, &s.value, None, None, None))
        .collect();
    register(&counted(&group, &allowed)).and_then(|w| Ways::decode(&group[w].2.value))
}

fn comment(r: &Rec, text: Vec<u8>, line: Option<(u64, Option<Place>, Option<Ref>)>) -> Comment {
    Comment {
        at: r.at,
        author: r.author,
        time: r.time,
        text,
        edited: false,
        hidden: 0,
        line,
        resolved: false,
        reactions: vec![],
    }
}

fn on(v: &[u8]) -> bool {
    v.first() == Some(&1)
}

fn apply(out: &mut Fold, thread: Option<usize>, field: Field, key: &[u8], value: &[u8], r: &Rec) {
    if let Some(t) = thread {
        if r.time > out.threads[t].updated {
            out.threads[t].updated = r.time;
        }
        let th = &mut out.threads[t];
        match field {
            Field::Title => {
                th.title = value.to_vec();
                th.edited = true;
            }
            Field::Body => {
                th.body = value.to_vec();
                th.edited = true;
            }
            Field::State => {
                th.state = value[0];
                th.state_by = Some(r.author);
            }
            Field::Draft => th.draft = on(value),
            Field::Locked => th.locked = value[0],
            Field::Pinned => th.pinned = on(value),
            Field::Base => th.base = value.to_vec(),
            Field::Milestone => th.milestone = value.to_vec(),
            Field::AutoMerge => th.auto_merge = value[0],
            Field::Queue => th.queued = (!value.is_empty()).then(|| (value.to_vec(), r.time)),
            Field::Label => {
                if on(value) {
                    th.labels.push(key.to_vec());
                }
            }
            Field::Assignee | Field::Reviewer => {
                if on(value) {
                    let mut k = [0u8; 32];
                    k.copy_from_slice(key);
                    if field == Field::Assignee {
                        th.assignees.push(k);
                    } else {
                        th.reviewers.push(k);
                    }
                }
            }
            Field::Edit | Field::Hidden | Field::Resolved | Field::Dismissed | Field::Reaction => {
                let target = if field == Field::Reaction {
                    ref_key(&key[..key.len() - 1])
                } else {
                    ref_key(key)
                };
                if field == Field::Hidden && key.is_empty() {
                    th.hidden = value[0];
                    if value[0] == 2 {
                        th.body.clear();
                        th.title.clear();
                    }
                    return;
                }
                let Some(target) = target else { return };
                // comments and reviews are in record order while registers apply
                if let Ok(ci) = th.comments.binary_search_by_key(&target, |c| c.at) {
                    let c = &mut th.comments[ci];
                    match field {
                        Field::Edit => {
                            c.text = value.to_vec();
                            c.edited = true;
                        }
                        Field::Hidden => {
                            c.hidden = value[0];
                            if value[0] == 2 {
                                c.text.clear();
                            }
                        }
                        Field::Resolved => c.resolved = on(value),
                        Field::Reaction if on(value) => {
                            let e = key[key.len() - 1];
                            match c.reactions.iter_mut().find(|(x, _)| *x == e) {
                                Some((_, who)) => who.push(r.author),
                                None => c.reactions.push((e, vec![r.author])),
                            }
                        }
                        _ => {}
                    }
                }
                if let Ok(vi) = th.reviews.binary_search_by_key(&target, |v| v.at) {
                    let v = &mut th.reviews[vi];
                    match field {
                        Field::Edit => {
                            v.text = value.to_vec();
                            v.edited = true;
                        }
                        Field::Dismissed => v.dismissed = Some(value.to_vec()),
                        Field::Hidden if value[0] == 2 => v.text.clear(),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        return;
    }
    match field {
        Field::LabelDef => {
            if value.len() >= 3 {
                out.labels.push(Label { name: key.to_vec(), color: [value[0], value[1], value[2]], description: value[3..].to_vec() });
            }
        }
        Field::MilestoneDef => {
            if let Some((open, due, description)) = milestone(value) {
                out.milestones.push(Milestone { title: key.to_vec(), open, due, description });
            }
        }
        Field::Posting => {
            out.posting = value[0];
            out.guests = value[1] == 1;
        }
        Field::Ways => out.ways = Ways::decode(value),
        Field::Block => {
            if on(value) {
                let mut k = [0u8; 32];
                k.copy_from_slice(key);
                out.blocked.push(k);
            }
        }
        Field::Star if value[0] != 0 => out.stars.push(Star { who: r.author, time: r.time, listed: value[0] == 1 }),
        Field::Ruleset if !value.is_empty() => {
            out.rulesets.push((key.to_vec(), value.to_vec()));
        }
        _ => {}
    }
}

// The number the next write to a register takes: one past its value, so it
// counts as soon as it is held. None only past u64's end (never reached:
// counted numbers grow by one a write).
pub fn next_seq(f: &Fold, reg: &Reg) -> Option<u64> {
    let mut i = 0;
    while i < f.regs.len() {
        if f.regs[i].0 == *reg {
            return f.regs[i].1.checked_add(1);
        }
        i += 1;
    }
    Some(1)
}
