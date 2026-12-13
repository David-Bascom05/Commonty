//! Trusted host-side CI attestor. Candidate code runs only in the Nix sandbox;
//! signing keys and the append-only journal must remain outside that sandbox.
//! Uses the existing CI result-approval signature protocol, not a new format.
use commonty_ci_client::{digest, sign_approval, verify_approval, Architecture, Os, Output, Signed, Target, Verdict, ENGINE_REV};
use ed25519_dalek::{SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::{fs::{self, File, OpenOptions}, io::{Read, Write}, path::{Path, PathBuf}, process::Command};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    schema: u32,
    check: String,
    /// Only a proved obligation's acceptance is reusable. Tests always execute.
    kind: String,
    derivation: String,
    output: String,
    policy: String,
    runner: String,
    /// Full immutable store graph, nar hashes and all enforced recipe inputs.
    inputs: serde_json::Value,
}

fn hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn store_path(s: &str) -> bool {
    s.starts_with("/nix/store/") && !s[11..].is_empty() && !s[11..].contains('/') && !s.contains(['\n', '\r'])
}
impl Plan {
    fn validate(&self) -> Result<()> {
        if self.schema != 1 || self.check.is_empty() || !self.check.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            || !matches!(self.kind.as_str(), "proof" | "extraction" | "runtime" | "artifact")
            || !store_path(&self.derivation) || !self.derivation.ends_with(".drv") || !store_path(&self.output)
            || !hash(&self.policy) || !hash(&self.runner) || !self.inputs.is_object() {
            return Err("invalid runner plan".into());
        }
        Ok(())
    }
    fn key(&self) -> Result<String> { Ok(commonty_ci_evidence::canonical_digest(self)?) }
    fn job(&self) -> String { digest(format!("repository-ci/{}", self.check).as_bytes()) }
    fn report(&self, attempt: u64, verdict: Verdict, artifacts: String, log: String) -> Result<Output> {
        Ok(Output { job: self.job(), assignment: 1, attempt, generation: 1, box_epoch: 1,
            input_digest: self.key()?, target: Target { os: Os::Linux, architecture: Architecture::X86_64,
                image: self.runner.clone(), entitlements: vec![] }, image: self.runner.clone(),
            engine_revision: ENGINE_REV.into(), verdict, artifacts, log })
    }
    fn matches(&self, report: &Output) -> Result<bool> {
        Ok(report.job == self.job() && report.input_digest == self.key()? && report.image == self.runner
            && report.assignment == 1 && report.attempt > 0 && report.generation == 1 && report.box_epoch == 1
            && report.engine_revision == ENGINE_REV && report.target == self.report(0, Verdict::NothingChecked, String::new(), String::new())?.target
            && hash(&report.artifacts) && hash(&report.log))
    }
}

fn private_file(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.file_type().is_symlink() { return Err("key must be a regular file".into()); }
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 { return Err("key permissions must exclude group and others".into()); }
    }
    Ok(fs::read(path)?)
}
fn signing_key(path: &Path) -> Result<SigningKey> {
    let bytes = private_file(path)?;
    let text = std::str::from_utf8(&bytes)?.trim();
    let mut secret = [0; 32];
    hex::decode_to_slice(text, &mut secret)?;
    Ok(SigningKey::from_bytes(&secret))
}
fn public_key(text: &str) -> Result<VerifyingKey> {
    let mut bytes = [0; 32];
    hex::decode_to_slice(text, &mut bytes)?;
    Ok(VerifyingKey::from_bytes(&bytes)?)
}
fn append(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; options.mode(0o600); }
    let mut f = options.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    File::open(path.parent().ok_or("missing journal parent")?)?.sync_all()?;
    Ok(())
}
fn record(dir: &Path, name: &str, output: &Output, key: &SigningKey) -> Result<PathBuf> {
    let signed = sign_approval(output, key).map_err(|e| format!("signing result: {e}"))?;
    let path = dir.join(name);
    append(&path, &serde_json::to_vec(&signed)?)?;
    Ok(path)
}

/// A complete scan, not just the latest successful record. Any failure is sticky.
fn history(dir: &Path, plan: &Plan, key: &VerifyingKey) -> Result<(u64, Option<PathBuf>)> {
    let mut max_attempt = 0;
    let mut starts = std::collections::BTreeSet::new();
    let mut finishes = std::collections::BTreeSet::new();
    let mut success = None;
    let mut success_attempt = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.path().extension().is_none_or(|ext| ext != "json") { continue; }
        if !entry.file_type()?.is_file() { return Err("non-regular journal record".into()); }
        let signed: Signed = serde_json::from_slice(&fs::read(entry.path())?)?;
        let report = verify_approval(&signed, key).map_err(|e| format!("journal signature: {e}"))?;
        if !plan.matches(&report)? { return Err("journal input binding mismatch".into()); }
        max_attempt = max_attempt.max(report.attempt);
        match report.verdict {
            Verdict::Failed | Verdict::Partial => return Err("prior failure blocks this complete input key; fix the implementation or check".into()),
            Verdict::NothingChecked => { starts.insert(report.attempt); },
            Verdict::Verified => { finishes.insert(report.attempt); if report.attempt > success_attempt { success_attempt = report.attempt; success = Some(entry.path()); } },
        }
    }
    if starts != finishes || starts.len() as u64 != max_attempt || (1..=max_attempt).any(|attempt|!starts.contains(&attempt)) { return Err("interrupted or malformed attempt remains inconclusive; no reuse or automatic retry".into()); }
    Ok((max_attempt, success))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArtifactFile { path: String, encoding: String }
fn artifact_candidate(plan: &Plan) -> Result<commonty_ci_evidence::Candidate> {
    use commonty_ci_evidence as gate;
    use sha2::{Digest, Sha256};
    if plan.kind != "artifact" { return Err("candidate producer is not an artifact check".into()); }
    let revision = plan.inputs.get("revision").and_then(|v| v.as_str()).ok_or("artifact plan has no verified source revision")?;
    if !matches!(revision.len(),40|64) || !revision.bytes().all(|b| b.is_ascii_hexdigit()) { return Err("invalid verified source revision".into()); }
    let expected: Vec<String> = serde_json::from_value(plan.inputs.get("artifact_ids").ok_or("artifact policy has no expected identities")?.clone())?;
    let entries: std::collections::BTreeMap<String,ArtifactFile> = serde_json::from_slice(&fs::read(Path::new(&plan.output).join("artifacts.json"))?)?;
    if expected.len() != entries.len() || expected.iter().collect::<std::collections::BTreeSet<_>>() != entries.keys().collect() {
        return Err("produced artifacts differ from the independently configured artifact inventory".into());
    }
    let root=Path::new(&plan.output).canonicalize()?;
    let mut artifacts=std::collections::BTreeMap::new();
    for (identity, entry) in entries {
        let relative=Path::new(&entry.path);
        if relative.is_absolute() || relative.components().any(|part| !matches!(part,std::path::Component::Normal(_))) { return Err("invalid artifact-relative path".into()); }
        let path=root.join(relative).canonicalize()?;
        if !path.starts_with(&root) || !path.is_file() { return Err("artifact escapes the actual build output".into()); }
        let hash=match entry.encoding.as_str() {
            "file" => {
                let mut file=File::open(path)?; let mut hasher=Sha256::new(); let mut buffer=[0u8;65536];
                loop { let n=file.read(&mut buffer)?; if n==0 {break;} hasher.update(&buffer[..n]); }
                hex::encode(hasher.finalize())
            },
            "json" => gate::canonical_digest(&serde_json::from_slice::<serde_json::Value>(&fs::read(path)?)?)?,
            _ => return Err("unknown artifact encoding".into()),
        };
        artifacts.insert(identity,hash);
    }
    let candidate=gate::Candidate {revision:revision.into(),artifacts}; candidate.validate()?; Ok(candidate)
}
fn result_digest(plan: &Plan) -> Result<String> {
    if plan.kind == "artifact" { Ok(commonty_ci_evidence::canonical_digest(&artifact_candidate(plan)?.artifacts)?) }
    else { artifact_digest(&plan.output) }
}

fn artifact_digest(output: &str) -> Result<String> {
    let info = Command::new("nix").args(["path-info", "--json", output]).output()?;
    if !info.status.success() { return Err("check output could not be bound to its NAR".into()); }
    let value: serde_json::Value = serde_json::from_slice(&info.stdout)?;
    let hash = value.get(output).and_then(|v| v.get("narHash")).and_then(|v| v.as_str()).ok_or("missing output NAR hash")?;
    Ok(digest(&serde_json::to_vec(&serde_json::json!({"path":output,"narHash":hash}))?))
}

fn run(plan_path: &Path, key_path: &Path, state: &Path) -> Result<()> {
    let plan: Plan = serde_json::from_slice(&fs::read(plan_path)?)?;
    plan.validate()?;
    if plan.inputs.get("isolation").and_then(|v| v.get("mode")).and_then(|v| v.as_str()) != Some("in-recipe-v1") {
        return Err("plan does not enforce the trusted per-execution isolation guard".into());
    }
    let key = signing_key(key_path)?;
    fs::create_dir_all(state)?;
    let dir = state.join(plan.key()?);
    fs::create_dir_all(&dir)?;
    // The trusted state is never mounted in the candidate's Nix sandbox.
    let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join("lock"))?;
    lock.lock()?;
    let plan_record = dir.join("plan");
    let encoded_plan = commonty_ci_evidence::canonical_bytes(&plan)?;
    if plan_record.exists() {
        if fs::read(&plan_record)? != encoded_plan { return Err("journal plan identity mismatch".into()); }
    } else { append(&plan_record, &encoded_plan)?; }
    let (last, cached) = history(&dir, &plan, &key.verifying_key())?;
    if plan.kind != "runtime" {
        if let Some(cached) = cached {
            if Path::new(&plan.output).exists() {
                let signed: Signed = serde_json::from_slice(&fs::read(&cached)?)?;
                let old = verify_approval(&signed, &key.verifying_key()).map_err(|e| format!("signature: {e}"))?;
                if result_digest(&plan)? != old.artifacts { return Err("cached artifact no longer matches its signed evidence".into()); }
                println!("{}", cached.display()); return Ok(());
            }
        }
    }
    let attempt = last.checked_add(1).ok_or("attempt overflow")?;
    let empty = digest(b"");
    let started = plan.report(attempt, Verdict::NothingChecked, empty.clone(), empty.clone())?;
    record(&dir, &format!("{attempt:020}.started.json"), &started, &key)?;
    // Dependencies must be pre-realized by the trusted dispatcher. No network,
    // substitution or unchecked cached *test result* may satisfy execution.
    let mut command = Command::new("nix");
    command.args(["build", "--offline", "--no-link", "--option", "substitute", "false"]);
    if Path::new(&plan.output).exists() { command.arg("--rebuild"); }
    let output = command.arg(format!("{}^out", plan.derivation)).output()?;
    if String::from_utf8_lossy(&output.stderr).contains("ignoring the client-specified setting") {
        return Err("Nix refused required isolation settings; attempt remains inconclusive".into());
    }
    let mut log = output.stdout;
    log.extend_from_slice(&output.stderr);
    append(&dir.join(format!("{attempt:020}.log")), &log)?;
    let verdict = if output.status.success() { Verdict::Verified } else { Verdict::Failed };
    let artifacts = if output.status.success() {
        result_digest(&plan)?
    } else { empty };
    let report = plan.report(attempt, verdict, artifacts, digest(&log))?;
    let path = record(&dir, &format!("{attempt:020}.result.json"), &report, &key)?;
    if !output.status.success() {
        std::io::stderr().write_all(&log)?;
        return Err(format!("check failed; signed failure retained at {}", path.display()).into());
    }
    println!("{}", path.display());
    Ok(())
}

/// The external evaluator must enter signed history before it can build code.
/// This record never substitutes for the resulting artifact or runtime checks.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ProducerPlan {
    schema: u32, check: String, source: String, revision: String,
    policy: String, runner: String,
}
impl ProducerPlan {
    fn projection(&self)->Result<Plan> {
        if self.schema!=1 || !store_path(&self.source) || !hash(&self.policy) || !hash(&self.runner)
            || self.check.is_empty() || !self.check.bytes().all(|b|b.is_ascii_alphanumeric() || b"-_".contains(&b))
            || !matches!(self.revision.len(),40|64) || !self.revision.bytes().all(|b|b.is_ascii_hexdigit()) {
            return Err("invalid external producer plan".into());
        }
        Ok(Plan{schema:1,check:format!("{}-producer",self.check),kind:"producer".into(),
            derivation:self.source.clone(),output:self.source.clone(),policy:self.policy.clone(),runner:self.runner.clone(),
            inputs:serde_json::to_value(self)?})
    }
}
fn producer(plan_path:&Path,key_path:&Path,state:&Path,finish:Option<(&str,&Path)>)->Result<()> {
    let plan:ProducerPlan=serde_json::from_slice(&fs::read(plan_path)?)?;
    let plan=plan.projection()?;
    let key=signing_key(key_path)?;
    let dir=state.join(plan.key()?);fs::create_dir_all(&dir)?;
    let lock=OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join("lock"))?;
    lock.lock()?;
    let encoded=commonty_ci_evidence::canonical_bytes(&plan)?;
    let saved=dir.join("plan");
    if saved.exists(){if fs::read(saved)?!=encoded{return Err("producer journal plan mismatch".into());}}
    else{append(&saved,&encoded)?;}
    let empty=digest(b"");
    if let Some((attempt,path))=finish {
        let attempt:u64=attempt.parse()?;
        let started:Signed=serde_json::from_slice(&fs::read(dir.join(format!("{attempt:020}.started.json")))?)?;
        let started=verify_approval(&started,&key.verifying_key()).map_err(|e|format!("producer launch signature: {e}"))?;
        if !plan.matches(&started)? || started.attempt!=attempt || started.verdict!=Verdict::NothingChecked {
            return Err("producer completion does not match launch".into());
        }
        #[derive(Deserialize)] #[serde(deny_unknown_fields)]
        struct Completion { success:bool, detail:serde_json::Value }
        let bytes=fs::read(path)?;let completion:Completion=serde_json::from_slice(&bytes)?;
        let verdict=if completion.success{Verdict::Verified}else{Verdict::Failed};
        append(&dir.join(format!("{attempt:020}.log")),&bytes)?;
        let report=plan.report(attempt,verdict,digest(&commonty_ci_evidence::canonical_bytes(&completion.detail)?),digest(&bytes))?;
        record(&dir,&format!("{attempt:020}.result.json"),&report,&key)?;
    }else{
        let (last,_)=history(&dir,&plan,&key.verifying_key())?;
        let attempt=last.checked_add(1).ok_or("producer attempt overflow")?;
        record(&dir,&format!("{attempt:020}.started.json"),&plan.report(attempt,Verdict::NothingChecked,empty.clone(),empty)?,&key)?;
        println!("{attempt}");
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckRun { input_digest: String, artifacts: String, evidence: String }

/// Only the installed trusted dispatcher may invoke this with its authority
/// key. It is responsible for deriving Candidate from the actual built/tested
/// artifacts, rather than accepting a candidate's unauthenticated assertion.
fn aggregate(policy_file: &Path, candidate_file: &Path, runs_file: &Path, key_file: &Path, state: &Path, out: &Path) -> Result<()> {
    use commonty_ci_evidence as gate;
    let policy: gate::Policy = serde_json::from_slice(&fs::read(policy_file)?)?;
    let candidate: gate::Candidate = serde_json::from_slice(&fs::read(candidate_file)?)?;
    let runs: std::collections::BTreeMap<String, CheckRun> = serde_json::from_slice(&fs::read(runs_file)?)?;
    policy.validate()?; candidate.validate()?;
    let key = signing_key(key_file)?;
    if key.verifying_key().to_bytes() != policy.public_key { return Err("signer is not the pinned CI authority".into()); }
    let required: std::collections::BTreeSet<_> = policy.required_checks.iter().cloned().collect();
    if runs.keys().cloned().collect::<std::collections::BTreeSet<_>>() != required { return Err("aggregate omits a required check".into()); }
    let mut locks = Vec::new();
    let mut checks = Vec::new();
    let mut plans = std::collections::BTreeMap::new();
    for id in required {
        let run = &runs[&id];
        if !hash(&run.input_digest) { return Err("invalid check input identity".into()); }
        let dir = state.join(&run.input_digest);
        let lock = OpenOptions::new().read(true).write(true).open(dir.join("lock"))?;
        lock.lock()?;
        locks.push(lock);
        let plan: Plan = serde_json::from_slice(&fs::read(dir.join("plan"))?)?;
        if plan.check != id || plan.key()? != run.input_digest { return Err("aggregate plan binding mismatch".into()); }
        let (_, latest) = history(&dir, &plan, &key.verifying_key())?;
        let latest = latest.ok_or("check has no completed passing attempt")?;
        if latest.canonicalize()? != Path::new(&run.evidence).canonicalize()? { return Err("aggregate does not identify the latest accepted check attempt".into()); }
        let signed: Signed = serde_json::from_slice(&fs::read(&latest)?)?;
        let report = verify_approval(&signed, &key.verifying_key()).map_err(|e| format!("approval: {e}"))?;
        if report.artifacts != run.artifacts || result_digest(&plan)? != report.artifacts { return Err("check artifact binding changed before aggregation".into()); }
        let approval = serde_json::from_value(serde_json::to_value(signed)?)?;
        plans.insert(id.clone(),plan);
        checks.push(gate::Check { id, input_digest:run.input_digest.clone(), approval });
    }
    let producer=&plans[&policy.artifact_check];
    if artifact_candidate(producer)? != candidate { return Err("caller candidate differs from actual verified build output".into()); }
    let producer_input=producer.key()?;
    for id in &policy.artifact_consumers {
        let consumer=&plans[id];
        if consumer.kind != "runtime" { return Err("assembled-artifact validation must execute, not reuse a core proof".into()); }
        let dependency=consumer.inputs.get("dependencies").and_then(|v|v.get(&policy.artifact_check)).ok_or("artifact validator has no producer dependency")?;
        let roots=consumer.inputs.get("closure").and_then(|v|v.get("roots")).and_then(|v|v.as_array()).ok_or("artifact validator has no enforced input closure")?;
        if dependency.get("input_digest").and_then(|v|v.as_str()) != Some(producer_input.as_str())
            || !roots.iter().any(|path|path.as_str()==Some(producer.output.as_str())) {
            return Err("artifact validator did not consume the exact artifact-producing closure".into());
        }
    }
    let statement = gate::Statement { version:1, policy_digest:policy.digest()?, candidate, checks };
    let report: Output = serde_json::from_value(serde_json::to_value(gate::aggregate_report(&statement,&policy)?)?)?;
    let signed = sign_approval(&report,&key).map_err(|e| format!("aggregate signing: {e}"))?;
    let bundle = gate::Bundle { statement, approval:serde_json::from_value(serde_json::to_value(signed)?)? };
    gate::verify_bundle(&bundle,&policy,&bundle.statement.candidate)?;
    append(out,&serde_json::to_vec(&bundle)?)?;
    println!("{}",out.display());
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [mode] if mode == "engine-revision" => { println!("{ENGINE_REV}"); Ok(()) },
        [mode, plan] if mode == "candidate" => { let plan:Plan=serde_json::from_slice(&fs::read(plan)?)?; println!("{}",serde_json::to_string(&artifact_candidate(&plan)?)?); Ok(()) },
        [mode, policy, candidate, runs, key, state, out] if mode == "aggregate" => aggregate(Path::new(policy),Path::new(candidate),Path::new(runs),Path::new(key),Path::new(state),Path::new(out)),
        [mode, key] if mode == "public-key" => { println!("{}", hex::encode(signing_key(Path::new(key))?.verifying_key().to_bytes())); Ok(()) },
        [mode, plan, key, state] if mode == "producer-start" => producer(Path::new(plan),Path::new(key),Path::new(state),None),
        [mode, plan, key, state, attempt, result] if mode == "producer-finish" => producer(Path::new(plan),Path::new(key),Path::new(state),Some((attempt,Path::new(result)))),
        [mode, plan, key, state] if mode == "run" => run(Path::new(plan), Path::new(key), Path::new(state)),
        [mode, signed, key, expected_input, check] if mode == "verify" => {
            let signed: Signed = serde_json::from_slice(&fs::read(signed)?)?;
            let report = verify_approval(&signed, &public_key(key)?).map_err(|e| format!("signature: {e}"))?;
            if report.input_digest != *expected_input || report.job != digest(format!("repository-ci/{check}").as_bytes())
                || report.verdict != Verdict::Verified || report.engine_revision != ENGINE_REV
                || !hash(&report.artifacts) || !hash(&report.log) {
                return Err("evidence is not a passing result for this exact obligation".into());
            }
            println!("{}", serde_json::to_string(&report)?);
            Ok(())
        },
        _ => Err("usage: commonty-ci-attestor run PLAN KEY_FILE STATE | verify SIGNED PUBLIC_KEY INPUT_DIGEST CHECK | aggregate POLICY CANDIDATE RUNS KEY_FILE STATE OUT".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_producer_failure_and_interruption_are_sticky() {
        for completed in [false,true] {
            let temp=tempfile::tempdir().unwrap();let dir=temp.path();
            let key=dir.join("key");append(&key,hex::encode([71u8;32]).as_bytes()).unwrap();
            let plan=dir.join("producer");
            let value=ProducerPlan{schema:1,check:"os-build".into(),source:"/nix/store/source".into(),
                revision:"a".repeat(40),policy:"b".repeat(64),runner:"c".repeat(64)};
            fs::write(&plan,serde_json::to_vec(&value).unwrap()).unwrap();
            let state=dir.join("state");producer(&plan,&key,&state,None).unwrap();
            if completed {
                let result=dir.join("result");fs::write(&result,br#"{"success":false,"detail":"candidate build failed"}"#).unwrap();
                producer(&plan,&key,&state,Some(("1",&result))).unwrap();
            }
            let error=producer(&plan,&key,&state,None).unwrap_err().to_string();
            assert!(error.contains(if completed{"prior failure"}else{"interrupted"}),"{error}");
        }
    }
    #[test]
    fn completed_external_producer_can_build_again_but_cannot_rewrite_result() {
        let temp=tempfile::tempdir().unwrap();let dir=temp.path();
        let key=dir.join("key");append(&key,hex::encode([71u8;32]).as_bytes()).unwrap();
        let plan=dir.join("producer");
        let value=ProducerPlan{schema:1,check:"os-build".into(),source:"/nix/store/source".into(),
            revision:"a".repeat(40),policy:"b".repeat(64),runner:"c".repeat(64)};
        fs::write(&plan,serde_json::to_vec(&value).unwrap()).unwrap();let state=dir.join("state");
        producer(&plan,&key,&state,None).unwrap();
        let result=dir.join("result");fs::write(&result,br#"{"success":true,"detail":{"bundle":"immutable-output"}}"#).unwrap();
        producer(&plan,&key,&state,Some(("1",&result))).unwrap();
        assert!(producer(&plan,&key,&state,Some(("1",&result))).is_err());
        producer(&plan,&key,&state,None).unwrap();
    }
    #[test]
    fn deleting_a_complete_earlier_attempt_still_blocks_history() {
        let dir=tempfile::tempdir().unwrap();let plan=plan();let key=SigningKey::from_bytes(&[71;32]);
        for (name,verdict) in [("started",Verdict::NothingChecked),("result",Verdict::Verified)] {
            record(dir.path(),&format!("00000000000000000002.{name}.json"),
                &plan.report(2,verdict,digest(b""),digest(b"")).unwrap(),&key).unwrap();
        }
        assert!(history(dir.path(),&plan,&key.verifying_key()).is_err());
    }
    fn plan() -> Plan {
        Plan { schema: 1, check: "storage-proof".into(), kind: "proof".into(),
            derivation: "/nix/store/test.drv".into(), output: "/nix/store/test".into(),
            policy: "a".repeat(64), runner: "b".repeat(64), inputs: serde_json::json!({"source":"source"}) }
    }
    #[test]
    fn later_pass_never_erases_an_earlier_failure() {
        let dir = tempfile::tempdir().unwrap();
        let key = SigningKey::from_bytes(&[3; 32]);
        let plan = plan();
        for (attempt, verdict) in [(1, Verdict::Failed), (2, Verdict::Verified)] {
            let report = plan.report(attempt, verdict, "c".repeat(64), "d".repeat(64)).unwrap();
            record(dir.path(), &format!("{attempt}.json"), &report, &key).unwrap();
        }
        assert!(history(dir.path(), &plan, &key.verifying_key()).unwrap_err().to_string().contains("prior failure"));
    }
    #[test]
    fn missing_finish_and_forged_or_rebound_results_cannot_be_reused() {
        let dir = tempfile::tempdir().unwrap();
        let key = SigningKey::from_bytes(&[3; 32]);
        let plan = plan();
        let start = plan.report(1, Verdict::NothingChecked, "c".repeat(64), "d".repeat(64)).unwrap();
        record(dir.path(), "start.json", &start, &key).unwrap();
        assert!(history(dir.path(), &plan, &key.verifying_key()).is_err());
        let success = plan.report(1, Verdict::Verified, "c".repeat(64), "d".repeat(64)).unwrap();
        record(dir.path(), "result.json", &success, &key).unwrap();
        assert!(history(dir.path(), &plan, &key.verifying_key()).unwrap().1.is_some());
        let mut changed = plan.clone();
        changed.inputs = serde_json::json!({"source":"changed"});
        assert!(history(dir.path(), &changed, &key.verifying_key()).is_err());
        assert!(history(dir.path(), &plan, &SigningKey::from_bytes(&[4; 32]).verifying_key()).is_err());
    }
}
