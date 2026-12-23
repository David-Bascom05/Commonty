//! The users Worker's own logic in this process, for tests (and the
//! end-to-end tests that run headless). Apart from the client crate
//! (commonty-accounts), which talks to the service and needs none of it.

#![forbid(unsafe_code)]

use commonty_accounts::transport::{Answer, Transport};
use commonty_accounts_worker::service::Service;
use std::sync::{Arc, Mutex};

// The Worker's logic in this process, with a clock the caller moves.
#[derive(Clone)]
pub struct Local {
    pub service: Arc<Mutex<Service>>,
    pub now: Arc<Mutex<u64>>,
    stored: Arc<Mutex<std::collections::BTreeMap<String, String>>>,
}

impl Local {
    pub fn new(service: Service) -> Local {
        Local {
            service: Arc::new(Mutex::new(service)),
            now: Arc::new(Mutex::new(1_000_000)),
            stored: Default::default(),
        }
    }

    pub fn advance(&self, secs: u64) {
        *self.now.lock().unwrap_or_else(|e| e.into_inner()) += secs;
    }
}

impl Transport for Local {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        let (path, query) = match path.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (path, None),
        };
        let now = *self.now.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = self.service.lock().unwrap_or_else(|e| e.into_inner());
        let mut stored = self.stored.lock().unwrap_or_else(|e| e.into_inner());
        let mut tries = 0;
        let r = loop {
            let r = s.handle(method, path, query, body, now, &mut rand_core::OsRng);
            if r.need.is_empty() && r.list.is_none() { break r; }
            if tries >= 3 { return Err("local authority lazy load did not converge".into()); }
            tries += 1;
            for key in &r.need { s.supply(key, stored.get(key).cloned()); }
            // the guests' rows come with their values, as the Worker's glue reads them
            if r.list.as_deref() == Some(commonty_accounts_wire::guestbook::ROWS) {
                s.guestbook_rows(stored.iter().filter(|(k, _)| k.starts_with(commonty_accounts_wire::guestbook::ROWS)).map(|(k, v)| (k.clone(), v.clone())).collect());
            } else if let Some(prefix) = &r.list { s.supply_list(prefix, stored.keys().filter(|k| k.starts_with(prefix)).cloned().collect()); }
        };
        for (key, value) in &r.writes.put { stored.insert(key.clone(), value.clone()); }
        for key in &r.writes.delete { stored.remove(key); }
        Ok(Answer {
            status: r.status,
            body: r.body.into_bytes(),
        })
    }
}
