use super::*;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, PIN};
use commonty_photos_core::export::{side_files, zip::Zip, Library, Photo, FORM, VERSION};
use commonty_photos_core::library::Place;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::Path;

fn jpeg(shade: u8) -> Vec<u8> { crate::e2e_filing::jpeg(shade) }
fn photo(n: u8, bytes: &[u8]) -> Photo {
    Photo { id: hex::encode([n; 32]), file: format!("Photos/{n}.jpg"), name: format!("IMG_{n}.jpg"), bytes: bytes.len() as u64, sha256: hex::encode(Sha256::digest(bytes)), taken_seconds: 1_600_000_000 + i64::from(n), offset_minutes: -210, ..Photo::default() }
}
fn album(n: u8, photos: &[u8]) -> Album {
    Album { id: hex::encode([n; 16]), name: "Trip".into(), about: "By the lake".into(), created_seconds: 1_500_000_000, by_hand: true, cover: Some(hex::encode([2; 32])), photos: photos.iter().map(|p| hex::encode([*p; 32])).collect() }
}
fn zip_of(path: &Path, zip: u32, files: &[(Photo, Vec<u8>)], albums: Vec<Album>) {
    let mut z = Zip::begin(std::fs::File::options().create(true).truncate(true).read(true).write(true).open(path).unwrap());
    for (p, b) in files { z.add(&p.file, 0, 0, b.len() as u64, &mut &b[..]).unwrap(); }
    let l = Library { form: FORM.into(), version: VERSION, zip, photos: files.iter().map(|f| f.0.clone()).collect(), albums, ..Library::default() };
    for (n, b) in side_files(&l, &|_| None).unwrap() { z.add(&n, 0, 0, b.len() as u64, &mut &b[..]).unwrap(); }
    z.finish().unwrap();
}
fn open(dir: &Path) -> Device {
    crate::register();
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    d.photos(&json!({ "do": "session" })).unwrap();
    d
}
fn import(d: &Device, paths: Vec<PathBuf>) -> serde_json::Value { d.photos_import_picked("own", paths); start(d); d.photos_import_state() }

#[test]
fn photos_an_exported_library_comes_back_as_it_was() {
    let (t, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open(t.path());
    let files: Vec<Vec<u8>> = (1..=4).map(jpeg).collect();
    let mut all: Vec<Photo> = files.iter().zip(1..).map(|(f, n)| photo(n, f)).collect();
    all[0].place = Some(Place { lat: 1.5, lon: -2.5 });
    all[0].caption = Some("a day".into());
    all[1].favourite = true;
    all[1].edits = Some(serde_json::from_value(json!({ "turns": 1, "brightness": 0.25 })).unwrap());
    all[2].hidden = true;
    all[2].people = vec!["Ana".into(), "Bo".into()];
    all[3].archived = true;
    let with = |n: &[usize]| n.iter().map(|i| (all[*i].clone(), files[*i].clone())).collect::<Vec<_>>();
    let (one, two) = (src.path().join("1.zip"), src.path().join("2.zip"));
    // two albums of one name stay two
    let albums = vec![album(1, &[4, 2, 1]), album(2, &[3, 2])];
    zip_of(&one, 1, &with(&[0, 1]), albums.clone());
    zip_of(&two, 2, &with(&[2, 3]), albums);
    let st = import(&d, vec![one.clone()]);
    assert_eq!((st["done"].as_u64(), st["failed"].as_u64(), st["stage"].as_str()), (Some(2), Some(0), Some("Done")), "{st}");
    import(&d, vec![two.clone(), one.clone()]);
    let check = || {
        let p = library_of(&d).unwrap();
        let lib = p.read();
        assert_eq!(lib.library().items.len(), 4);
        for a in &all {
            let id = commonty_photos_core::fingerprint::parse(&a.id).unwrap();
            let i = lib.library().get(&id).unwrap();
            assert_eq!((i.taken, i.offset_minutes, &i.place, &i.caption, i.favourite, i.hidden, &i.name), (a.taken_seconds, a.offset_minutes, &a.place, &a.caption, a.favourite, a.hidden, &a.name));
            assert_eq!((&i.edits, i.facts().people, i.facts().archived), (&a.edits, a.people.clone(), a.archived));
            assert_eq!(hex::encode(Sha256::digest(lib.original(&Store(&d), &id, true).unwrap())), a.sha256, "byte for byte");
        }
        let got = |n: u8| { let (a, x) = lib.album_kept(&hex::encode([n; 16])).unwrap().unwrap(); (a.name, a.created, a.items.iter().map(|i| i[0]).collect::<Vec<_>>(), x) };
        let of = commonty_photos_core::library::Details { about: "By the lake".into(), cover: Some(hex::encode([2; 32])), by_hand: true };
        assert_eq!(got(1), ("Trip".into(), 1_500_000_000, vec![4, 2, 1], of.clone()));
        assert_eq!(got(2), ("Trip".into(), 1_500_000_000, vec![3, 2], of));
    };
    check();
    // again, with one in Trash since: the same library
    let first = [1; 32];
    library_of(&d).unwrap().write().change(&Store(&d), &first, 1_700_000_000, |l| l.trash(&first, 1_700_000_000)).unwrap();
    import(&d, vec![src.path().to_path_buf()]);
    check();
    assert!(library_of(&d).unwrap().read().library().get(&first).unwrap().trashed.is_none());
}

#[test]
fn photos_an_export_never_takes_the_place_of_another_photo() {
    let (t, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open(t.path());
    let z = src.path().join("x.zip");
    zip_of(&z, 1, &[(photo(1, &jpeg(1)), jpeg(1))], vec![]);
    import(&d, vec![z.clone()]);
    // made by hand: another picture that says it has the first one's id, and
    // one whose bytes are not what the list says
    let (mine, mut torn) = (photo(1, &jpeg(9)), photo(2, &jpeg(2)));
    torn.sha256 = hex::encode([0; 32]);
    zip_of(&z, 1, &[(mine.clone(), jpeg(9)), (torn, jpeg(2))], vec![album(1, &[1, 2])]);
    for _ in 0..2 {
        let st = import(&d, vec![z.clone()]);
        assert_eq!((st["failed"].as_u64(), st["stage"].as_str()), (Some(1), Some("Done")), "{st}");
    }
    let p = library_of(&d).unwrap();
    let lib = p.read();
    assert_eq!(lib.library().items.len(), 2, "beside it, and once");
    assert_eq!(lib.original(&Store(&d), &[1; 32], false).unwrap(), jpeg(1));
    let in_album = lib.album_kept(&hex::encode([1; 16])).unwrap().unwrap().0.items;
    assert!(in_album.len() == 1 && lib.original(&Store(&d), &in_album[0], false).unwrap() == jpeg(9));
}

#[test]
fn photos_an_import_of_an_export_goes_on_after_a_lock() {
    let (t, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open(t.path());
    let z = src.path().join("x.zip");
    let files: Vec<(Photo, Vec<u8>)> = (1..=3).map(|n| (photo(n, &jpeg(n)), jpeg(n))).collect();
    zip_of(&z, 1, &files, vec![album(1, &[3, 1, 2])]);
    // as a stop half way leaves it: some photos in, no album, the zips kept
    let found = own::read(std::slice::from_ref(&z), &|| true).unwrap();
    keep(&d, std::slice::from_ref(&z)).unwrap();
    photos(&d, &found.photos[..1], &|_| {}, &|| true, &mut Came::default()).unwrap();
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    d.photos(&json!({ "do": "session" })).unwrap();
    d.photos_resume();
    let p = library_of(&d).unwrap();
    assert_eq!(p.read().album_kept(&hex::encode([1; 16])).unwrap().unwrap().0.items, [[3; 32], [1; 32], [2; 32]]);
    // at its end it is not gone on with again
    assert_eq!(p.read().local(KEPT).unwrap().unwrap(), b"[]");
}

#[test]
fn photos_an_export_s_moving_halves_come_back_with_their_photo_and_later_changes_stay() {
    let (t, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open(t.path());
    let z = src.path().join("x.zip");
    let film = crate::e2e_takeout::video(2, 1);
    let mut half = photo(1, &film);
    (half.file, half.name, half.motion_of) = ("Photos/1.mp4".into(), "IMG_2.mp4".into(), Some(hex::encode([2; 32])));
    // listed first, and brought in after its photo all the same
    zip_of(&z, 1, &[(half, film), (photo(2, &jpeg(2)), jpeg(2))], vec![]);
    import(&d, vec![z.clone()]);
    let p = library_of(&d).unwrap();
    assert_eq!(p.read().library().parts(&[2; 32]), [[1; 32]]);
    assert_eq!(p.read().timeline().len(), 1);
    // what the person changed since is not put back
    p.write().change(&Store(&d), &[2; 32], now() as i64, |l| l.caption(&[2; 32], Some("mine".into()))).unwrap();
    import(&d, vec![z]);
    assert_eq!(p.read().library().get(&[2; 32]).unwrap().caption.as_deref(), Some("mine"));
}

#[test]
fn photos_stars_are_never_taken_for_a_favourite() {
    let (t, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open(t.path());
    // rated five in another program, and one that is a favourite here and has no stars
    let (rated, mut liked) = (photo(1, &jpeg(1)), photo(2, &jpeg(2)));
    liked.favourite = true;
    let stars = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="5"/></rdf:RDF></x:xmpmeta>"#;
    std::fs::create_dir(src.path().join("Photos")).unwrap();
    for (p, n) in [(&rated, 1), (&liked, 2)] { std::fs::write(src.path().join(&p.file), jpeg(n)).unwrap(); }
    for x in ["Photos/1.jpg.xmp", "Photos/1.xmp"] { std::fs::write(src.path().join(x), stars).unwrap(); }
    let mut l = serde_json::to_value(Library { form: FORM.into(), version: VERSION, zip: 1, photos: vec![rated, liked], ..Library::default() }).unwrap();
    // a list that does not say it at all
    l["photos"][0].as_object_mut().unwrap().remove("favourite");
    std::fs::write(src.path().join("library.json"), l.to_string()).unwrap();
    let st = import(&d, vec![src.path().into()]);
    assert_eq!((st["done"].as_u64(), st["failed"].as_u64()), (Some(2), Some(0)), "{st}");
    let p = library_of(&d).unwrap();
    let is = |n: u8| p.read().library().get(&[n; 32]).unwrap().favourite;
    assert_eq!((is(1), is(2)), (false, true));
}
