//! Asking a box about recovery contacts (contacts.rs is its half): the
//! person's device keeping a space there, and the contact's taking a share.
use crate::contacts::{put_body, AppOut, Ask, Holds, Kept, Shown, NAME};
use crate::remote::{RemoteStore, Route};
use crate::wire::{unhex32, Answer, Key, Op, Status};
use commonty_accounts_contacts::keep::{Has, ToBox};
use commonty_storage::boxes::{owner_prefix, PieceStore};
use commonty_storage::codec::Reader;
use commonty_storage::keys::KeySigner;
use commonty_storage::shared::Prefixed;
use std::io;
use std::sync::Arc;

/// Whoever carries a request to one box.
pub trait Calls {
    fn key(&self) -> Key;
    fn call(&self, op: Op, name: &str, a: u64, body: Vec<u8>) -> io::Result<Answer>;
}

impl Calls for RemoteStore {
    fn key(&self) -> Key {
        self.key
    }
    fn call(&self, op: Op, name: &str, a: u64, body: Vec<u8>) -> io::Result<Answer> {
        RemoteStore::call(self, op, name, a, 0, body)
    }
}

/// One of the person's boxes, about their space `storage`.
pub struct At<'a> {
    pub to: &'a dyn Calls,
    pub storage: Key,
}

fn said(a: Answer) -> Result<Vec<u8>, String> {
    if a.status == Status::Ok {
        Ok(a.body)
    } else {
        Err(String::from_utf8_lossy(&a.body).into_owned())
    }
}

impl At<'_> {
    fn ask(&self, what: Ask, body: Vec<u8>) -> Result<Answer, String> {
        self.to.call(Op::Contact, &format!("{}{NAME}", owner_prefix(&self.storage)), what as u64, body).map_err(|e| e.to_string())
    }

    /// A "no", a close or an end, as it was signed for the log (its JSON).
    pub fn told(&self, step: &[u8]) -> Result<(), String> {
        said(self.ask(Ask::Told, step.to_vec())?).map(|_| ())
    }

    /// The contact's device takes what this box gives of an app.
    pub fn take(&self, app: &str, shown: &Shown) -> Result<Kept, String> {
        let body = serde_json::json!({ "app": app, "shown": shown }).to_string().into_bytes();
        let b = said(self.ask(Ask::Take, body)?)?;
        let mut r = Reader::new(&b);
        let k = Kept::read(&mut r)?;
        if !r.done() {
            return Err("bytes after a share".into());
        }
        Ok(k)
    }
}

impl ToBox for At<'_> {
    fn key(&self) -> Key {
        self.to.key()
    }

    fn has(&self, app: &str) -> Result<Option<Has>, String> {
        let all: Vec<Holds> = serde_json::from_slice(&said(self.ask(Ask::Holds, vec![])?)?).map_err(|e| e.to_string())?;
        let Some(h) = all.into_iter().find(|h| h.app == app) else { return Ok(None) };
        let order = h.order.map(|o| unhex32(&o).ok_or("an odd answer")).transpose()?;
        Ok(Some(Has { naming: h.naming, number: h.number, order }))
    }

    fn deal(&self, d: &Kept, lists: &[Vec<u8>]) -> Result<(), String> {
        // most of the lists are there already, and they are the bulk of it
        let a = self.ask(Ask::Put, put_body(d, &[]))?;
        let a = if a.status == Status::NotFound { self.ask(Ask::Put, put_body(d, lists))? } else { a };
        said(a).map(|_| ())
    }

    fn out(&self, app: &str, naming: u64, number: u64) -> Result<(), String> {
        let body = serde_json::to_vec(&AppOut { app: app.into(), naming, number }).map_err(|e| e.to_string())?;
        said(self.ask(Ask::Out, body)?).map(|_| ())
    }
}

/// A member's box as their contact's device reaches it: never through the
/// Cloudflare relay, which is for a person's own boxes.
pub fn reach(signer: Arc<dyn KeySigner>, b: &crate::copies::Reached, link: Option<&Arc<crate::link::Link>>) -> Option<RemoteStore> {
    let routes: Vec<Route> = b.routes.iter().filter(|r| !matches!(r, Route::Relay(_))).cloned().collect();
    if routes.is_empty() {
        return None;
    }
    let s = RemoteStore::new(b.key, signer, routes);
    Some(match link {
        Some(l) => s.with_link(l.clone()),
        None => s,
    })
}

/// That box as the store the person's listed files are read from.
pub fn files(store: Arc<dyn PieceStore>, storage: &Key) -> Arc<dyn PieceStore> {
    Arc::new(Prefixed::new(store, owner_prefix(storage)))
}
