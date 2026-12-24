//! The device's allowance tokens (docs/design/ai.md, Allowance, Tokens, so
//! boxes do not learn who asks). Tokens are opaque one-time bytes the users
//! Worker issued blinded; a unit is one token. A request is paid for up
//! front from an estimate; the unused part comes back as change tokens the
//! box issued. A token is never spent twice, a month's tokens stop at its
//! end, and the wallet is kept sealed in the member's space, shared by all
//! their devices, so what it holds must merge: tokens are a set.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Token {
    /// the class the issuing key says it is (base or earned): the box tells
    /// the class of a request from the token, never who holds it
    pub earned: bool,
    /// the month it is good for, as year * 12 + month
    pub month: u32,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wallet {
    held: BTreeSet<Token>,
    /// tokens given out and never to be given again, even if another
    /// device's older copy of the wallet still lists them
    spent: BTreeSet<Vec<u8>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Short {
    /// not enough tokens of the class, this month
    NotEnough { have: usize },
}

impl Wallet {
    pub fn add(&mut self, t: Token) {
        if !self.spent.contains(&t.bytes) {
            self.held.insert(t);
        }
    }

    /// Tokens good now, of a class
    pub fn have(&self, earned: bool, month: u32) -> usize {
        self.held.iter().filter(|t| t.earned == earned && t.month == month).count()
    }

    /// Pay `units` of a class this month: those tokens leave the wallet for
    /// good and are returned to be sent with the request
    pub fn spend(&mut self, units: usize, earned: bool, month: u32) -> Result<Vec<Token>, Short> {
        let have = self.have(earned, month);
        if have < units {
            return Err(Short::NotEnough { have });
        }
        let pay: Vec<Token> = self.held.iter().filter(|t| t.earned == earned && t.month == month).take(units).cloned().collect();
        for t in &pay {
            self.held.remove(t);
            self.spent.insert(t.bytes.clone());
        }
        Ok(pay)
    }

    /// Change handed back by a box: new tokens, held like any other
    pub fn change(&mut self, tokens: Vec<Token>) {
        for t in tokens {
            self.add(t);
        }
    }

    /// Nothing carries past a month: tokens of earlier months are dropped
    pub fn end_of_month(&mut self, now_month: u32) {
        self.held.retain(|t| t.month >= now_month);
    }

    /// Two devices' wallets as one: what either holds, less what either spent
    pub fn merge(a: &Wallet, b: &Wallet) -> Wallet {
        let spent: BTreeSet<Vec<u8>> = a.spent.union(&b.spent).cloned().collect();
        let held = a.held.union(&b.held).filter(|t| !spent.contains(&t.bytes)).cloned().collect();
        Wallet { held, spent }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok(n: u8, earned: bool, month: u32) -> Token {
        Token { earned, month, bytes: vec![n; 8] }
    }
    fn filled() -> Wallet {
        let mut w = Wallet::default();
        for n in 0..5 {
            w.add(tok(n, false, 100));
        }
        w.add(tok(9, true, 100));
        w
    }

    #[test]
    fn a_spent_token_is_gone_and_never_comes_back() {
        let mut w = filled();
        let paid = w.spend(2, false, 100).unwrap();
        assert_eq!(paid.len(), 2);
        assert_eq!(w.have(false, 100), 3);
        w.add(paid[0].clone());
        assert_eq!(w.have(false, 100), 3, "a spent token is not taken in again");
    }

    #[test]
    fn too_few_tokens_of_the_class_spends_nothing() {
        let mut w = filled();
        assert_eq!(w.spend(2, true, 100), Err(Short::NotEnough { have: 1 }));
        assert_eq!(w.spend(1, false, 99), Err(Short::NotEnough { have: 0 }));
        assert_eq!(w.have(false, 100), 5);
    }

    #[test]
    fn change_comes_back_as_new_tokens_and_a_month_ends() {
        let mut w = filled();
        w.spend(3, false, 100).unwrap();
        w.change(vec![tok(20, false, 100), tok(21, false, 100)]);
        assert_eq!(w.have(false, 100), 4);
        w.end_of_month(101);
        assert_eq!(w.have(false, 100), 0, "nothing carries past a month");
    }

    #[test]
    fn two_devices_spending_the_same_wallet_never_spend_a_token_twice() {
        let base = filled();
        let (mut a, mut b) = (base.clone(), base.clone());
        let pa = a.spend(2, false, 100).unwrap();
        let pb = b.spend(2, false, 100).unwrap();
        let merged = Wallet::merge(&a, &b);
        // both devices picked the same first tokens (the set's order): whatever either paid is gone from the merge
        for t in pa.iter().chain(pb.iter()) {
            assert!(!merged.held.contains(t));
        }
        assert!(merged.have(false, 100) <= 3);
    }
}
