//! Shared content receipts and fresh head reads. The pinned names key is
//! mandatory; a transport cannot replace or omit a head with an old reply.
use crate::{Speaker, Users};
use commonty_accounts_core::{content::{Head, Operation}, log::Key};
use commonty_accounts_worker::content::{Namespace, Read, Receipt, Request, Version, View};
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
        let answer = self.raw("POST", "/v1/content/read", json!(read).to_string().as_bytes())?;
        let view: View = serde_json::from_value(answer).map_err(|e| e.to_string())?;
        view.verify(&self.owner(), &names, &read).map_err(|e| e.message())?;
        if let Some(receipt) = &view.receipt {
            self.check_content_policy(receipt, &names, account, by)?;
        }
        Ok(view.receipt)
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
        let answer = self.raw("POST", "/v1/content/commit", json!(request).to_string().as_bytes())?;
        let receipt: Receipt = serde_json::from_value(answer).map_err(|e| e.to_string())?;
        if receipt.request != request { return Err("the users service changed the content commit".into()); }
        receipt.verify(&self.owner(), &names).map_err(|e| e.message())?;
        self.check_content_policy(&receipt, &names, account, by)?;
        Ok(receipt)
    }

    fn check_content_policy(&self, receipt: &Receipt, names_key: &Key, account: &Key, by: &dyn Speaker) -> Result<(), String> {
        let (record, _, _) = receipt.request.namespace.parsed().map_err(|e| e.message())?;
        let chain = self.access_read(&record, account, by)?;
        receipt.verify_policy(&self.owner(), names_key, self.admins(), &self.records(), &chain.changes).map_err(|e| e.message())
    }
}

impl Users {
    /// A box checks this signed access history itself, then challenges the
    /// Worker for the current positions. The proof grants no authority beyond
    /// its signer's current account, way and namespace permissions.
    pub fn content_proof(&self, namespace: &Namespace, account: &Key, by: &dyn Speaker) -> Result<commonty_accounts_worker::content::Proof, String> {
        let (record, _, _) = namespace.parsed().map_err(|e| e.message())?;
        let chain = self.access_read(&record, account, by)?;
        let at = self.info()?["now"].as_u64().ok_or("the users service omitted its time")?;
        let mut nonce = [0; 32];
        getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
        let mut read = Read { namespace: namespace.clone(), account: hex::encode(account), by: hex::encode(by.public()), at,
            nonce: hex::encode(nonce), signature: String::new() };
        read.signature = hex::encode(by.sign(&read.bytes(&self.owner())));
        Ok(commonty_accounts_worker::content::Proof { read, names: self.records(), access: chain.changes })
    }
}
