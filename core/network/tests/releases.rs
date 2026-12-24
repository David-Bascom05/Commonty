// Records as a release wrote them (releases/, the history of converge.rs as
// that release's code encoded it) still read, are written back byte for byte,
// and a keeper takes them (docs/design/testing/network.md).

use commonty_network::kept::{Keeper, Rec, Refused, Signers};
use ed25519_dalek::SigningKey;
use std::collections::BTreeSet;

const RELEASES: [(&str, &str); 1] = [("v0.46", include_str!("releases/v0.46-records.json"))];
// just after the files were written: their placements last a while only
const AT: u64 = 1_798_083_700;

fn public(i: u8) -> [u8; 32] {
    SigningKey::from_bytes(&[i; 32]).verifying_key().to_bytes()
}

fn kind(r: &Rec) -> &'static str {
    match r {
        Rec::Log { .. } => "log",
        Rec::Head { .. } => "head",
        Rec::Chain { .. } => "chain",
        Rec::Access { .. } => "access",
        Rec::Guests { .. } => "guests",
        Rec::Invites { .. } => "invites",
        Rec::Placement(_) => "placement",
    }
}

#[test]
fn records_as_each_release_wrote_them_are_still_taken() {
    let admin = ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]));
    let signers = Signers { owner: public(200), admins: vec![admin.public_key().to_openssh().unwrap()], names: public(77), controller: public(90) };
    for (release, file) in RELEASES {
        let records: Vec<String> = serde_json::from_str(file).unwrap();
        let mut written = BTreeSet::new();
        for (i, r) in records.iter().enumerate() {
            let rec = Rec::decode(r.as_bytes()).unwrap_or_else(|| panic!("{release} record {i} does not read"));
            written.insert(kind(&rec));
            assert!(rec.encode() == r.as_bytes(), "{release} record {i} ({}) is written back differently", kind(&rec));
        }
        let keeper = Keeper::new(signers.clone(), None);
        let all: Vec<Vec<u8>> = records.iter().map(|r| r.clone().into_bytes()).collect();
        let (_, refused) = keeper.take(&all, AT);
        // one is out of date in the history itself: an account chain under a
        // recovery key that the log then replaces
        let forged = refused.iter().filter(|r| matches!(r, Refused::Forged)).count();
        assert!(forged == 1 && refused.len() <= 2, "{release}: {refused:?}");
        let held: BTreeSet<&str> = keeper.all().iter().map(|r| kind(&Rec::decode(r).unwrap())).collect();
        assert_eq!(held, written, "{release}: kinds of record held");
    }
}
