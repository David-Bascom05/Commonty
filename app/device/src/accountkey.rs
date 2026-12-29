//! The account this device is signed in to, as the services ask for it:
//! its key and username, and its mail key published at the users service
use crate::device::Device;
use commonty_accounts_core::log::Key;
use commonty_storage::client::Client;

impl Device {
    pub fn account_key(&self) -> Result<Key, String> {
        self.bound()
            .filter(|b| !b.joining)
            .and_then(|b| b.key())
            .ok_or_else(|| "this device is not signed in to an account".into())
    }

    /// The account's mail key, published for the mail Worker's names table
    /// when the generation moved (at unlock, after a revoke). What fails is
    /// tried again after each sync
    pub fn publish_mail_key(&self, c: &Client) {
        // a guest has no mail (games.md, Guests)
        if self.bound().is_some_and(|b| b.guest) {
            return;
        }
        let Ok(account) = self.account_key() else {
            return;
        };
        let (gen, keys) = c.ring().current();
        let me = c.device_key();
        let r = self
            .users()
            .and_then(|u| u.publish_mail_key(&account, &crate::signin::Speak(me.as_ref()), gen, &keys.mail_public()));
        self.mail_key_due.store(r.is_err(), std::sync::atomic::Ordering::SeqCst);
        if let Err(e) = r {
            eprintln!("the mail key, not published: {e}");
        }
    }

    /// After a removal: published now, or else after the next sync
    pub(crate) fn mail_key_moved(&self) {
        self.mail_key_due.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = self.with_client(|c| {
            self.publish_mail_key(c);
            Ok(())
        });
    }

    pub(crate) fn publish_mail_key_due(&self) {
        if self.mail_key_due.load(std::sync::atomic::Ordering::SeqCst) {
            if let Ok(c) = self.read_copy() {
                self.publish_mail_key(&c);
            }
        }
    }

    /// The account's username, once this device is signed in
    pub fn username(&self) -> Result<String, String> {
        self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or_else(|| "not signed in".into())
    }
}
