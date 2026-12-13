use commonty::release::Release;
#[test]
fn signed_validation_is_bound_to_exact_os_descriptor_and_installed_policy() {
    let fixture:serde_json::Value=serde_json::from_str(include_str!("fixtures/validation.json")).unwrap();
    let dir=tempfile::tempdir().unwrap();let path=dir.path().join("policy");
    std::fs::write(&path,serde_json::to_vec(&fixture["policy"]).unwrap()).unwrap();
    let release:Release=serde_json::from_value(fixture["release"].clone()).unwrap();
    release.check_validation(&path).unwrap();
    let mut changed=release.clone();changed.boxes.get_mut("one").unwrap().system.push_str("-other");
    assert!(changed.check_validation(&path).is_err());
    let mut missing=release.clone();missing.validation=None;
    assert!(missing.check_validation(&path).is_err());
    let mut policy=fixture["policy"].clone();policy["engine_revision"]="another-engine".into();
    std::fs::write(&path,serde_json::to_vec(&policy).unwrap()).unwrap();
    assert!(release.check_validation(&path).is_err());
}
