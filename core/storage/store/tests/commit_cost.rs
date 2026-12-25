// What a sync's commit costs on a large library, for the sync engine
// (docs/design/storage.md): absorbing other devices' catalogs, encoding,
// sealing and writing. Not run by the checks: `cargo test --release -p
// commonty-storage --test commit_cost -- --ignored --nocapture`
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use std::time::Instant;

const FILES: usize = 100_000;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

#[test]
#[ignore = "a measurement, minutes of setup"]
fn a_commit_at_a_hundred_thousand_files() {
    let tmp = tempfile::tempdir().unwrap();
    let keys = Keys::generate().unwrap();
    let mut c = Client::create(&tmp.path().join("d"), "laptop", keys.clone()).unwrap();
    for i in 0..FILES {
        c.put(&format!("photos/{:04}/{i:08}.jpg", i / 500), format!("picture {i}").as_bytes()).unwrap();
    }
    let t = Instant::now();
    c.save().unwrap();
    println!("save, first: {:.0} ms", ms(t));

    // as the engine would see another device: the same library and a little more
    for more in [0, 10, 1000] {
        let mut theirs = c.cat.clone();
        theirs.device ^= 1;
        let mut other = Client::create(&tmp.path().join(format!("o{more}")), "other", keys.clone()).unwrap();
        for i in 0..more {
            other.put(&format!("docs/{more}/{i}"), format!("text {i}").as_bytes()).unwrap();
        }
        theirs.absorb(&other.cat);
        let snapshot = c.cat.clone();
        let t = Instant::now();
        let news = snapshot.news(&theirs);
        println!("news, {more} new, off the lock: {:.1} ms", ms(t));
        let mut mine = c.cat.clone();
        let t = Instant::now();
        mine.absorb(&news);
        println!("absorb the news: {:.1} ms", ms(t));
        let mut mine = c.cat.clone();
        let t = Instant::now();
        mine.absorb(&theirs);
        println!("absorb the whole: {:.1} ms", ms(t));
    }

    // a device just added: everything is new to it
    let mut empty = Client::create(&tmp.path().join("e"), "new", keys.clone()).unwrap();
    let news = empty.cat.news(&c.cat);
    let t = Instant::now();
    empty.cat.absorb(&news);
    println!("absorb, all 100000 new: {:.0} ms", ms(t));

    let t = Instant::now();
    let plain = c.cat.encode(true);
    println!("encode: {:.0} ms, {} bytes", ms(t), plain.len());
    let t = Instant::now();
    let sealed = commonty_storage::crypto::seal(&[7; 32], b"x", &plain).unwrap();
    println!("seal: {:.0} ms", ms(t));
    let t = Instant::now();
    commonty_storage::boxes::atomic_write(tmp.path(), "out", &sealed, None).unwrap();
    println!("write and flush: {:.0} ms", ms(t));
    let t = Instant::now();
    c.put("one/more", b"x").unwrap();
    println!("one person's put: {:.1} ms", ms(t));
    let t = Instant::now();
    c.save().unwrap();
    println!("save, again: {:.0} ms", ms(t));
}
