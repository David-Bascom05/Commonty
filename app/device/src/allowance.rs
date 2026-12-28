//! Allowance tokens on this device (docs/design/addresses.md, Copies across
//! homes): the account's month, asked for once, kept beside the device's
//! settings, and handed out with a placement of a copy on a box that is not
//! the member's own (commonty_accounts::tokens).
use crate::device::Device;
use commonty_accounts::tokens::Wallet;

struct Way(std::sync::Arc<dyn commonty_storage::keys::DeviceKey>);

impl commonty_accounts::Speaker for Way {
    fn public(&self) -> [u8; 32] {
        self.0.public()
    }
    fn sign(&self, bytes: &[u8]) -> [u8; 64] {
        self.0.sign(bytes)
    }
}

impl Device {
    fn wallet(&self) -> Result<Wallet, String> {
        Wallet::at(self.dir.join("allowance-tokens.json"), &commonty_accounts_worker::allowance::ALLOWANCE)
    }

    /// `n` of this month's tokens, the month asked for first when this
    /// device holds none for it; fewer when the month's are used up.
    /// `witness`: the month's key as a box of the fleet read it (a box's
    /// answer), which the users Worker's key must be
    pub fn take_tokens(&self, n: usize, witness: &[u8; 32]) -> Result<Vec<String>, String> {
        let wallet = self.wallet()?;
        if wallet.left() < n {
            let users = self.users()?;
            let account = self.account_key()?;
            let device = self.with_client(|c| Ok(c.device_key()))?;
            wallet.refill(&users, &account, &Way(device), witness)?;
        }
        Ok(wallet.take_tokens(n))
    }
}
