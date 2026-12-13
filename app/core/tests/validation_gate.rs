use commonty_app_core::{release::Version,update::check_validation};
#[test]
fn exact_package_platform_version_and_installed_trust_are_required() {
    let fixture:serde_json::Value=serde_json::from_str(include_str!("fixtures/validation.json")).unwrap();
    let evidence=serde_json::to_vec(&fixture["bundle"]).unwrap();
    let package=fixture["package"].as_str().unwrap().as_bytes();
    let version=Version{major:0,minor:7};
    check_validation(&fixture["policy"],&evidence,version,"linux-x86_64",package).unwrap();
    assert!(check_validation(&fixture["policy"],&evidence,version,"linux-x86_64",b"changed".as_slice()).is_err());
    assert!(check_validation(&fixture["policy"],&evidence,Version{major:0,minor:8},"linux-x86_64",package).is_err());
    assert!(check_validation(&fixture["policy"],&evidence,version,"android-aarch64",package).is_err());
    assert!(check_validation(&serde_json::json!({}),&evidence,version,"linux-x86_64",package).is_err());
}
