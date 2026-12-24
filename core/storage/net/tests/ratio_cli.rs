//! What `commonty-storage ratio` says of the old pieces
use std::path::Path;
use std::process::Command;

fn run(dir: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_commonty-storage"))
        .env("COMMONTY_STORAGE_DIR", dir).args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

// To fewer pieces it names each device they wait for; to more, with no other
// device, or once that one is retired, it says nothing of them
#[test]
fn ratio_names_the_devices_the_old_pieces_wait_for() {
    let tmp = tempfile::tempdir().unwrap();
    let (laptop, phone) = (tmp.path().join("laptop"), tmp.path().join("phone"));
    let file = tmp.path().join("f");
    std::fs::write(&file, vec![7; 100_000]).unwrap();
    let boxes: Vec<String> = (0..3).map(|i| tmp.path().join(format!("box{i}")).to_str().unwrap().to_string()).collect();
    run(&laptop, &["init", "--name", "laptop"]);
    for (i, b) in boxes.iter().enumerate() {
        run(&laptop, &["boxes", "add", b, "--region", "r", "--home", &format!("h{i}")]);
    }
    run(&laptop, &["put", file.to_str().unwrap()]);
    run(&laptop, &["sync"]);
    let stay = "The old pieces stay on the boxes until each of these devices has synced, or is retired: ";
    let alone = run(&laptop, &["ratio", "/", "1", "1"]);
    assert!(alone.contains("/ is now 1+1; 1 bundle(s) re-encoded") && !alone.contains(stay), "{alone}");

    let asked = run(&phone, &["devices", "request", "--name", "phone", "--box", &boxes[0]]);
    let code = asked.split_whitespace().skip_while(|w| *w != "approve").nth(1).unwrap();
    run(&laptop, &["devices", "approve", code]);
    run(&phone, &["devices", "finish"]);
    run(&phone, &["sync"]);
    run(&laptop, &["sync"]);
    let more = run(&laptop, &["ratio", "/", "2", "1"]);
    assert!(more.contains("/ is now 2+1; 1 bundle(s) re-encoded") && !more.contains(stay), "{more}");

    let fewer = run(&laptop, &["ratio", "/", "1", "1"]);
    let named: Vec<&str> = fewer.lines().filter_map(|l| l.strip_prefix(stay)).collect();
    let devices = run(&laptop, &["devices"]);
    let id = devices.lines().find(|l| l.ends_with("  phone")).unwrap().split_whitespace().next().unwrap();
    assert_eq!(named, [format!("phone ({})", id.trim_start_matches('0'))], "{fewer}");

    run(&laptop, &["devices", "retire", "phone"]);
    run(&laptop, &["sync"]);
    let retired = run(&laptop, &["ratio", "/", "1", "1"]);
    assert!(!retired.contains(stay), "{retired}");
}
