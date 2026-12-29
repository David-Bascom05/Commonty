// The signature on whole devices (signature.rs): on all of them, and of two
// written at once neither is lost.
use super::several::second;
use super::*;

fn signature(d: &Device) -> (String, Vec<String>) {
    let s = d.mail(&Mail::Signature).unwrap();
    (s["text"].as_str().unwrap().into(), s["copies"].as_array().unwrap().iter().map(|c| c["text"].as_str().unwrap().into()).collect())
}

fn save(d: &Device, text: &str) -> Result<Value, String> {
    d.mail(&Mail::SignatureSave { text: text.into() })
}

#[test]
fn a_signature_is_on_every_device_and_none_is_lost() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let both = |d: &Device| {
        for _ in 0..3 {
            for d in [ann, d] {
                d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
                w.sync(d);
                d.mail(&Mail::TakeIn).unwrap();
            }
        }
    };
    assert_eq!(signature(ann), (String::new(), vec![]));
    save(ann, "Ann\nGarden 4\n\n").unwrap();
    assert!(save(ann, &"x".repeat(2001)).is_err() && save(ann, "a\u{7}b").is_err());
    let desk = &second(&w, ann);
    both(desk);
    assert_eq!(signature(desk), ("Ann\nGarden 4".into(), vec![]));

    save(ann, "Ann").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    save(desk, "A. Bell").unwrap();
    both(desk);
    for d in [ann, desk] {
        assert_eq!(signature(d), ("A. Bell".into(), vec!["Ann".to_string()]));
    }
    // the copy taken: the two change places; then let go, on both
    save(ann, "Ann").unwrap();
    assert_eq!(signature(ann), ("Ann".into(), vec!["A. Bell".to_string()]));
    ann.mail(&Mail::SignatureDrop { text: "A. Bell".into() }).unwrap();
    both(desk);
    for d in [ann, desk] {
        assert_eq!(signature(d), ("Ann".into(), vec![]));
    }
}
