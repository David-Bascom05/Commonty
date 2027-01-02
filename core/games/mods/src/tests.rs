use super::*;

fn fixture(name: &str) -> Value {
    let p = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}

#[test]
fn modrinth_search_and_the_matching_version() {
    let url = modrinth::search_url("sodium mod", Some("fabric"), Some("1.21.1"), false);
    assert!(url.starts_with("https://api.modrinth.com/v2/search?limit=20&query=sodium%20mod&facets=%5B%5B%22project_type%3Amod%22%5D"));
    let found = modrinth::search(&fixture("modrinth-search.json")).unwrap();
    assert!(found.iter().any(|f| f.name == "Sodium"));
    let (file, deps) = modrinth::pick("AANobbMI", &fixture("modrinth-versions.json"), "fabric", "1.21.1").unwrap();
    assert!(file.url.starts_with("https://cdn.modrinth.com/") && file.sha512.as_ref().unwrap().len() == 128);
    assert!(file.file_name.ends_with(".jar") && file.file_name.contains("+mc1.21.1"));
    assert!(deps.is_empty());
    assert_eq!(modrinth::pick("AANobbMI", &fixture("modrinth-versions.json"), "forge", "1.21.1"), Err(Error::NoMatchingVersion));
}

#[test]
fn thunderstore_search_package_and_dependencies() {
    let found = thunderstore::search(&fixture("thunderstore-search.json")).unwrap();
    assert_eq!(found[0].project, "ValheimModding/Jotunn");
    assert_eq!(thunderstore::package_url("ValheimModding/Jotunn").unwrap(), "https://thunderstore.io/api/experimental/package/ValheimModding/Jotunn/");
    assert!(thunderstore::package_url("../x/y").is_none() && thunderstore::package_url("a/b?c").is_none());
    let (file, deps) = thunderstore::pick(&fixture("thunderstore-jotunn.json")).unwrap();
    assert!(file.file_name.starts_with("ValheimModding-Jotunn-") && file.file_name.ends_with(".zip"));
    // the BepInEx pack is the egg's own
    assert!(deps.is_empty(), "{deps:?}");
}

#[test]
fn dependencies_come_first_and_once() {
    let mut asked = Vec::new();
    let mut pick = |p: &str| -> Result<(File, Vec<String>), Error> {
        asked.push(p.to_string());
        let deps = match p {
            "a" => vec!["b".to_string(), "c".to_string()],
            "b" => vec!["c".to_string(), "a".to_string()],
            _ => vec![],
        };
        Ok((File { project: p.into(), name: p.into(), version: "1".into(), file_name: format!("{p}.jar"), url: format!("https://cdn.modrinth.com/{p}.jar"), sha512: None, sha256: None }, deps))
    };
    let files = with_dependencies("a", &mut pick).unwrap();
    assert_eq!(files.iter().map(|f| f.project.as_str()).collect::<Vec<_>>(), ["c", "b", "a"]);
    assert_eq!(asked.len(), 3);
}

#[test]
fn downloads_only_from_the_sources_and_checked() {
    for ok in ["https://cdn.modrinth.com/data/x/a.jar", "https://thunderstore.io/package/download/A/B/1.0.0/", "https://gcdn.thunderstore.io/live/x.zip"] {
        assert!(allowed_url(ok), "{ok}");
    }
    for bad in ["http://cdn.modrinth.com/a.jar", "https://cdn.modrinth.com.evil.example/a.jar", "https://evil.example/?https://cdn.modrinth.com/", "https://user@evil.example/"] {
        assert!(!allowed_url(bad), "{bad}");
    }
    let bytes = b"a mod";
    use sha2::Digest;
    let good: String = sha2::Sha512::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    let file = File { project: "p".into(), name: "n".into(), version: "1".into(), file_name: "a.jar".into(), url: "https://cdn.modrinth.com/a.jar".into(), sha512: Some(good), sha256: None };
    assert_eq!(check(&file, bytes), Ok(()));
    assert_eq!(check(&file, b"another"), Err(Error::HashMismatch));
    assert_eq!(fetch("https://evil.example/x"), Err(Error::NotFromTheSource));
}

#[test]
fn file_names() {
    assert_eq!(file_name_of("https://cdn.modrinth.com/data/A/versions/B/sodium-fabric-0.8.15%2Bmc1.21.1.jar").unwrap(), "sodium-fabric-0.8.15+mc1.21.1.jar");
    assert!(file_name_of("https://cdn.modrinth.com/data/..%2F..%2Fx").is_none());
    assert!(file_name_of("https://cdn.modrinth.com/.hidden").is_none());
}

// ficsit.app's own answers of 2026-12-26, cut to a few versions each
fn from_ficsit(want: &str, held: &[(&str, &str)], build: &str) -> Result<Vec<(String, String)>, Error> {
    let held: Vec<(String, String)> = held.iter().map(|(r, v)| (r.to_string(), v.to_string())).collect();
    let all = ficsit::read(&fixture("ficsit-mods.json")).unwrap();
    let files = ficsit::choose(want, &held, build, &mut |r| Ok(r.iter().filter_map(|r| Some((r.clone(), all.get(r)?.clone()))).collect()))?;
    for f in &files {
        assert!(f.url.starts_with("https://api.ficsit.app/v1/version/") && f.url.ends_with("/LinuxServer/download") && allowed_url(&f.url), "{}", f.url);
        assert_eq!((f.sha256.as_ref().unwrap().len(), &f.file_name), (64, &format!("{}.zip", f.project)));
    }
    Ok(files.into_iter().map(|f| (f.project, f.version)).collect())
}

fn pairs(p: &[(&str, &str)]) -> Vec<(String, String)> {
    p.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn ficsit_search_shows_what_a_server_of_that_build_can_run() {
    assert!(ficsit::search_url("area actions").starts_with("https://api.ficsit.app/v2/query?query=query%28%24q%3AString%29"));
    let names = |build| ficsit::search(&fixture("ficsit-search.json"), build).unwrap().into_iter().map(|f| f.project).collect::<Vec<_>>();
    let all = fixture("ficsit-search.json")["data"]["getMods"]["mods"].as_array().unwrap().len();
    // Area Actions itself has no build for a server any more
    assert!(names("999999").len() < all && !names("999999").contains(&"AreaActions".to_string()));
    assert!(names("1").is_empty());
}

#[test]
fn ficsit_takes_what_a_mod_requires_for_the_build_that_runs() {
    assert_eq!(from_ficsit("RefinedPower", &[], "520140").unwrap(), pairs(&[("ModularUI", "2026.4.5"), ("RefinedRDApi", "2026.4.4"), ("RefinedRDLib", "2026.4.4"), ("SML", "3.12.1"), ("RefinedPower", "2026.4.2")]));
    // an older game: the older versions, SML's too
    assert_eq!(from_ficsit("RefinedPower", &[], "500000").unwrap(), pairs(&[("ModularUI", "2026.3.8"), ("RefinedRDApi", "2026.3.12"), ("RefinedRDLib", "2026.3.44"), ("SML", "3.12.0"), ("RefinedPower", "2026.3.28")]));
    assert_eq!(from_ficsit("RefinedPower", &[], "100"), Err(Error::NoneFits("Refined Power".into())));
    assert_eq!(from_ficsit("NoSuchMod", &[], "520140"), Err(Error::NoneFits("NoSuchMod".into())));
    assert!(from_ficsit("../x", &[], "520140").is_err());
}

#[test]
fn ficsit_leaves_what_fits_and_brings_forward_what_does_not() {
    let sml = |v| [("SML", v)];
    assert_eq!(from_ficsit("SmartFoundations", &sml("3.12.1"), "520140").unwrap(), pairs(&[("SmartFoundations", "35.1.8")]));
    assert_eq!(from_ficsit("SmartFoundations", &sml("3.12.0"), "520140").unwrap(), pairs(&[("SML", "3.12.1"), ("SmartFoundations", "35.1.8")]));
    // the newest already on: nothing to fetch
    assert_eq!(from_ficsit("SmartFoundations", &[("SML", "3.12.1"), ("SmartFoundations", "35.1.8")], "520140").unwrap(), []);
}

#[test]
fn ficsit_refuses_what_the_other_mods_there_cannot_have() {
    let v = |version: &str, needs: Value| serde_json::json!({ "version": version, "game_version": ">=1", "stability": "release", "dependencies": needs,
        "targets": [{ "targetName": "LinuxServer", "link": "/v1/version/x/LinuxServer/download", "hash": "0".repeat(64), "size": 9 }] });
    let lib = |c: &str| serde_json::json!([{ "mod_reference": "Lib", "condition": c, "optional": false }]);
    let answer = serde_json::json!({ "data": { "getMods": { "mods": [
        { "mod_reference": "Lib", "name": "The Lib", "versions": [v("2.0.0", serde_json::json!([])), v("1.4.0", serde_json::json!([]))] },
        { "mod_reference": "Old", "name": "Old", "versions": [v("1.0.0", lib("^1.0.0"))] },
        { "mod_reference": "New", "name": "New", "versions": [v("1.0.0", lib("^2.0.0"))] },
        { "mod_reference": "Any", "name": "Any", "versions": [v("1.0.0", lib(">=1.4"))] },
    ] } } });
    let all = ficsit::read(&answer).unwrap();
    let put = |want: &str, held: &[(&str, &str)]| {
        ficsit::choose(want, &pairs(held), "5", &mut |r| Ok(r.iter().filter_map(|r| Some((r.clone(), all.get(r)?.clone()))).collect())).map(|f| f.into_iter().map(|f| (f.project, f.version)).collect::<Vec<_>>())
    };
    assert_eq!(put("New", &[("Lib", "1.4.0"), ("Old", "1.0.0")]), Err(Error::Clash("The Lib".into())));
    // what one there needs holds for the choice, though the newest is 2
    assert_eq!(put("Any", &[("Old", "1.0.0")]), Ok(pairs(&[("Lib", "1.4.0"), ("Any", "1.0.0")])));
    assert_eq!(put("New", &[]), Ok(pairs(&[("Lib", "2.0.0"), ("New", "1.0.0")])));
}

#[test]
fn versions_and_conditions() {
    for (v, c) in [("3.12.1", "^3.12.0"), ("1.9.9", "^1"), ("0.2.9", "^0.2.3"), ("1.2.9", "~1.2.3"), ("463028", ">=416835 <463029"), ("2.0.0", ">= 2.0.0"), ("1.0.0", "1.0.0"), ("1.4.2", "1.4.x"), ("7.0.0", "*"), ("7.0.0", ""), ("2.0.0", "^1 || ^2"), ("1.0.0-beta.2", ">=1.0.0-beta.1")] {
        assert!(ficsit::fits(v, c), "{v} {c}");
    }
    for (v, c) in [("4.0.0", "^3.12.0"), ("3.11.9", "^3.12.0"), ("0.3.0", "^0.2.3"), ("1.3.0", "~1.2.3"), ("463029", ">=416835 <463029"), ("1.0.1", "1.0.0"), ("1.5.0", "1.4.x"), ("1.1.0-beta", "^1.0.0"), ("1.0.0", "latest"), ("1.0.0", ">=")] {
        assert!(!ficsit::fits(v, c), "{v} {c}");
    }
}

#[test]
fn a_redirect_leads_only_to_a_source() {
    let from = "https://api.ficsit.app/v1/version/x/LinuxServer/download";
    assert_eq!(onward(from, "https://storage.ficsit.app/file/a.smod").unwrap(), "https://storage.ficsit.app/file/a.smod");
    assert_eq!(onward(from, "/v1/other").unwrap(), "https://api.ficsit.app/v1/other");
    for bad in ["http://storage.ficsit.app/a", "https://evil.example/a", "//evil.example/a", "file:///etc/passwd", ""] {
        assert_eq!(onward(from, bad), Err(Error::NotFromTheSource), "{bad}");
    }
}

#[test]
fn a_sha256_is_checked_too() {
    use sha2::Digest;
    let good: String = sha2::Sha256::digest(b"a mod").iter().map(|b| format!("{b:02x}")).collect();
    let file = File { project: "p".into(), name: "n".into(), version: "1".into(), file_name: "p.zip".into(), url: "https://api.ficsit.app/v1/version/x/LinuxServer/download".into(), sha512: None, sha256: Some(good) };
    assert_eq!((check(&file, b"a mod"), check(&file, b"another")), (Ok(()), Err(Error::HashMismatch)));
}

#[test]
fn a_profile_names_each_package_and_version() {
    assert_eq!(thunderstore::named("ValheimModding-Jotunn-2.20.1"), Some(("ValheimModding/Jotunn".into(), [2, 20, 1])));
    for no in ["Jotunn.dll", "Jotunn", "A-B", "A-B-1.2", "A-B-1.2.3.4", "A-B-1.2.x", "A-B-C-1.2.3", "-B-1.2.3", "A-B\nC-1.2.3"] {
        assert_eq!(thunderstore::named(no), None, "{no}");
    }
    // a server's name can't add a line of its own
    let p = thunderstore::profile("a\"\nmods: x", &[("A/B".into(), [1, 2, 3])]);
    assert_eq!(p, "profileName: \"a\\\"\\nmods: x\"\nmods:\n  - name: A-B\n    version:\n      major: 1\n      minor: 2\n      patch: 3\n    enabled: true\n");
    assert_eq!(thunderstore::code(br#"{"key":"0190a1b2-0000-7000-8000-000000000001"}"#).unwrap(), "0190a1b2-0000-7000-8000-000000000001");
    for bad in ["{}", "<html>", r#"{"key":"a b<c>d e f"}"#] {
        assert!(thunderstore::code(bad.as_bytes()).is_err(), "{bad}");
    }
}
