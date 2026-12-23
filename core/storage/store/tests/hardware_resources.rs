//! Deterministic production-client I/O contracts, independent of disk caches.
#[allow(dead_code)]
#[path="support/hardware_probe.rs"]
mod probe;

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn unchanged_admission_performs_no_payload_or_recovery_metadata_io() {
    for history in [0,3] {
        let counts=probe::run(16,4096,history);
        assert!(counts[..12].iter().all(|n|*n==0),"unchanged admission transferred recovery data: {counts:?}");
        assert!(counts[12]<=64,"authority probes grew beyond the fixed holder budget");
    }
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn one_small_edit_does_not_reread_the_unchanged_megabyte() {
    let bytes=probe::changed_commit_reads_only_new_payload();
    assert!(bytes<256*1024,"small edit reread {bytes} payload bytes");
}

#[test]
fn oversized_catalog_is_refused_before_sealing_expansion() {
    use commonty_storage::{Client,recovery::Envelope};
    let dir=tempfile::tempdir().unwrap();let (mut c,_)=Client::init(dir.path(),"limit").unwrap();
    c.cat.device_name="x".repeat(2<<20);
    assert!(Envelope::create(&c.cat,c.ring(),c.account(),c.device_key().as_ref(),false).is_err());
}

#[test]
fn concurrent_degraded_reads_reconstruct_a_bundle_once() {
    let reads=probe::concurrent_degraded_reads();
    assert!(reads>0 && reads<=3,"concurrent readers fetched {reads} full pieces");
}
