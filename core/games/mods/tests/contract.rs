//! What commonty-games-mods promises: files come only from Modrinth's and
//! Thunderstore's own hosts, match the hash the source lists, land under a
//! safe file name, and a hostile or odd answer is refused, never a panic.
use commonty_games_mods::{allowed_url, check, fetch, file_name_of, modrinth, thunderstore, with_dependencies, Error, File};
use serde_json::{json, Value};
use sha2::Digest;

fn file(project: &str, url: &str, sha512: Option<String>) -> File {
    File { project: project.into(), name: project.into(), version: "1".into(), file_name: format!("{project}.jar"), url: url.into(), sha512, sha256: None }
}

#[test]
fn odd_answers_are_refused_not_panicked() {
    for v in [Value::Null, json!(1), json!("x"), json!([]), json!({"hits": "no"}), json!({"results": {}})] {
        assert!(modrinth::search(&v).is_err(), "{v}");
        assert!(thunderstore::search(&v).is_err(), "{v}");
        assert!(modrinth::pick("p", &v, "fabric", "1.21.1").is_err(), "{v}");
        assert!(thunderstore::pick(&v).is_err(), "{v}");
    }
}

#[test]
fn a_modpack_says_what_it_runs_on() {
    let on = |l: Value, g: Value| modrinth::runs_on(&json!({ "loaders": l, "game_versions": g }));
    assert_eq!(on(json!(["mrpack", "neoforge"]), json!(["1.21", "1.21.1"])), Ok(("neoforge".into(), "1.21.1".into())));
    for (l, g) in [(json!([]), json!(["1.21"])), (json!(["paper"]), json!(["1.21"])), (json!(["fabric"]), json!([])), (json!(1), Value::Null)] {
        assert!(on(l, g).is_err());
    }
    assert_eq!(modrinth::project_url("a/../b"), "https://api.modrinth.com/v2/project/a%2F..%2Fb");
}

#[test]
fn a_version_whose_file_is_off_the_source_hosts_is_refused() {
    let versions = json!([{
        "name": "x", "version_number": "1", "loaders": ["fabric"], "game_versions": ["1.21.1"],
        "files": [{"primary": true, "url": "https://cdn.modrinth.com.evil.example/x.jar", "hashes": {}}],
    }]);
    assert_eq!(modrinth::pick("p", &versions, "fabric", "1.21.1"), Err(Error::NotFromTheSource));
    assert_eq!(modrinth::pick("p", &versions, "forge", "1.21.1"), Err(Error::NoMatchingVersion));
    let package = json!({"namespace": "a", "name": "b", "full_name": "a-b", "latest": {"download_url": "http://thunderstore.io/x.zip", "version_number": "1"}});
    assert_eq!(thunderstore::pick(&package), Err(Error::NotFromTheSource));
}

#[test]
fn only_https_to_the_sources_own_hosts_is_allowed() {
    assert!(allowed_url("https://cdn.modrinth.com/a.jar"));
    for bad in ["ftp://cdn.modrinth.com/a.jar", "https://modrinth.com/a.jar", "https://cdn.modrinth.com:8443@evil.example/", "file:///etc/passwd", ""] {
        assert!(!allowed_url(bad), "{bad}");
    }
    // refused before any connection is tried
    assert_eq!(fetch("http://127.0.0.1:1/x"), Err(Error::NotFromTheSource));
}

#[test]
fn file_names_never_leave_the_mod_folder() {
    for url in ["https://cdn.modrinth.com/a/%2e%2e", "https://cdn.modrinth.com/a/..%2fx.jar", "https://cdn.modrinth.com/a/%5cx.jar", "https://cdn.modrinth.com/a/x%00.jar"] {
        assert!(file_name_of(url).is_none(), "{url}");
    }
    let name = file_name_of("https://cdn.modrinth.com/a/b/c.jar?x=/../y#z").unwrap();
    assert_eq!(name, "c.jar");
}

#[test]
fn a_file_is_taken_only_when_its_bytes_match_the_listed_hash() {
    let bytes = b"mod bytes";
    let hash: String = sha2::Sha512::digest(bytes).iter().map(|b| format!("{b:02X}")).collect();
    let good = file("p", "https://cdn.modrinth.com/p.jar", Some(hash.clone()));
    assert_eq!(check(&good, bytes), Ok(()));
    assert_eq!(check(&good, b"mod bytez"), Err(Error::HashMismatch));
    let moved = file("p", "https://evil.example/p.jar", Some(hash));
    assert_eq!(check(&moved, bytes), Err(Error::NotFromTheSource));
}

#[test]
fn thunderstore_package_names_cannot_carry_a_path() {
    assert!(thunderstore::package_url("Ns/Name").is_some());
    for bad in ["NsName", "/Name", "Ns/", "Ns/a/b", "Ns/..%2f", "Ns/a b", "Ns/a#b"] {
        assert!(thunderstore::package_url(bad).is_none(), "{bad}");
    }
}

#[test]
fn a_dependency_cycle_ends_and_a_failed_pick_fails_the_whole() {
    let mut pick = |p: &str| -> commonty_games_mods::Picked {
        let next = if p == "a" { "b" } else { "a" };
        Ok((file(p, "https://cdn.modrinth.com/x.jar", None), vec![next.to_string()]))
    };
    let files = with_dependencies("a", &mut pick).unwrap();
    assert_eq!(files.iter().map(|f| f.project.as_str()).collect::<Vec<_>>(), ["b", "a"]);
    let mut broken = |p: &str| -> commonty_games_mods::Picked {
        if p == "dep" {
            return Err(Error::NoMatchingVersion);
        }
        Ok((file(p, "https://cdn.modrinth.com/x.jar", None), vec!["dep".to_string()]))
    };
    assert_eq!(with_dependencies("top", &mut broken), Err(Error::NoMatchingVersion));
}

#[test]
fn search_urls_encode_the_query() {
    let u = modrinth::search_url("a&limit=1000 #", None, None, false);
    assert!(u.starts_with("https://api.modrinth.com/v2/search?"));
    assert!(!u.contains("&limit=1000") && !u.contains(' ') && !u.contains('#'));
    let t = thunderstore::search_url("../valheim", "q&x=1");
    assert!(t.starts_with("https://thunderstore.io/api/") && !t.contains("../") && !t.contains("&x=1"));
}

// Against ficsit.app itself, by hand: the real files, chosen, fetched and
// checked as the app does, left in $MODS_OUT for the runner's own test of them
#[test]
#[ignore = "asks ficsit.app"]
fn real_satisfactory_mods_are_chosen_and_fetched() {
    use commonty_games_mods::{check, fetch, ficsit, Error};
    let out = std::path::PathBuf::from(std::env::var("MODS_OUT").unwrap());
    let build = std::env::var("BUILD").unwrap();
    let mut get = |refs: &[String]| -> Result<ficsit::Mods, Error> {
        ficsit::read(&serde_json::from_slice(&fetch(&ficsit::mods_url(refs))?).unwrap())
    };
    let files = ficsit::choose(&std::env::var("MOD").unwrap(), &[], &build, &mut get).unwrap();
    for (n, f) in files.iter().enumerate() {
        let bytes = fetch(&f.url).unwrap();
        check(f, &bytes).unwrap();
        println!("{} {} {} bytes sha256 {}", f.name, f.file_name, bytes.len(), f.sha256.as_deref().unwrap_or("none"));
        std::fs::write(out.join(format!("{n}-{}", f.file_name)), bytes).unwrap();
    }
}
