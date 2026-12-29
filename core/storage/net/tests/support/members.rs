// A small fleet's records for the tests of what a box answers its owner:
// alice (laptop 21, phone 25) and bob (laptop 22), members both.
use commonty_accounts::{transport::Local, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_network::kept::{self, Signers};
use commonty_storage::account::{Account, Member};
use commonty_storage::keys::{GenKeys, Keys};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}
pub fn public(k: &SigningKey) -> [u8; 32] {
    k.verifying_key().to_bytes()
}
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}
pub fn members(d: &[(&str, u8)]) -> Vec<Member> {
    d.iter().enumerate().map(|(i, (n, k))| Member { id: i as u64 + 1, name: n.to_string(), sign: public(&key(*k)), seal: [5; 32] }).collect()
}

pub struct Person {
    pub n: u8,
    pub keys: Keys,
    pub chain: Account,
}

impl Person {
    pub fn new(n: u8, devices: &[(&str, u8)]) -> Person {
        let keys = Keys::from_master([n; 32]);
        let mut chain = Account::new(keys.owner());
        chain.append(keys.signer(), 1, keys.recovery_public(), members(devices), &GenKeys::from_secret([n; 32], &[2; 32]), None, &[]).unwrap();
        Person { n, keys, chain }
    }
    pub fn id(&self) -> [u8; 32] {
        public(&key(self.n))
    }
    pub fn only(&mut self, devices: &[(&str, u8)]) -> Vec<u8> {
        let gen = self.chain.gen();
        self.chain.append(self.keys.signer(), gen + 1, self.keys.recovery_public(), members(devices), &GenKeys::from_secret([3; 32], &[4; 32]), None, &[]).unwrap();
        kept::chain_record(&self.chain)
    }
}

pub struct World {
    pub alice: Person,
    pub bob: Person,
    pub signers: Signers,
    pub records: Vec<Vec<u8>>,
}

// alice (laptop 21, phone 25) and bob (laptop 22), members both
pub fn world() -> World {
    let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let fleet = public(&key(200));
    let admins = vec![admin.public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = now();
    local.service.lock().unwrap().set_names_key(key(77));
    let u = Users::new(Box::new(local.clone()), fleet, admins.clone());
    u.set_names_key(Some(public(&key(77))));
    let (alice, bob) = (Person::new(1, &[("laptop", 21), ("phone", 25)]), Person::new(2, &[("laptop", 22)]));
    let st = u.state().unwrap();
    let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(alice.id()), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let a = u.sign_up(&key(1), "alice", alice.keys.signer(), &key(21), None).unwrap();
    u.invite(&a, &key(21), &bob.id(), None, None).unwrap();
    u.sign_up(&key(2), "bob", bob.keys.signer(), &key(22), None).unwrap();
    u.state().unwrap();
    let mut records = kept::log_records(&u.records(), u.signed_head());
    records.extend([kept::chain_record(&alice.chain), kept::chain_record(&bob.chain)]);
    let signers = Signers { owner: fleet, admins, names: public(&key(77)), controller: public(&key(90)) };
    World { alice, bob, signers, records }
}
