//! Commonty's own PDF library (docs/design/pdf.md).
//!
//! A PDF comes from outside and is hostile input: this crate is safe Rust
//! (no `unsafe`), keeps to the [`Limits`] it is given, never runs anything a
//! file carries (no scripts, no launching, no network) and can be stopped
//! (`Cancel`). A file that does not read whole reads as far as it can.
//!
//! Two readers of one model. The viewer reads a page and draws it; the
//! editor writes a file back. So the document is kept as it was read, not as
//! a tidied-up copy: every indirect object keeps the bytes it came from (its
//! `Span` in the file) and the revision that defined it, every revision keeps
//! its cross-reference section, trailer and `startxref`, and what lies
//! between and after them is kept too. An object nobody changed is written
//! back by copying its bytes; an object that was changed is written from its
//! [`Object`] value. The lexer (`lexer`) is public, to read the tokens of
//! any span again.
//!
//! The numbering is the file's: [`ObjId`] (number and generation) names an
//! indirect object, [`Document::size`] is the next number never used, and the
//! free list is in each revision's [`Revision::entries`].
#![forbid(unsafe_code)]

pub mod cancel;
mod bands;
mod cff;
pub mod cmap;
pub mod content;
pub mod crypt;
pub mod document;
pub mod encoding;
pub mod error;
mod fax;
pub mod filters;
pub mod font;
pub mod fonts;
pub mod function;
pub mod glyph;
pub mod image;
mod glyphnames;
mod jbig2;
mod jpx;
pub mod layers;
pub mod lexer;
pub mod links;
pub mod limits;
mod mq;
pub mod object;
pub mod page;
pub mod parse;
pub mod photo;
pub mod raster;
pub mod render;
pub mod text;
pub mod type1;
pub mod widths;
pub mod xref;

pub use cancel::Cancel;
pub use document::{Document, Header, Located, Location, Warning};
pub use error::Error;
pub use limits::Limits;
pub use links::{Goal, Heading, Link, Places};
pub use object::{Dict, Name, ObjId, Object, PdfString, Span, Stream, StreamData};
pub use xref::{Entry, Revision, RevisionKind};
pub use lexer::{Lexer, Token, TokenKind};
pub use page::{text_string, Page, PageTree};
pub use text::{Line, Mat, PageText, TextGlyph};
pub use parse::{Indirect, Parser};
pub use error::Result;
