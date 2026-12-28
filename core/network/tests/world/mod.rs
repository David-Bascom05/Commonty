// Real records for the tests: a users log, account chains and an access record
// from the users Worker's logic, the controller's placements, and the names
// key's guests ledger. Alice has a laptop and a tablet, Bob a laptop; both are
// in Acme.
#![allow(dead_code)]
use commonty_accounts::transport::Local;
use commonty_accounts::Users;
use commonty_accounts_core::access::Kind as AccessKind;
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_guests::Guests;
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use commonty_network::book::{self, Placement};
use commonty_network::kept::{self, Keeper, Ledger, Rec, Signers};
use commonty_network::netkey;
use commonty_network::records::Key;
use commonty_storage::account::{Account, Member};
use commonty_storage::keys::{GenKeys, Keys};
use commonty_transport::NodeKey;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

pub fn public(k: &SigningKey) -> Key {
    k.verifying_key().to_bytes()
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

pub fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

pub const CONTROLLER: u8 = 90;
pub const NAMES: u8 = 77;
pub const BOX1: u8 = 50;
pub const BOX2: u8 = 51;

pub struct Person {
    pub account: SigningKey,
    pub keys: Keys,
    pub devices: Vec<(&'static str, SigningKey)>,
    pub chain: Account,
}

impl Person {
    pub fn new(n: u8, devices: &[(&'static str, u8)]) -> Person {
        let keys = Keys::from_master([n; 32]);
        let devices: Vec<(&'static str, SigningKey)> = devices.iter().map(|(name, s)| (*name, key(*s))).collect();
        let mut chain = Account::new(keys.owner());
        chain
            .append(keys.signer(), 1, keys.recovery_public(), members(&devices), &GenKeys::from_secret([n; 32], &[2; 32]), None, &[])
            .unwrap();
        Person { account: key(n), keys, devices, chain }
    }

    pub fn id(&self) -> Key {
        public(&self.account)
    }

    pub fn device(&self) -> &SigningKey {
        &self.devices[0].1
    }

    // the chain again with these devices only: a revoke
    pub fn keep_only(&mut self, names: &[&str]) {
        self.devices.retain(|(n, _)| names.contains(n));
        let gen = self.chain.gen();
        self.chain
            .append(self.keys.signer(), gen + 1, self.keys.recovery_public(), members(&self.devices), &GenKeys::from_secret([3; 32], &[4; 32]), None, &[])
            .unwrap();
    }
}

pub fn members(d: &[(&'static str, SigningKey)]) -> Vec<Member> {
    d.iter().enumerate().map(|(i, (n, k))| Member { id: i as u64 + 1, name: n.to_string(), sign: public(k), seal: [5; 32] }).collect()
}

pub struct World {
    pub u: Users,
    pub local: Local,
    pub alice: Person,
    pub bob: Person,
    pub acme: Key,
    pub record: Key,
    pub signers: Signers,
}

impl World {
    pub fn new() -> World {
        let fleet = public(&key(200));
        let admins = vec![admin().public_key().to_openssh().unwrap()];
        let local = Local::new(Worker::new(fleet, admins.clone()));
        *local.now.lock().unwrap() = now();
        local.service.lock().unwrap().set_names_key(key(NAMES));
        let u = Users::new(Box::new(local.clone()), fleet, admins.clone());
        u.set_names_key(Some(public(&key(NAMES))));
        let alice = Person::new(1, &[("laptop", 21), ("tablet", 25)]);
        let bob = Person::new(2, &[("laptop", 22)]);
        let st = u.state().unwrap();
        let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(alice.id()), at: 0 });
        let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
        u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
        let a = u.sign_up(&alice.account, "alice", alice.keys.signer(), alice.device(), None).unwrap();
        u.invite(&a, alice.device(), &bob.id(), None, None).unwrap();
        u.sign_up(&bob.account, "bob", bob.keys.signer(), bob.device(), None).unwrap();
        let acme = u.found(&a, alice.device(), "acme").unwrap();
        let record = u.access_create(&a, alice.device(), &acme, AccessKind::Work).unwrap();
        let (_, next) = u.access_state(&record, &a, alice.device()).unwrap();
        u.access_change(&record, next, &a, alice.device(), &json!({"do": "add", "key": hex::encode(bob.id()), "role": "member"})).unwrap();
        let signers = Signers { owner: fleet, admins, names: public(&key(NAMES)), controller: public(&key(CONTROLLER)) };
        World { u, local, alice, bob, acme, record, signers }
    }

    pub fn log(&self) -> Vec<Vec<u8>> {
        kept::log_records(&self.u.records(), self.u.signed_head())
    }

    pub fn access(&self) -> Vec<Vec<u8>> {
        let c = self.u.access_read(&self.record, &self.alice.id(), self.alice.device()).unwrap();
        kept::access_pages(&self.record, &c.changes)
    }

    pub fn placement(&self, owner: &Key, name: &str, on: u8, until: u64) -> Vec<u8> {
        place(&key(CONTROLLER), owner, name, on, until)
    }

    pub fn all(&self) -> Vec<Vec<u8>> {
        let mut r = self.log();
        r.push(kept::chain_record(&self.alice.chain));
        r.push(kept::chain_record(&self.bob.chain));
        r.extend(self.access());
        r.push(kept::sign_guests(&key(NAMES), &Ledger::of(1, &Guests::default())).encode());
        r.push(self.placement(&self.alice.id(), "db", BOX1, now() + 3600));
        r.push(self.placement(&self.acme, "ci", BOX2, now() + 3600));
        r
    }

    pub fn keeper(&self) -> Keeper {
        Keeper::new(self.signers.clone(), None)
    }
}

pub fn place(by: &SigningKey, owner: &Key, name: &str, on: u8, until: u64) -> Vec<u8> {
    place_seq(by, owner, name, on, until, until, false)
}

pub fn place_seq(by: &SigningKey, owner: &Key, name: &str, on: u8, until: u64, seq: u64, gone: bool) -> Vec<u8> {
    let p = Placement {
        owner: hex::encode(owner),
        name: name.into(),
        kind: "computer".into(),
        carrier: hex::encode(public(&key(on))),
        thing: String::new(),
        until,
        seq,
        gone,
    };
    Rec::Placement(book::sign(by, &p)).encode()
}

pub fn nk(k: &SigningKey) -> NodeKey {
    NodeKey(public(k))
}

pub fn net_key(account: Key, device: &SigningKey, own: Option<&SigningKey>, number: u64) -> Vec<u8> {
    netkey::sign(account, public(device), |m| device.sign(m).to_bytes(), own, number).encode()
}
