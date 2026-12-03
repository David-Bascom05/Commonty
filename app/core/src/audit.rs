//! The window's configuration held to docs/design/app.md, Must hold: a
//! content policy allowing only the app and the boxes, no remote page with
//! any access, the isolation pattern, only the narrow commands, and an
//! updater the window cannot touch that wants signed versions
use crate::commands::{permission, COMMANDS};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The origin (scheme://host[:port]) of an https address
fn origin(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let ok = !host.is_empty()
        && !host.contains('@')
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-.:".contains(&b));
    ok.then(|| format!("https://{}", host.to_ascii_lowercase()))
}

/// Where the window may connect besides the app: the boxes' relay, from
/// fleet.json (storageUrl)
pub fn fleet_origins(fleet: &Value) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if let Some(url) = fleet.get("storageUrl") {
        let url = url.as_str().ok_or("storageUrl is not text")?;
        out.push(origin(url).ok_or_else(|| format!("storageUrl {url:?} is not an https address"))?);
    }
    Ok(out)
}

/// No frame-src: frames fall back to default-src, which Tauri extends with
/// its own isolation frame's origin (a scheme new in every build, so it
/// cannot be written here). `frame-src 'none'` would block that frame
pub fn expected_csp(fleet: &Value) -> Result<String, String> {
    let mut connect = vec!["'self'", "ipc:", "http://ipc.localhost"]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
    connect.extend(fleet_origins(fleet)?);
    Ok(format!(
        "default-src 'self'; script-src 'self'; connect-src {}; object-src 'none'",
        connect.join(" ")
    ))
}

type Policy = BTreeMap<String, BTreeSet<String>>;

fn parse_csp(csp: &str) -> Result<Policy, String> {
    let mut out = Policy::new();
    for part in csp.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let mut words = part.split_ascii_whitespace();
        let name = words.next().unwrap_or_default().to_ascii_lowercase();
        let sources: BTreeSet<String> = words.map(String::from).collect();
        if out.insert(name.clone(), sources).is_some() {
            return Err(format!("the content policy names {name} twice"));
        }
    }
    Ok(out)
}

fn truthy(v: Option<&Value>) -> bool {
    !matches!(v, None | Some(Value::Null) | Some(Value::Bool(false)))
}

fn at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(v, |v, k| v.get(k))
}

/// Every way the configuration breaks the rules; empty when it holds.
/// `capabilities` are the files of `capabilities/`, by name
pub fn audit(conf: &Value, capabilities: &[(String, Value)], fleet: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    let mut no = |cond: bool, why: &str| {
        if cond {
            bad.push(why.to_string());
        }
    };

    // the content policy, exactly
    match (expected_csp(fleet), at(conf, &["app", "security", "csp"])) {
        (Err(e), _) => no(true, &e),
        (Ok(_), None) => no(true, "there is no content policy"),
        (Ok(want), Some(got)) => match got.as_str().map(parse_csp) {
            None => no(true, "the content policy is not one line of text"),
            Some(Err(e)) => no(true, &e),
            Some(Ok(got)) => {
                let want = parse_csp(&want).unwrap_or_default();
                if got != want {
                    no(true, &format!("the content policy is not {want:?}: {got:?}"));
                }
            }
        },
    }
    let security = at(conf, &["app", "security"]);
    for key in [
        "devCsp",
        "dangerousDisableAssetCspModification",
        "headers",
        "dangerousRemoteDomainIpcAccess",
    ] {
        no(
            truthy(security.and_then(|s| s.get(key))),
            &format!("app.security.{key} is set"),
        );
    }
    no(
        truthy(at(conf, &["app", "security", "assetProtocol", "enable"])),
        "the asset protocol is on",
    );
    no(
        at(conf, &["app", "security", "pattern", "use"]) != Some(&Value::from("isolation")),
        "the isolation pattern is off",
    );
    no(
        at(conf, &["app", "security", "freezePrototype"]) != Some(&Value::Bool(true)),
        "the prototype is not frozen",
    );
    no(
        at(conf, &["build", "devUrl"]).is_some(),
        "a dev server is named: the window loads only bundled pages",
    );
    match at(conf, &["build", "frontendDist"]).and_then(Value::as_str) {
        Some(d) if !d.contains("://") => {}
        _ => no(true, "the pages are not bundled files"),
    }
    for w in at(conf, &["app", "windows"])
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let url = w.get("url").and_then(Value::as_str).unwrap_or("index.html");
        no(url.contains(':') || url.starts_with("//"), &format!("a window loads {url:?}"));
    }
    // which capabilities apply: the listed ones, or every file
    let listed: Option<Vec<&Value>> = at(conf, &["app", "security", "capabilities"])
        .and_then(Value::as_array)
        .map(|l| l.iter().collect());
    if let Some(l) = &listed {
        no(
            l.iter().any(|c| !c.is_string()),
            "a capability is written inline in tauri.conf.json",
        );
    }

    // the updater: signed versions, no downgrades, only from Rust
    let updater = at(conf, &["plugins", "updater"]);
    no(
        updater.and_then(|u| u.get("requireSignedVersion")) != Some(&Value::Bool(true)),
        "the updater does not require signed versions",
    );
    for key in [
        "allowDowngrades",
        "dangerousInsecureTransportProtocol",
        "dangerousAcceptInvalidCerts",
        "dangerousAcceptInvalidHostnames",
    ] {
        no(
            truthy(updater.and_then(|u| u.get(key))),
            &format!("the updater's {key} is set"),
        );
    }
    no(
        updater
            .and_then(|u| u.get("endpoints"))
            .and_then(Value::as_array)
            .is_some_and(|e| !e.is_empty()),
        "the updater names endpoints: the app picks each from the release list",
    );
    no(
        updater
            .and_then(|u| u.get("pubkey"))
            .and_then(Value::as_str)
            .is_none_or(str::is_empty),
        "the updater has no release key",
    );

    // the capabilities: one window, the narrow commands, nothing remote
    let allowed: BTreeSet<String> = COMMANDS.iter().map(|c| permission(c)).collect();
    if capabilities.is_empty() {
        no(true, "there is no capability file");
    }
    for (file, cap) in capabilities {
        no(cap.get("remote").is_some(), &format!("{file}: a remote section"));
        let windows = cap.get("windows").and_then(Value::as_array);
        no(
            windows.is_none_or(|w| w.len() != 1 || w[0] != "main"),
            &format!("{file}: is for windows other than main"),
        );
        no(cap.get("webviews").is_some(), &format!("{file}: names webviews"));
        for p in cap
            .get("permissions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            match p.as_str() {
                Some(p) if allowed.contains(p) => {}
                Some(p) => no(true, &format!("{file}: permission {p} is not one of the narrow commands")),
                None => no(true, &format!("{file}: a permission with its own scope")),
            }
        }
    }
    bad
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn conf() -> Value {
        json!({
            "build": { "frontendDist": "../web" },
            "app": {
                "windows": [{ "label": "main", "url": "index.html" }],
                "security": {
                    "csp": "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; object-src 'none'",
                    "freezePrototype": true,
                    "pattern": { "use": "isolation", "options": { "dir": "../isolation" } },
                    "capabilities": ["main"]
                }
            },
            "plugins": { "updater": { "pubkey": "abc", "requireSignedVersion": true } }
        })
    }

    fn caps() -> Vec<(String, Value)> {
        let permissions: Vec<String> = COMMANDS.iter().map(|c| permission(c)).collect();
        vec![(
            "main.json".into(),
            json!({ "identifier": "main", "windows": ["main"], "permissions": permissions }),
        )]
    }

    fn problems(change: impl Fn(&mut Value, &mut Vec<(String, Value)>)) -> Vec<String> {
        let (mut c, mut k) = (conf(), caps());
        change(&mut c, &mut k);
        audit(&c, &k, &json!({}))
    }

    #[test]
    fn the_good_configuration_holds() {
        assert_eq!(audit(&conf(), &caps(), &json!({})), Vec::<String>::new());
    }

    #[test]
    fn the_relay_is_the_only_other_origin() {
        let fleet = json!({ "storageUrl": "https://Relay.example.dev/x" });
        assert!(expected_csp(&fleet).unwrap().contains("http://ipc.localhost https://relay.example.dev;"));
        assert!(!audit(&conf(), &caps(), &fleet).is_empty());
        assert!(expected_csp(&json!({ "storageUrl": "http://relay" })).is_err());
        assert!(expected_csp(&json!({ "storageUrl": "https://u@relay" })).is_err());
    }

    #[test]
    fn a_looser_content_policy_fails() {
        for csp in [
            "default-src 'self'; script-src 'self' 'unsafe-inline'; connect-src 'self' ipc: http://ipc.localhost; object-src 'none'",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost https:; object-src 'none'",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; object-src 'none'; frame-src https:",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; object-src 'none'; child-src *",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost",
            "default-src *; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; object-src 'none'",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; object-src 'none'; script-src 'unsafe-eval'",
        ] {
            let p = problems(|c, _| c["app"]["security"]["csp"] = json!(csp));
            assert!(!p.is_empty(), "{csp}");
        }
        assert!(!problems(|c, _| c["app"]["security"]["csp"] = Value::Null).is_empty());
        let p = problems(|c, _| c["app"]["security"]["dangerousDisableAssetCspModification"] = json!(true));
        assert!(!p.is_empty());
    }

    #[test]
    fn a_remote_capability_fails() {
        let p = problems(|_, k| k[0].1["remote"] = json!({ "urls": ["https://*.example.com"] }));
        assert_eq!(p, vec!["main.json: a remote section"]);
    }

    #[test]
    fn updater_permissions_fail() {
        for perm in ["updater:default", "updater:allow-check", "core:default", "autostart:allow-enable"] {
            let p = problems(|_, k| k[0].1["permissions"].as_array_mut().unwrap().push(json!(perm)));
            assert_eq!(p.len(), 1, "{perm}");
        }
        let p = problems(|_, k| {
            k[0].1["permissions"]
                .as_array_mut()
                .unwrap()
                .push(json!({ "identifier": "allow-status", "allow": [] }))
        });
        assert_eq!(p.len(), 1);
    }

    #[test]
    fn the_updater_must_want_signed_versions_and_refuse_downgrades() {
        assert!(!problems(|c, _| c["plugins"]["updater"]["requireSignedVersion"] = json!(false)).is_empty());
        assert!(!problems(|c, _| { c["plugins"]["updater"].as_object_mut().unwrap().remove("requireSignedVersion"); }).is_empty());
        assert!(!problems(|c, _| c["plugins"]["updater"]["allowDowngrades"] = json!(true)).is_empty());
        assert!(!problems(|c, _| c["plugins"]["updater"]["endpoints"] = json!(["https://x/latest.json"])).is_empty());
        assert!(!problems(|c, _| c["plugins"]["updater"]["pubkey"] = json!("")).is_empty());
    }

    #[test]
    fn isolation_off_fails() {
        assert!(!problems(|c, _| c["app"]["security"]["pattern"] = json!({ "use": "brownfield" })).is_empty());
        assert!(!problems(|c, _| { c["app"]["security"].as_object_mut().unwrap().remove("pattern"); }).is_empty());
    }

    #[test]
    fn remote_pages_fail() {
        assert!(!problems(|c, _| c["build"]["devUrl"] = json!("http://localhost:1420")).is_empty());
        assert!(!problems(|c, _| c["build"]["frontendDist"] = json!("https://example.com")).is_empty());
        assert!(!problems(|c, _| c["app"]["windows"][0]["url"] = json!("https://example.com")).is_empty());
        assert!(!problems(|_, k| k[0].1["windows"] = json!(["main", "other"])).is_empty());
        assert!(!problems(|_, k| k.clear()).is_empty());
    }
}
