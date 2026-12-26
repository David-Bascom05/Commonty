//! A public job from the device (docs/design/ci.md, Carrying a public job):
//! its input signed by the device (the subject the controller holds the job
//! to), the manifest the submission commits to, and, once the controller
//! placed it and gave its two permits, the deliveries sealed to the placed
//! box. The source is the commit (`git:<commit>`): the box bundles it.
use crate::{
    digest, private::Deliveries, private::Kept, seal_input, sign_grant, sign_input, start::{Evidence, Pins},
    subject::Subject, transport::{self, Delivery, Stage, TransportInfo}, Grant, Input, Signed,
};
use commonty_control_worker::{protocol::JobAssignment, wire::Envelope};
use serde::{Deserialize, Serialize};

fn random() -> Result<[u8; 32], String> {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).map_err(|e| e.to_string())?;
    Ok(b)
}

/// A job id given (64 hex digits), for a job not to be named at random
pub fn named(job: &str) -> Option<[u8; 32]> {
    hex::decode(job).ok()?.try_into().ok()
}

/// What the device keeps of a public job from making it to reading its results
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Made {
    pub job: String,
    pub input: Input,
    pub signed: Signed,
    #[serde(with = "crate::b64")]
    pub manifest: Vec<u8>,
    pub manifest_key: [u8; 32],
    pub output_key: [u8; 32],
}

impl Made {
    /// `input` as the workflow says it; its job, source (the revision) and
    /// visibility are filled here
    pub fn new(mut input: Input, subject: &dyn Subject) -> Result<Made, String> {
        // a job every device names the same keeps the name it came with
        let job = match named(&input.job) {
            Some(_) => input.job.clone(),
            None => hex::encode(random()?),
        };
        input.job = job.clone();
        input.source = format!("git:{}", input.revision);
        input.private = false;
        let signed = sign_input(&input, subject)?;
        let manifest_key = random()?;
        let manifest = seal_input(&serde_json::to_vec(&signed).map_err(|e| e.to_string())?, &manifest_key, &job)?;
        Ok(Made { job, input, signed, manifest, manifest_key, output_key: random()? })
    }
    /// The digest the submission commits to
    pub fn manifest_digest(&self) -> String {
        digest(&self.manifest)
    }
    /// The digest the controller's permits name
    pub fn input_digest(&self) -> Result<String, String> {
        Ok(digest(&serde_json::to_vec(&self.signed).map_err(|e| e.to_string())?))
    }
    /// What `private::open_results` reads the box's results with
    pub fn kept(&self, assignment: &JobAssignment) -> Kept {
        Kept { job: self.job.clone(), assignment: assignment.clone(), input: self.input.clone(), output_key: self.output_key }
    }
    /// The two deliveries sealed to the placed box: `prepare` and `start`
    /// are the controller's replies to those requests (its permits), each
    /// bound to a grant this subject signs; `info` is the box's transport
    /// record and `pins` the controller's and the box's keys
    #[allow(clippy::too_many_arguments)]
    pub fn deliveries(
        &self,
        assignment: &JobAssignment,
        prepare: &Envelope,
        start: &Envelope,
        subject: &dyn Subject,
        info: &TransportInfo,
        pins: &Pins,
        now: u64,
    ) -> Result<Vec<u8>, String> {
        let input_digest = self.input_digest()?;
        let delivery = |permit: &Envelope| -> Result<String, String> {
            let grant = sign_grant(
                &Grant {
                    assignment: assignment.clone(),
                    input_digest: input_digest.clone(),
                    target_key: pins.target.clone(),
                    issued: now,
                    expires: permit.expires.min(now + crate::MOST_GRANT_SECONDS),
                    eligibility_receipt: digest(permit.payload.as_bytes()),
                },
                subject,
            )?;
            let d = Delivery {
                assignment: assignment.clone(),
                stage: Stage {
                    manifest: self.manifest.clone(),
                    manifest_key: self.manifest_key,
                    evidence: Evidence { permit: permit.clone(), input: self.signed.clone(), grant },
                    source_length: 0,
                    source_key: [0; 32],
                    output_key: self.output_key,
                    secrets: vec![],
                },
            };
            Ok(hex::encode(transport::seal(&d, subject, info, pins, None, now)?))
        };
        serde_json::to_vec(&Deliveries { assignment: assignment.clone(), prepare: delivery(prepare)?, execute: delivery(start)? })
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::start::Permit;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn a_device_signs_a_public_job_the_placed_box_opens_under_the_controllers_permits() {
        let device = SigningKey::from_bytes(&[3; 32]);
        let controller = SigningKey::from_bytes(&[5; 32]);
        let boxk = SigningKey::from_bytes(&[9; 32]);
        let secret = crypto_box::SecretKey::from_bytes([7; 32]);
        let input: Input = serde_json::from_value(serde_json::json!({
            "version": 1, "job": "", "source": "", "revision": "c".repeat(40),
            "workflow": ".commonty/workflows/ci.yml", "workflow_digest": "d".repeat(64), "job_name": "test",
            "engine_revision": crate::ENGINE_REV,
            "target": {"os": "Linux", "architecture": "X86_64", "image": "nixos", "entitlements": []},
            "requirements": {"cpu_millis": 1000, "memory_bytes": 1610612736u64, "scratch_bytes": 17179869184u64, "named": []},
            "timeout_seconds": 1800, "private": true, "deployment": false, "fork": false,
            "network": "Outbound", "effect": "Unknown", "event": "push", "branch": "main", "secrets": []
        }))
        .unwrap();
        let made = Made::new(input, &device).unwrap();
        assert!(!made.input.private);
        assert_eq!(made.input.source, format!("git:{}", "c".repeat(40)));
        let assignment = JobAssignment {
            id: 4, job: made.job.clone(), subject: hex::encode(device.verifying_key().as_bytes()), attempt: 1,
            generation: 1, box_id: 2, box_epoch: 3, contract: "6".repeat(64), release: "7".repeat(64),
            manifest: made.manifest_digest(), architecture: Some(made.input.architecture()),
            capabilities: made.input.capabilities(), requirements: made.input.requirements.clone(),
            grants: vec![commonty_control_worker::authority::public_grant()], effect: made.input.effect,
            checkpoint: None, budget_minutes: 30,
        };
        let pins = Pins {
            fleet: "06".repeat(32), controller: hex::encode(controller.verifying_key().as_bytes()), controller_epoch: 1,
            target: hex::encode(boxk.verifying_key().as_bytes()),
        };
        let now = 1_000_000;
        let permit = |execute: bool| {
            let input = made.input_digest().unwrap();
            Envelope {
                fleet: pins.fleet.clone(), audience: assignment.subject.clone(), sender: 0, epoch: 1, sequence: 9,
                expires: now + 90, operation: "client-v2".into(),
                payload: serde_json::to_string(&Permit {
                    assignment: 4, execute, scope: commonty_control_worker::protocol::start_scope(&assignment, &input).unwrap(),
                    input, target: None, box_epoch: None, sequence: None,
                })
                .unwrap(),
                signature: String::new(),
            }
            .sign(&controller)
            .unwrap()
        };
        let mut info = TransportInfo {
            fleet: pins.fleet.clone(), box_key: pins.target.clone(), box_epoch: 3, release: "7".repeat(64),
            encryption_key: hex::encode(secret.public_key().as_bytes()), protocol: 1, signature: String::new(),
        };
        info.signature = hex::encode(Signer::sign(&boxk, &info.bytes().unwrap()).to_bytes());
        let bytes = made.deliveries(&assignment, &permit(false), &permit(true), &device, &info, &pins, now).unwrap();
        // small: the notice-sized design never needs it, but storage likes it
        assert!(bytes.len() < 40_000, "{}", bytes.len());
        let d: Deliveries = serde_json::from_slice(&bytes).unwrap();
        let prepare = transport::open(&hex::decode(&d.prepare).unwrap(), &secret).unwrap();
        prepare.stage.verify_manifest(&assignment).unwrap();
        crate::start::verify_preparation(&prepare.stage.evidence, &assignment, &pins, None, now).unwrap();
        assert!(crate::start::verify(&prepare.stage.evidence, &assignment, &pins, None, now).is_err());
        let start = transport::open(&hex::decode(&d.execute).unwrap(), &secret).unwrap();
        crate::start::verify(&start.stage.evidence, &assignment, &pins, None, now).unwrap();
        // a permit signed by anyone but the controller opens nothing
        let forged = Envelope { signature: String::new(), ..permit(true) }.sign(&device).unwrap();
        assert!(made.deliveries(&assignment, &forged, &forged, &device, &info, &pins, now).is_err());
    }
}
