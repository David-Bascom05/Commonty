//! One program at a time works on a device's folder. The other program here is
//! this test binary again, holding the folder until its input closes.

use commonty_storage::Client;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};

const HOLD: &str = "COMMONTY_TEST_HOLD";

// run by `another_program_on_the_folder_is_refused` in a process of its own
#[test]
fn the_other_program() {
    let Some(dir) = std::env::var_os(HOLD) else { return };
    let held = Client::open(dir.as_ref()).unwrap();
    println!("\nholding");
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
    drop(held);
}

fn other_program(dir: &std::path::Path) -> Child {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["the_other_program", "--exact", "--nocapture"])
        .env(HOLD, dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // left with the child: it writes its result there when it ends
    let out = BufReader::new(child.stdout.as_mut().unwrap());
    assert!(out.lines().any(|l| l.unwrap().ends_with("holding")), "it never opened the folder");
    child
}

#[test]
fn another_program_on_the_folder_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("device");
    drop(Client::init(&dir, "laptop").unwrap());

    let mut child = other_program(&dir);
    let refused = Client::open(&dir).err().expect("opened beside another program").to_string();
    assert!(refused.contains("in use by") && refused.contains(&format!("process {}", child.id())), "{refused}");

    // killed, with nothing of its own run on the way out
    child.kill().unwrap();
    child.wait().unwrap();
    Client::open(&dir).unwrap();
}

#[test]
fn one_program_may_open_its_folder_again() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("device");
    let first = Client::init(&dir, "laptop").unwrap();
    let second = Client::open(&dir).unwrap();
    drop(first);
    drop(second);
    let mut child = other_program(&dir);
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
}

// Another program is being started, slowly, when this one closes its folder
// and opens it again (a lock and an unlock of the app): it is not in its own way
#[cfg(unix)]
#[test]
fn a_program_being_started_is_in_nobodys_way() {
    use std::os::unix::process::CommandExt;
    let tmp = tempfile::tempdir().unwrap();
    let held = commonty_storage::folder::hold(tmp.path()).unwrap();
    let mut c = std::process::Command::new("true");
    // SAFETY: only waits, between fork and exec
    unsafe {
        c.pre_exec(|| {
            std::thread::sleep(std::time::Duration::from_millis(400));
            Ok(())
        });
    }
    let starting = std::thread::spawn(move || c.status().unwrap());
    std::thread::sleep(std::time::Duration::from_millis(150));
    drop(held);
    let again = commonty_storage::folder::hold(tmp.path());
    assert!(!starting.is_finished(), "the program had started already: nothing tested");
    assert!(again.is_ok(), "{:?}", again.err());
    starting.join().unwrap();
}

// A client that goes by a panic, or that was never whole, lets go as well
#[test]
fn a_panic_or_a_failed_opening_lets_the_folder_go() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("device");
    drop(Client::init(&dir, "laptop").unwrap());
    let opened = dir.clone();
    let panicked = std::panic::catch_unwind(move || {
        let _c = Client::open(&opened).unwrap();
        panic!("in the middle of its work");
    });
    assert!(panicked.is_err());
    let mut child = other_program(&dir);
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());

    let catalog = std::fs::read(dir.join("catalog")).unwrap();
    std::fs::write(dir.join("catalog"), b"not a catalog").unwrap();
    assert!(Client::open(&dir).is_err());
    std::fs::write(dir.join("catalog"), catalog).unwrap();
    let mut child = other_program(&dir);
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
}
