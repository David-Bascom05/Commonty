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
        Ok((File { project: p.into(), name: p.into(), version: "1".into(), file_name: format!("{p}.jar"), url: format!("https://cdn.modrinth.com/{p}.jar"), sha512: None }, deps))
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
    let file = File { project: "p".into(), name: "n".into(), version: "1".into(), file_name: "a.jar".into(), url: "https://cdn.modrinth.com/a.jar".into(), sha512: Some(good) };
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
