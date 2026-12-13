//! 50,000 small files saved one by one. Each save logged the open bundle's
//! whole chunk list, so the log grew with the bundle and forced a catalog save
//! every few dozen files: quadratic work. The log now carries only the new
//! chunks; the catalog is saved a bounded number of times.
use commonty_storage::Client;

#[test]
fn fifty_thousand_small_puts_stay_linear() {
    // fsync cost is the disk's, not the algorithm's: use memory when it exists
    let dir=if std::path::Path::new("/dev/shm").is_dir(){tempfile::tempdir_in("/dev/shm").unwrap()}else{tempfile::tempdir().unwrap()};
    let (mut client,_)=Client::init(dir.path(),"importer").unwrap();
    let started=std::time::Instant::now();
    for i in 0..50_000 {client.put(&format!("Documents/{:02}/note_{i:06}.txt",i%12),format!("note {i}").as_bytes()).unwrap();}
    let elapsed=started.elapsed();
    let saves=client.cat.snapshot;
    println!("50000 puts in {elapsed:?}, {saves} catalog saves");
    assert!(saves<=8,"{saves} whole-catalog saves for 50,000 small puts");
    assert!(elapsed<std::time::Duration::from_secs(60),"50,000 puts took {elapsed:?}");
    let live=(client.cat.index.versions.len(),client.cat.bundles.values().map(|b|(b.id,b.len,b.chunks.len())).collect::<Vec<_>>());
    drop(client);
    let reopened=Client::open(dir.path()).unwrap();
    assert_eq!((reopened.cat.index.versions.len(),reopened.cat.bundles.values().map(|b|(b.id,b.len,b.chunks.len())).collect::<Vec<_>>()),live,"the log replays every file and bundle");
}
