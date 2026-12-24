// commonty-users-local invite: an empty fleet, served, whose printed code
// signs up its first member, as an app does it

use commonty_accounts::Users;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn the_printed_invite_signs_up_the_first_member() {
    let bin = env!("CARGO_BIN_EXE_commonty-users-local");
    let admin = String::from_utf8(Command::new(bin).arg("admin-key").output().unwrap().stdout).unwrap();
    let mut served = Command::new(bin).args(["invite", "127.0.0.1:0", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    writeln!(served.stdin.take().unwrap(), "{}", "07".repeat(32)).unwrap();
    let mut lines = BufReader::new(served.stdout.take().unwrap()).lines().map(Result::unwrap);
    let code = lines.next().unwrap().strip_prefix("Invite code: ").unwrap().to_string();
    let serving = lines.next().unwrap();
    let addr = serving.strip_prefix("serving the users log on ").unwrap().split(':').take(2).collect::<Vec<_>>().join(":");
    let users = Users::http(&format!("http://{addr}"), [5; 32], vec![admin.trim().to_string()]);
    let secret = commonty_accounts::codes::parse_invite_code(&code).unwrap();
    let held = users.hold(&ed25519_dalek::SigningKey::from_bytes(&[0; 32]), "nobody");
    // another key holds nothing: only the code's does
    assert!(held.is_err());
    let invite = commonty_accounts::codes::invite_key(&secret);
    users.hold(&invite, "david").unwrap();
    served.kill().unwrap();
    served.wait().unwrap();
}
