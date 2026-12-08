//! The OIDC grant the owner's device signs for a job asking for
//! `id-token: write` (commonty_control_worker::oidc): its claims are the
//! job's `github` context, so the token names exactly what ran.
use commonty_ci_workflow::context::Context;
use commonty_control_worker::oidc::{Claims, Grant};
use ed25519_dalek::SigningKey;

fn text(c: &serde_json::Value, k: &str) -> String {
    c[k].as_str().unwrap_or_default().to_string()
}

pub fn claims(context: &Context, environment: Option<&str>, public: bool) -> Claims {
    let g = &context.github;
    Claims {
        repository: text(g, "repository"),
        repository_owner: text(g, "repository_owner"),
        repository_visibility: if public { "public" } else { "private" }.into(),
        git_ref: text(g, "ref"),
        ref_type: text(g, "ref_type"),
        sha: text(g, "sha"),
        workflow: text(g, "workflow"),
        workflow_ref: text(g, "workflow_ref"),
        job_workflow_ref: text(g, "workflow_ref"),
        environment: environment.map(str::to_string),
        event_name: text(g, "event_name"),
        run_id: text(g, "run_id"),
        run_number: text(g, "run_number"),
        run_attempt: text(g, "run_attempt"),
        actor: text(g, "actor"),
        head_ref: text(g, "head_ref"),
        base_ref: text(g, "base_ref"),
    }
}

/// Redeemable until `expires` (the job's longest run), by whoever holds it:
/// it is delivered as the material ACTIONS_ID_TOKEN_REQUEST_TOKEN and
/// follows the owner's secret mode.
pub struct GrantFor<'a> {
    pub claims: Claims,
    pub job: &'a str,
    pub audiences: Vec<String>,
    /// the job goes through the controller (a placed job)
    pub placed: bool,
    pub now: u64,
    pub expires: u64,
}

pub fn grant(account: [u8; 32], device: &SigningKey, request: GrantFor) -> Result<String, String> {
    let GrantFor { claims, job, audiences, placed, now, expires } = request;
    if !claims.valid() {
        return Err("the job's context does not make valid OIDC claims".into());
    }
    let mut nonce = [0u8; 16];
    getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
    Grant {
        account: hex::encode(account),
        device: String::new(),
        claims,
        job: job.into(),
        audiences,
        placed,
        issued: now,
        expires,
        nonce: hex::encode(nonce),
        signature: String::new(),
    }
    .sign(device)?
    .encode()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_ci_workflow::{context, event::{Event, Repo}, workflow};

    #[test]
    fn claims_from_a_push() {
        let repo = Repo { owner: "david".into(), name: "tool".into(), default_branch: "main".into(), public: true };
        let w = workflow::parse(".commonty/workflows/d.yml", b"name: Deploy\non: push\njobs: {d: {environment: prod}}").unwrap();
        let e = Event::push(&repo, "refs/heads/main", &"0".repeat(40), &"b".repeat(40), false, "david", None, vec![]);
        let c = context::context(&repo, &w, &e, &context::Run { id: 4, number: 2, attempt: 1, job: "d".into() });
        let claims = claims(&c, Some("prod"), true);
        assert!(claims.valid());
        assert_eq!(claims.subject(), "repo:david/tool:environment:prod");
        let text = grant(
            [7; 32],
            &SigningKey::from_bytes(&[1; 32]),
            GrantFor { claims, job: &"e".repeat(64), audiences: vec![], placed: false, now: 100, expires: 200 },
        ).unwrap();
        let g = Grant::decode(&text).unwrap();
        g.check(150).unwrap();
        assert_eq!(g.claims.workflow_ref, "david/tool/.commonty/workflows/d.yml@refs/heads/main");
    }
}
