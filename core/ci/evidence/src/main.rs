//! Offline verification used by release and application-signing tools.
use commonty_ci_evidence::{verify_bundle, Bundle, Candidate, Policy};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path};
fn read<T: serde::de::DeserializeOwned>(path: &str) -> Result<T, Box<dyn std::error::Error>> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn hash_file(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let mut file = fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop { let n=file.read(&mut buffer)?; if n==0 {break} digest.update(&buffer[..n]); }
    Ok(hex::encode(digest.finalize()))
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [mode, build] if mode == "candidate-os" => {
            let build:serde_json::Value=read(build)?;
            let revision=build.get("rev").and_then(|v|v.as_str()).ok_or("build has no revision")?.to_string();
            let boxes=build.get("boxes").and_then(|v|v.as_object()).ok_or("build has no systems")?;
            let artifacts=boxes.iter().map(|(name,system)| Ok((format!("os/{name}"),commonty_ci_evidence::canonical_digest(system)?))).collect::<Result<std::collections::BTreeMap<_,_>,String>>()?;
            let candidate=Candidate {revision,artifacts}; candidate.validate()?;
            println!("{}",serde_json::to_string_pretty(&candidate)?);
        }
        [mode, policy] if mode == "verify-policy" => {
            let policy: Policy=read(policy)?;
            println!("{}",policy.digest()?);
        }
        [mode, policy, bundle, candidate] if mode == "verify-bundle" => {
            verify_bundle(&read::<Bundle>(bundle)?, &read::<Policy>(policy)?, &read::<Candidate>(candidate)?)?;
            println!("Exact candidate and all required CI approvals verified.");
        }
        [mode, policy, bundle, identity, artifact] if mode == "verify-artifact" => {
            let bundle: Bundle=read(bundle)?;
            let policy: Policy=read(policy)?;
            verify_bundle(&bundle,&policy,&bundle.statement.candidate)?;
            if bundle.statement.candidate.artifacts.get(identity) != Some(&hash_file(Path::new(artifact))?) {
                return Err("artifact identity or bytes differ from the validated candidate".into());
            }
            println!("Artifact and all required CI approvals verified.");
        }
        _ => return Err("usage: commonty-ci-evidence candidate-os BUILD | verify-policy POLICY | verify-bundle POLICY BUNDLE CANDIDATE | verify-artifact POLICY BUNDLE ARTIFACT_ID FILE".into()),
    }
    Ok(())
}
