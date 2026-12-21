// Declared accounts (docs/design/accounts.md, Declared accounts): one test per
// threat the design lists, through the Worker and through a reader's replay.
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_core::signin::{Change, Step, Way, DEVICE};
use commonty_accounts_core::username::Name;
use commonty_accounts_worker::declared::NAMESPACE;
use commonty_accounts_worker::ownership::Record as Ownership;
use commonty_accounts_worker::service::{check_log, Service};
use commonty_accounts_worker::wire::{
    hold_bytes, request, root_bytes, signed_bytes, way_bytes, Act, Record, Sig, Signed, SSH_NAMESPACE,
};
use ed25519_dalek::{Signer, SigningKey};
use rand_core::OsRng;
use serde_json::{json, Value};
use ssh_key::{HashAlg, LineEnding, PrivateKey, SshSig};

fn signing(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i + 1; 32])
}
fn public(i: u8) -> Key {
    signing(i).verifying_key().to_bytes()
}
const OWNER: u8 = 0;
const FLEET: u8 = 200;
// the declared test account's key, and a member's
const TEST: u8 = 9;
const ANN: u8 = 1;
fn fleet() -> Key {
    public(FLEET)
}
fn release_key() -> PrivateKey {
    PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}
fn stranger_key() -> PrivateKey {
    PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[43; 32]))
}
fn admins() -> Vec<String> {
    vec![release_key().public_key().to_openssh().unwrap()]
}
fn name(s: &str) -> Name {
    Name::new(s.as_bytes()).unwrap()
}
fn names_act(signer: u8, seq: u64, action: Action) -> Act {
    Act::Names(Entry { signer: public(signer), seq, action, at: 0 })
}
fn signed(act: &Act, by: u8) -> Signed {
    let sig = signing(by).sign(&signed_bytes(&fleet(), act, &public(by))).to_bytes();
    request(act, &public(by), &Sig::Ed(sig))
}
fn register(account: u8, seq: u64, device: u8) -> Signed {
    let w = Way { key: public(device), kind: DEVICE };
    let act = Act::SignIn(Step { account: public(account), by: public(account), seq, change: Change::Register(public(account), w), proven: true, at: 0 });
    let mut s = signed(&act, account);
    s.proof = Some(hex::encode(signing(device).sign(&way_bytes(&fleet(), &public(account), &w)).to_bytes()));
    let _ = root_bytes;
    s
}

// fleet/accounts.json's text, as `commonty account declare` writes it
fn file(serial: u64, accounts: &[(&str, u8)]) -> String {
    let list: Vec<Value> = accounts
        .iter()
        .map(|(n, k)| json!({ "kind": "test", "name": n, "account": hex::encode(public(*k)), "storage": 1000 }))
        .collect();
    serde_json::to_string_pretty(&json!({ "fleet": hex::encode(fleet()), "serial": serial, "accounts": list })).unwrap() + "\n"
}

fn declare_with(text: &str, key: &PrivateKey, namespace: &str) -> Signed {
    let serial = serde_json::from_str::<Value>(text).unwrap()["serial"].as_u64().unwrap();
    let sig = SshSig::sign(key, namespace, HashAlg::Sha512, text.as_bytes()).unwrap();
    Signed {
        action: "declare".into(),
        signer: hex::encode(fleet()),
        seq: serial,
        ssh: Some(sig.to_pem(LineEnding::LF).unwrap()),
        declaration: Some(text.into()),
        ..Default::default()
    }
}
fn declare(text: &str) -> Signed {
    declare_with(text, &release_key(), NAMESPACE)
}

struct World {
    s: Service,
    now: u64,
    // what the object was told to forget
    deleted: Vec<String>,
}

impl World {
    fn new() -> World {
        World { s: Service::new(fleet(), admins()), now: 1000, deleted: Vec::new() }
    }
    fn post(&mut self, path: &str, body: Value) -> Result<Value, String> {
        let r = self.s.handle("POST", path, None, body.to_string().as_bytes(), self.now, &mut OsRng);
        self.deleted.extend(r.writes.delete.iter().cloned());
        if r.status == 200 { Ok(serde_json::from_str(&r.body).unwrap_or(Value::Null)) } else { Err(r.body) }
    }
    fn one(&mut self, s: Signed) -> Result<Value, String> {
        let path = format!("/v1/{}", s.action);
        self.post(&path, serde_json::to_value(s).unwrap())
    }
    fn hold(&mut self, invite: u8, n: &str) -> Result<Value, String> {
        let sig = signing(invite).sign(&hold_bytes(&fleet(), &public(invite), n.as_bytes()));
        self.post("/v1/hold", json!({ "invite": hex::encode(public(invite)), "name": n, "signature": hex::encode(sig.to_bytes()) }))
    }
    fn records(&self) -> Vec<Record> {
        self.s.records().to_vec()
    }
    // a reader's own replay of the whole log, as devices and boxes check it
    fn replayed(&self) -> commonty_accounts_worker::service::State {
        check_log(fleet(), &admins(), &self.records()).unwrap()
    }
}

fn refused(r: Result<Value, String>, why: &str) {
    match r {
        Err(body) => assert!(body.contains(why), "{body} is not {why}"),
        Ok(v) => panic!("taken, not refused with {why}: {v}"),
    }
}

// the fleet with its owner (first invite by the release key) and a member, ann
fn fleet_with_owner() -> World {
    let mut w = World::new();
    let first = Act::Names(Entry { signer: fleet(), seq: 1, action: Action::Invite(public(OWNER)), at: 0 });
    let sig = SshSig::sign(&release_key(), SSH_NAMESPACE, HashAlg::Sha512, &signed_bytes(&fleet(), &first, &fleet())).unwrap();
    w.one(request(&first, &fleet(), &Sig::Ssh(sig.to_pem(LineEnding::LF).unwrap()))).unwrap();
    w.one(signed(&names_act(OWNER, 1, Action::Claim(name("david"))), OWNER)).unwrap();
    w.one(register(OWNER, 1, 50)).unwrap();
    w.one(signed(&names_act(OWNER, 2, Action::Invite(public(ANN))), OWNER)).unwrap();
    w.one(signed(&names_act(ANN, 1, Action::Claim(name("ann"))), ANN)).unwrap();
    w
}

// the test account declared and signed up: claimed with no invite, one device
fn declared_in(w: &mut World) {
    w.one(declare(&file(1, &[("test-account", TEST)]))).unwrap();
    w.hold(TEST, "test-account").unwrap();
    w.one(signed(&names_act(TEST, 1, Action::Claim(name("test-account"))), TEST)).unwrap();
    w.one(register(TEST, 1, 60)).unwrap();
}

#[test]
fn a_declared_account_signs_up_without_an_invite_and_is_marked_for_every_reader() {
    let mut w = fleet_with_owner();
    declared_in(&mut w);
    let st = w.replayed();
    assert_eq!(st.declared_kind(&public(TEST)), Some("test"));
    assert_eq!(st.declared_kind(&public(ANN)), None);
    assert!(commonty_accounts_core::log::is_member(&st.names, &public(TEST)));
    assert!(!st.current_admin(&public(TEST)));
    // a key it never declared still needs an invite
    refused(w.one(signed(&names_act(7, 1, Action::Claim(name("bob"))), 7)), "NotInvited");
}

#[test]
fn a_forged_declaration_is_refused() {
    let mut w = fleet_with_owner();
    let text = file(1, &[("test-account", TEST)]);
    // by a key fleet.json does not trust
    refused(w.one(declare_with(&text, &stranger_key(), NAMESPACE)), "bad signature");
    // by the release key, but for the users log's own namespace (an invite's signature)
    refused(w.one(declare_with(&text, &release_key(), SSH_NAMESPACE)), "bad signature");
    // the text changed after signing
    let mut s = declare(&text);
    s.declaration = Some(text.replace("1000", "1000000"));
    refused(w.one(s), "bad signature");
    // for another fleet
    let other = text.replace(&hex::encode(fleet()), &hex::encode(public(77)));
    refused(w.one(declare(&other)), "malformed");
    // signed as a member's Ed25519 record instead
    let mut s = declare(&text);
    s.ssh = None;
    s.signature = hex::encode([0u8; 64]);
    refused(w.one(s), "malformed");
    assert!(w.replayed().declared.current.is_empty());
}

#[test]
fn a_replayed_or_older_declaration_is_refused() {
    let mut w = fleet_with_owner();
    let first = declare(&file(1, &[("test-account", TEST)]));
    w.one(first.clone()).unwrap();
    refused(w.one(first), "DeclaredReplayed");
    // the end of it, then the old file sent again to bring it back
    w.one(declare(&file(2, &[]))).unwrap();
    refused(w.one(declare(&file(1, &[("test-account", TEST)]))), "DeclaredReplayed");
}

#[test]
fn a_declaration_removed_then_added_again_does_not_come_back() {
    let mut w = fleet_with_owner();
    declared_in(&mut w);
    w.one(declare(&file(2, &[]))).unwrap();
    let st = w.replayed();
    assert!(commonty_accounts_core::log::is_removed(&st.names, &public(TEST)));
    // still shown as a test account, and its name stays held
    assert_eq!(st.declared_kind(&public(TEST)), Some("test"));
    // it acts no more
    refused(w.one(signed(&names_act(TEST, 2, Action::Heartbeat), 60)), "");
    // the same key again, at a newer serial
    refused(w.one(declare(&file(3, &[("test-account", TEST)]))), "DeclaredAgain");
    // the same name for a new key
    refused(w.one(declare(&file(3, &[("test-account", 11)]))), "DeclaredNameTaken");
}

#[test]
fn a_declaration_ended_before_sign_up_takes_its_way_in_away() {
    let mut w = fleet_with_owner();
    w.one(declare(&file(1, &[("test-account", TEST)]))).unwrap();
    w.one(declare(&file(2, &[]))).unwrap();
    assert!(!w.replayed().names.invited.contains(&public(TEST)));
    refused(w.one(signed(&names_act(TEST, 1, Action::Claim(name("test-account"))), TEST)), "refused");
    refused(w.hold(TEST, "test-account"), "refused");
}

#[test]
fn a_test_account_cannot_invite_become_admin_or_grow() {
    let mut w = fleet_with_owner();
    declared_in(&mut w);
    for (seq, action) in [
        (2, Action::Invite(public(20))),
        (2, Action::RequestInvite(public(20))),
        (2, Action::InviteGuest(public(20))),
        (2, Action::ProposeAdmin(public(ANN))),
        (2, Action::Rename(name("tester"))),
        (2, Action::Found(name("acme-test"), commonty_accounts_worker::wire::org_key(&fleet(), &public(TEST), 2, b"acme-test"))),
    ] {
        refused(w.one(signed(&names_act(TEST, seq, action.clone()), 60)), "Declared");
    }
    // nobody makes it an admin either, the owner included
    refused(w.one(signed(&names_act(OWNER, 3, Action::ProposeAdmin(public(TEST))), 50)), "DeclaredAccount");
    // the replay refuses the same records: a Worker that took one is caught
    let st = w.replayed();
    assert!(!st.current_admin(&public(TEST)));
}

#[test]
fn a_test_account_owns_no_box() {
    let mut w = fleet_with_owner();
    declared_in(&mut w);
    let st = w.replayed();
    let count = w.records().len() as u64;
    let box_key = public(90);
    let bytes = Ownership::bytes(&fleet(), &box_key, &public(TEST), &public(60), count);
    let rec = Ownership::from_signature(&fleet(), &box_key, &public(TEST), public(60), count, signing(60).sign(&bytes).to_bytes());
    let err = rec.check_current(&st, count, &fleet(), &box_key).unwrap_err();
    assert!(err.contains("declared"), "{err}");
}

#[test]
fn nobody_squats_a_declared_name() {
    let mut w = fleet_with_owner();
    w.one(signed(&names_act(OWNER, 3, Action::Invite(public(12))), 50)).unwrap();
    w.one(declare(&file(1, &[("test-account", TEST)]))).unwrap();
    // another invite neither holds nor claims it
    refused(w.hold(12, "test-account"), "HeldByOther");
    refused(w.one(signed(&names_act(12, 1, Action::Claim(name("test-account"))), 12)), "DeclaredName");
    // nor does a member rename to it, or found an organisation with it
    refused(w.one(signed(&names_act(ANN, 2, Action::Rename(name("test-account"))), ANN)), "DeclaredName");
    // the declared key takes only its own name
    refused(w.hold(TEST, "other-name"), "HeldByOther");
    refused(w.one(signed(&names_act(TEST, 1, Action::Claim(name("other-name"))), TEST)), "DeclaredName");
    // a name already someone's is never declared
    refused(w.one(declare(&file(2, &[("test-account", TEST), ("ann", 13)]))), "DeclaredNameTaken");
    // nor a key already in use
    refused(w.one(declare(&file(2, &[("test-account", TEST), ("fresh-name", ANN)]))), "DeclaredKeyInUse");
    // a name another invite holds for 30 minutes waits for the hold
    w.hold(12, "held-name").unwrap();
    refused(w.one(declare(&file(2, &[("test-account", TEST), ("held-name", 14)]))), "HeldByOther");
}

#[test]
fn a_declaration_before_the_owner_is_refused() {
    let mut w = World::new();
    refused(w.one(declare(&file(1, &[("test-account", TEST)]))), "DeclaredBeforeOwner");
}

#[test]
fn the_owner_removes_a_test_account_at_any_time() {
    let mut w = fleet_with_owner();
    declared_in(&mut w);
    w.one(signed(&names_act(OWNER, 3, Action::Remove(public(TEST))), 50)).unwrap();
    let st = w.replayed();
    assert!(commonty_accounts_core::log::is_removed(&st.names, &public(TEST)));
    // a later file that still lists it does not bring it back
    w.one(declare(&file(2, &[("test-account", TEST)]))).unwrap();
    assert!(commonty_accounts_core::log::is_removed(&w.replayed().names, &public(TEST)));
}

#[test]
fn a_declared_name_meets_todays_name_rule() {
    let mut w = fleet_with_owner();
    // a name posing as the system, as any claim's would be
    refused(w.one(declare(&file(1, &[("commonty-test", TEST)]))), "malformed");
    refused(w.one(declare(&file(1, &[("admin", TEST)]))), "malformed");
    w.one(declare(&file(1, &[("test-account", TEST)]))).unwrap();
}

#[test]
fn an_ended_declaration_takes_the_accounts_password_and_mail_key() {
    use base64::Engine;
    use commonty_accounts_core::signin::PASSWORD;
    use commonty_accounts_worker::{mailside::mail_key_bytes, password, wire::register_bytes};
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut w = fleet_with_owner();
    declared_in(&mut w);
    // a password, as the app's SetPassword registers it
    let pw = b"a test account's own password";
    let start = password::client_register_start(&mut OsRng, pw).unwrap();
    let sig = signing(60).sign(&register_bytes(&fleet(), &public(TEST), &public(60), 1, &start.message));
    let ans = w
        .post("/v1/password/register", json!({ "account": hex::encode(public(TEST)), "request": b64.encode(&start.message),
            "by": hex::encode(public(60)), "seq": 1, "signature": hex::encode(sig.to_bytes()) }))
        .unwrap();
    let (upload, _) = password::client_register_finish(&mut OsRng, &start.state, pw, &b64.decode(ans["response"].as_str().unwrap()).unwrap()).unwrap();
    let way = Way { key: public(70), kind: PASSWORD };
    let act = Act::SignIn(Step { account: public(TEST), by: public(60), seq: 2, change: Change::Add(way), proven: true, at: 0 });
    let mut add = signed(&act, 60);
    add.proof = Some(hex::encode(signing(70).sign(&way_bytes(&fleet(), &public(TEST), &way)).to_bytes()));
    w.post("/v1/batch", json!({ "entries": [add], "password": b64.encode(&upload), "password_cid": ans["cid"] })).unwrap();
    // and a mail key, as the app publishes at unlock
    let k = [9u8; 32];
    let sig = signing(60).sign(&mail_key_bytes(&fleet(), &public(TEST), &public(60), 1, 0, &k));
    w.post("/v1/mail-key", json!({ "account": hex::encode(public(TEST)), "gen": 0, "key": hex::encode(k),
        "by": hex::encode(public(60)), "seq": 1, "signature": hex::encode(sig.to_bytes()) })).unwrap();
    assert!(w.s.mail_key(&public(TEST)).is_some());
    // the declaration ends: both go, from memory and from storage
    w.deleted.clear();
    w.one(declare(&file(2, &[]))).unwrap();
    assert!(w.s.mail_key(&public(TEST)).is_none());
    let hexed = hex::encode(public(TEST));
    assert!(w.deleted.contains(&format!("p:{hexed}")), "password kept: {:?}", w.deleted);
    assert!(w.deleted.contains(&format!("x:{hexed}")), "mail key kept: {:?}", w.deleted);
    let login = password::client_login_start(&mut OsRng, pw).unwrap();
    assert!(w.post("/v1/password/login", json!({ "name": "test-account", "request": b64.encode(&login.message) })).is_err());
}
