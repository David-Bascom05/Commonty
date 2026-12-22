//! What the provenance check promises the boxes and the controller: a
//! release counts only with a bundle from the trusted Sigstore that names
//! this artifact, this commit and the builder the policy allows; anything
//! else, garbage included, is refused and never panics
use commonty_provenance::testdata::{GH_CLI_BUNDLE, GH_CLI_COMMIT, GH_CLI_TARBALL, SIGSTORE_TRUST};
use commonty_provenance::{verify, Policy};

fn artifact() -> [u8; 32] {
    let mut a = [0u8; 32];
    for (i, b) in a.iter_mut().enumerate() {
        *b = u8::from_str_radix(&GH_CLI_TARBALL[2 * i..2 * i + 2], 16).unwrap();
    }
    a
}

fn policy() -> Policy {
    Policy {
        keys: vec![],
        issuer: "https://token.actions.githubusercontent.com".into(),
        workflow: "https://github.com/cli/cli/.github/workflows/deployment.yml".into(),
        repository: "https://github.com/cli/cli".into(),
        git_ref: "refs/heads/trunk".into(),
        triggers: vec!["workflow_dispatch".into()],
        environment: Some("production".into()),
        trust: serde_json::from_str(SIGSTORE_TRUST).unwrap(),
    }
}

#[test]
fn a_real_bundle_for_its_artifact_and_commit_counts() {
    verify(GH_CLI_BUNDLE.as_bytes(), &artifact(), GH_CLI_COMMIT, &policy()).unwrap();
}

#[test]
fn another_artifact_or_commit_never_counts() {
    let mut other = artifact();
    other[31] ^= 0x80;
    assert!(verify(GH_CLI_BUNDLE.as_bytes(), &other, GH_CLI_COMMIT, &policy()).is_err());
    assert!(verify(GH_CLI_BUNDLE.as_bytes(), &artifact(), &"b".repeat(40), &policy()).is_err());
}

#[test]
fn a_builder_the_policy_does_not_name_never_counts() {
    let mut p = policy();
    p.repository = "https://github.com/someone/else".into();
    assert!(verify(GH_CLI_BUNDLE.as_bytes(), &artifact(), GH_CLI_COMMIT, &p).is_err());
}

#[test]
fn garbage_is_refused_without_a_panic() {
    for bad in [&b""[..], b"{}", b"not json", b"{\"mediaType\":3}", &[0xff; 64]] {
        assert!(verify(bad, &artifact(), GH_CLI_COMMIT, &policy()).is_err());
    }
}
