//! A backup made, checked and put back by the window's own code (backups.rs),
//! with a real device and boxes that are folders on this disk. Part of
//! `--door-test`, while its device is unlocked.
use crate::backups::BackupsExt;
use commonty_app_device::device::Device;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use tauri::Manager;

const MOST: Duration = Duration::from_secs(40);

pub fn whole(app: &tauri::AppHandle) -> Result<(), String> {
    let at = std::env::temp_dir().join(format!("backups-{}", std::process::id()));
    let done = all(app, &at);
    let _ = fs::remove_dir_all(&at);
    done.map_err(|e| format!("a backup and its restore: {e}"))
}

fn is(what: &str, yes: bool, saw: &Value) -> Result<(), String> {
    if yes { Ok(()) } else { Err(format!("{what}: {saw}")) }
}

fn all(app: &tauri::AppHandle, at: &Path) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let docs = at.join("Docs");
    fs::create_dir_all(docs.join("sub")).map_err(io)?;
    fs::write(docs.join("letter.txt"), b"then").map_err(io)?;
    // larger than one chunk
    let big: Vec<u8> = (0..3_000_000u32).flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes()).take(3_000_000).collect();
    fs::write(docs.join("sub/big.bin"), &big).map_err(io)?;

    let device = app.state::<Device>();
    let ask = |a: Value| device.backups(app, &a);
    // the page's own first look says what this device is
    let until = |what: &str, yes: &dyn Fn(&Value) -> bool| -> Result<Value, String> {
        let end = Instant::now() + MOST;
        loop {
            let v = ask(json!({ "do": "view" }))?;
            if yes(&v) {
                return Ok(v);
            }
            if Instant::now() > end {
                return Err(format!("never {what}: {v}"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let here = |v: &Value| v["devices"].as_array().and_then(|d| d.iter().find(|d| d["here"] == true)).cloned().unwrap_or_default();
    until("this device shown", &|v| here(v)["kind"] == "computer")?;
    let none = ask(json!({ "do": "start", "confirm": true }));
    is("a backup began with no folder chosen", none.is_err(), &json!(none.ok()))?;
    ask(json!({ "do": "chooseFolders", "paths": [docs] }))?;
    let size = ask(json!({ "do": "estimate" }))?;
    is("the size first", size["files"] == 2 && size["used"] == 3_000_004u64, &size)?;

    ask(json!({ "do": "start", "confirm": true }))?;
    let v = until("done", &|v| v["job"]["done"].is_string() || v["job"]["failed"].is_string())?;
    let job = &v["job"];
    is("the backup", job["done"].is_string() && job["leftOutCount"] == 0, job)?;
    is("its read-back", job["checked"]["state"] == "ok", job)?;
    let id = job["done"].clone();
    ask(json!({ "do": "dismiss" }))?;
    let v = until("listed as checked", &|v| here(v)["backups"][0]["check"]["state"] == "ok")?;
    is("the row", here(&v)["backups"][0]["files"] == 2, &here(&v))?;

    let list = ask(json!({ "do": "browse", "id": id, "root": 0, "names": [] }))?;
    is("browsing", list["entries"].as_array().map(Vec::len) == Some(2), &list)?;
    let hits = ask(json!({ "do": "search", "device": v["me"], "q": "BIG" }))?;
    is("the search", hits["hits"][0]["names"] == json!(["sub", "big.bin"]), &hits)?;

    // back where they were: what changed since is kept, what is gone comes back
    fs::write(docs.join("letter.txt"), b"now").map_err(io)?;
    fs::remove_dir_all(docs.join("sub")).map_err(io)?;
    let r = ask(json!({ "do": "restore", "id": id, "root": 0, "picks": [["letter.txt"], ["sub"]], "to": "origin" }))?;
    is("putting back", r["files"] == 2 && r["keptCount"] == 1 && r["leftOutCount"] == 0, &r)?;
    for (n, bytes) in [("letter.txt", &b"then"[..]), ("letter (before restore).txt", b"now"), ("sub/big.bin", &big)] {
        is(n, fs::read(docs.join(n)).map_err(|e| format!("{n}: {e}"))? == bytes, &r)?;
    }

    // into Files, twice: the second beside the first
    for _ in 0..2 {
        let r = ask(json!({ "do": "restore", "id": id, "root": 0, "picks": [["sub"]], "to": "files" }))?;
        is("saving to Files", r["files"] == 1 && r["leftOutCount"] == 0, &r)?;
    }
    for name in ["Restored/sub/big.bin", "Restored/sub (2)/big.bin"] {
        let got = device.with_client_lent(|c| c.get(name).map_err(|e| format!("{name}: {e}")))?;
        is(name, got == big, &json!(got.len()))?;
    }

    ask(json!({ "do": "delete", "id": id }))?;
    until("in Recently deleted", &|v| v["deleted"][0]["id"] == id && here(v)["backups"] == json!([]))?;
    ask(json!({ "do": "undelete", "id": id }))?;
    until("back from Recently deleted", &|v| here(v)["backups"][0]["id"] == id && v["deleted"] == json!([]))?;
    Ok(())
}
