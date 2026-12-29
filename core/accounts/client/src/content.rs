//! Shared content receipts and fresh head reads. The pinned names key is
//! mandatory; a transport cannot replace or omit a head with an old reply.
use crate::{Speaker, Users};
use commonty_accounts_core::{content::{Head, Operation}, log::Key};
use commonty_accounts_worker::content::{Gate, GateQuery, Namespace, Read, ReaderPost, Receipt, RefsPost, Request, Ticket, TicketAsk, Version, View};
use serde_json::json;

impl Users {
    pub fn content_read(&self, namespace: &Namespace, account: &Key, by: &dyn Speaker) -> Result<Option<Receipt>, String> {
        let (record, _, _) = namespace.parsed().map_err(|e| e.message())?;
        self.access_read(&record, account, by)?;
        let names = self.names_key.lock().unwrap_or_else(|e| e.into_inner())
            .ok_or("the fleet has no pinned users names key")?;
        let at = self.info()?["now"].as_u64().ok_or("the users service omitted its time")?;
        let mut nonce = [0; 32];
        getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
        let mut read = Read { namespace: namespace.clone(), account: hex::encode(account), by: hex::encode(by.public()), at,
            nonce: hex::encode(nonce), signature: String::new() };
        read.signature = hex::encode(by.sign(&read.bytes(&self.owner())));
        let slot = namespace.storage_key().map_err(|e| e.message())?;
        let began = self.content_at(&slot);
        let answer = self.raw("POST", "/v1/content/read", json!(read).to_string().as_bytes())?;
        let view: View = serde_json::from_value(answer).map_err(|e| e.to_string())?;
        view.verify(&self.owner(), &names, &read).map_err(|e| e.message())?;
        if let Some(receipt) = &view.receipt {
            self.check_content_policy(receipt, &names, account, by)?;
            self.note_content(std::slice::from_ref(receipt), Some(began.as_ref()))?;
        } else if began.is_some() {
            return Err("the users service omitted a shared head already seen".into());
        }
        // late, where another reading brought a newer one meanwhile: that one
        let now = self.content_at(&slot);
        if let Some(newer) = now.as_ref().filter(|n| view.receipt.as_ref() != Some(n)) {
            self.check_content_policy(newer, &names, account, by)?;
        }
        Ok(now)
    }

    /// Commit an already sealed manifest. The caller must durably store its
    /// blobs before this call; a failed CAS leaves them as recoverable orphans.
    /// The explicit positions come from the same checked state as its MLS key.
    #[allow(clippy::too_many_arguments)]
    pub fn content_commit(&self, namespace: &Namespace, account: &Key, by: &dyn Speaker, previous: &Key,
        head: &Head, operation: Operation) -> Result<Receipt, String> {
        let names = self.names_key.lock().unwrap_or_else(|e| e.into_inner())
            .ok_or("the fleet has no pinned users names key")?;
        let at = self.info()?["now"].as_u64().ok_or("the users service omitted its time")?;
        let mut request = Request { namespace: namespace.clone(), account: hex::encode(account), by: hex::encode(by.public()), at,
            previous: hex::encode(previous), operation: match operation { Operation::Edit => "edit", Operation::Reseal => "reseal", Operation::Delete => "delete" }.into(),
            version: Version::from_head(head), signature: String::new() };
        request.signature = hex::encode(by.sign(&request.bytes(&self.owner())));
        let began = self.content_at(&namespace.storage_key().map_err(|e| e.message())?);
        let answer = self.raw("POST", "/v1/content/commit", json!(request).to_string().as_bytes())?;
        let receipt: Receipt = serde_json::from_value(answer).map_err(|e| e.to_string())?;
        if receipt.request != request { return Err("the users service changed the content commit".into()); }
        receipt.verify(&self.owner(), &names).map_err(|e| e.message())?;
        self.check_content_policy(&receipt, &names, account, by)?;
        self.note_content(std::slice::from_ref(&receipt), Some(began.as_ref()))?;
        Ok(receipt)
    }

    /// The pinned names key, for checks a device makes itself.
    pub fn pinned_names_key(&self) -> Result<Key, String> {
        self.names_key.lock().unwrap_or_else(|e| e.into_inner()).ok_or_else(|| "the fleet has no pinned users names key".into())
    }

    fn check_content_policy(&self, receipt: &Receipt, names_key: &Key, account: &Key, by: &dyn Speaker) -> Result<(), String> {
        let (record, _, _) = receipt.request.namespace.parsed().map_err(|e| e.message())?;
        let chain = self.access_read(&record, account, by)?;
        receipt.verify_policy(&self.owner(), names_key, self.admins(), &self.records(), &chain.changes).map_err(|e| e.message())
    }
}

impl Users {
    pub fn content_seen(&self) -> Vec<Receipt> {
        self.content_seen.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect()
    }
    /// Persisted receipts pin observed positions across restart. Larger gaps
    /// rely on the ordering authority; this does not claim a Merkle consistency
    /// proof for every intervening version.
    pub fn remember_content(&self, receipts: &[Receipt]) -> Result<(), String> {
        self.note_content(receipts, None)
    }
    fn content_at(&self, slot: &str) -> Option<Receipt> {
        self.content_seen.lock().unwrap_or_else(|e| e.into_inner()).get(slot).cloned()
    }
    // `asked`: for an answer of the service, the head known as it was asked.
    // An answer older than that is refused; one older only than what another
    // reading brought meanwhile is late, and the newer one stays
    fn note_content(&self, receipts: &[Receipt], asked: Option<Option<&Receipt>>) -> Result<(), String> {
        let names_key = self.names_key.lock().unwrap_or_else(|e| e.into_inner()).ok_or("the fleet has no pinned users names key")?;
        let mut seen = self.content_seen.lock().unwrap_or_else(|e| e.into_inner());
        for receipt in receipts {
            receipt.verify(&self.owner(), &names_key).map_err(|e| e.message())?;
            let key = receipt.request.namespace.storage_key().map_err(|e| e.message())?;
            if let Some(old) = seen.get(&key) {
                if receipt.request.version.sequence < old.request.version.sequence {
                    if let Some(began) = asked {
                        if let Some(began) = began { follows(began, receipt)?; }
                        follows(receipt, old)?;
                    }
                    continue;
                }
                follows(old, receipt)?;
            }
            seen.insert(key, receipt.clone());
        }
        Ok(())
    }
}

// Whether `next` can stand after `old` in one history, or is it
fn follows(old: &Receipt, next: &Receipt) -> Result<(), String> {
    let (before, after) = (&old.request.version, &next.request.version);
    if after.sequence < before.sequence || (after.sequence == before.sequence && next != old)
        || (before.sequence.checked_add(1) == Some(after.sequence) && next.request.previous != before.ciphertext) {
        return Err("the users service's shared content head rolled back or forked".into());
    }
    // nor may its epoch, generation or policy positions go back
    let (b, n) = (before.parsed().map_err(|e| e.message())?, after.parsed().map_err(|e| e.message())?);
    if !commonty_accounts_core::content::monotone(&b, &n) {
        return Err("the users service's shared content key epoch rolled back".into());
    }
    Ok(())
}

impl Users {
    /// The Worker's current word on a namespace, as a box sees it: its reader
    /// key, epoch and whether it was deleted. Signed for this challenge.
    pub fn content_gate(&self, namespace: &Namespace) -> Result<Gate, String> {
        let mut nonce = [0; 32];
        getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
        self.content_gate_challenge(namespace,&nonce)
    }

    /// Preserve the authority-generated challenge for independent retention admission.
    pub fn content_gate_challenge(&self,namespace:&Namespace,nonce:&[u8;32])->Result<Gate,String> {
        let names=self.names_key.lock().unwrap_or_else(|e|e.into_inner()).ok_or("the fleet has no pinned users names key")?;
        let query = GateQuery { namespace: namespace.clone(), challenge: hex::encode(nonce), object: None };
        let answer = self.raw("POST", "/v1/content/gate", json!(query).to_string().as_bytes())?;
        let gate: Gate = serde_json::from_value(answer).map_err(|e| e.to_string())?;
        let now = self.info()?["now"].as_u64().ok_or("the users service omitted its time")?;
        gate.verify(&self.owner(), &names, &query, now).map_err(|e| e.message())?;
        Ok(gate)
    }

    /// Name the reader key made from the current content key (shared-content.md,
    /// Who reads and writes): boxes take reads signed with it and nothing else.
    #[allow(clippy::too_many_arguments)]
    pub fn content_reader(&self, namespace: &Namespace, account: &Key, by: &dyn Speaker, keyset: &[u8], epoch: u64,
        generation: u64, members: &[Key], reader: &dyn Speaker) -> Result<(), String> {
        let at = self.info()?["now"].as_u64().ok_or("the users service omitted its time")?;
        let mut post = ReaderPost { namespace: namespace.clone(), account: hex::encode(account), by: hex::encode(by.public()), at,
            keyset: hex::encode(keyset), epoch, generation, reader: hex::encode(reader.public()), members: members.iter().map(hex::encode).collect(), proof: String::new(), signature: String::new() };
        post.proof = hex::encode(reader.sign(&post.proof_bytes(&self.owner())));
        post.signature = hex::encode(by.sign(&post.bytes(&self.owner())));
        self.raw("POST", "/v1/content/reader", json!(post).to_string().as_bytes())?;
        Ok(())
    }

    /// The objects (bundles) of this account's own personal space that a
    /// namespace it writes (an album) points at: the namespace's readers may
    /// read exactly these at a box, until a later call leaves one out
    /// (shared-content.md, Who reads and writes, rule 8). Returns the
    /// storage name they are granted in.
    pub fn content_refs(&self, namespace: &Namespace, account: &Key, by: &dyn Speaker, objects: &[Key]) -> Result<Key, String> {
        let at = self.info()?["now"].as_u64().ok_or("the users service omitted its time")?;
        let mut post = RefsPost { namespace: namespace.clone(), account: hex::encode(account), by: hex::encode(by.public()), at,
            objects: objects.iter().map(hex::encode).collect(), signature: String::new() };
        post.signature = hex::encode(by.sign(&post.bytes(&self.owner())));
        let answer = self.raw("POST", "/v1/content/refs", json!(post).to_string().as_bytes())?;
        let storage = answer["storage"].as_str().ok_or("the users service did not say where the references are")?;
        hex::decode(storage).ok().and_then(|b| b.try_into().ok()).ok_or_else(|| "a malformed storage name".into())
    }

    /// A write ticket for the boxes: the Worker checks this account's rung;
    /// the ticket names nobody.
    pub fn content_ticket(&self, namespace: &Namespace, account: &Key, by: &dyn Speaker, delete: bool, key: &Key, to: &Key) -> Result<Ticket, String> {
        let names = self.names_key.lock().unwrap_or_else(|e| e.into_inner())
            .ok_or("the fleet has no pinned users names key")?;
        let at = self.info()?["now"].as_u64().ok_or("the users service omitted its time")?;
        let mut nonce = [0; 32];
        getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
        let mut ask = TicketAsk { namespace: namespace.clone(), account: hex::encode(account), by: hex::encode(by.public()), at,
            delete, key: hex::encode(key), to: hex::encode(to), nonce: hex::encode(nonce), signature: String::new() };
        ask.signature = hex::encode(by.sign(&ask.bytes(&self.owner())));
        let answer = self.raw("POST", "/v1/content/ticket", json!(ask).to_string().as_bytes())?;
        let ticket: Ticket = serde_json::from_value(answer).map_err(|e| e.to_string())?;
        ticket.verify(&self.owner(), &names).map_err(|e| e.message())?;
        if ticket.namespace != *namespace || ticket.nonce != ask.nonce || ticket.delete != delete
            || ticket.key != ask.key || ticket.to != ask.to { return Err("the users service changed the ticket".into()); }
        Ok(ticket)
    }
}

impl Users {
    /// Discover only namespaces this account can read. Service-wide readers
    /// receive a bounded, attested page at a time; narrower readers enumerate
    /// their checked grant keysets without learning other namespace IDs.
    pub fn content_namespaces(&self, record: &Key, service: commonty_accounts_core::access::Service,
        account: &Key, by: &dyn Speaker) -> Result<Vec<Namespace>, String> {
        use commonty_accounts_core::access::{self, Rung, Where};
        use commonty_accounts_worker::{content::{List, Listing}, orgs::service_name};
        let chain = self.access_read(record, account, by)?;
        let namespace = |thing: Key| Namespace { record: hex::encode(record), service: service_name(service).into(), thing: hex::encode(thing) };
        if !access::allows(&chain.access, account, &Where::Service(service), Rung::Read) {
            return self.live_namespaces(access::keys_for(&chain.access, account).into_iter().filter_map(|set| match set.at {
                Where::Thing(s, thing) if access::same_service(s, service) => Some(namespace(thing)),
                _ => None,
            }).collect(), account, by);
        }
        let names = self.names_key.lock().unwrap_or_else(|e| e.into_inner()).ok_or("the fleet has no pinned users names key")?;
        let mut namespaces = Vec::new();
        let mut page = 0u64;
        loop {
            let at = self.info()?["now"].as_u64().ok_or("the users service omitted its time")?;
            let mut nonce = [0;32];
            getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
            let mut read = Read { namespace: namespace([0;32]), account: hex::encode(account), by: hex::encode(by.public()), at,
                nonce: hex::encode(nonce), signature: String::new() };
            read.signature = hex::encode(by.sign(&read.bytes(&self.owner())));
            let query = List { read, page };
            let answer = self.raw("POST", "/v1/content/list", json!(query).to_string().as_bytes())?;
            let listing: Listing = serde_json::from_value(answer).map_err(|e| e.to_string())?;
            listing.verify(&self.owner(), &names, &query).map_err(|e| e.message())?;
            for thing in listing.things {
                namespaces.push(namespace(crate::users::hex32(&thing)?));
            }
            if !listing.more { break; }
            page = page.checked_add(1).ok_or("shared namespace index exhausted")?;
        }
        self.live_namespaces(namespaces, account, by)
    }
    fn live_namespaces(&self, namespaces: Vec<Namespace>, account: &Key, by: &dyn Speaker) -> Result<Vec<Namespace>, String> {
        let mut live = Vec::new();
        for namespace in namespaces {
            if self.content_read(&namespace, account, by)?.is_some_and(|receipt| !receipt.request.version.deleted) { live.push(namespace); }
        }
        Ok(live)
    }
}
