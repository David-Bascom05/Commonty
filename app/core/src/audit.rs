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

/// No frame-src: it must name Tauri's own isolation frame, whose origin (a
/// scheme new in every build) cannot be written here. The app adds the whole
/// line as it starts (`frame_src`, app/tauri/src/live.rs).
/// `img-src photo:`: Photos' pictures, served by the app itself from this
/// device (photos.rs); nothing remote. `connect-src photo:` and
/// `media-src blob:`: its videos, whose bytes the page reads from the same
/// place and plays through a MediaSource (shared/video/video.js).
/// `img-src pdf:`: a PDF's pages as pictures, drawn by the app itself
/// (commonty-shared-pdf); nothing remote.
/// `img-src data:`: a message's own images, which the app decodes and hands
/// the mail frame as data (crate::message); nothing remote. The mail frame's
/// one script by its hash, as the frame inherits this policy and must be
/// allowed it here too (crate::message::FRAME_SCRIPT)
pub fn expected_csp(fleet: &Value) -> Result<String, String> {
    let mut connect = vec!["'self'", "ipc:", "http://ipc.localhost", "photo:", "http://photo.localhost"]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
    connect.extend(fleet_origins(fleet)?);
    Ok(format!(
        "default-src 'self'; script-src 'self' {}; connect-src {}; img-src 'self' data: photo: http://photo.localhost pdf: http://pdf.localhost; media-src blob:; object-src 'none'",
        crate::message::FRAME_SCRIPT_HASH,
        connect.join(" ")
    ))
}

/// What a frame in the window may load: Tauri's own isolation frame, and the
/// app's page that holds a website the person asked to see
/// (docs/design/pages.md, Live content; app/tauri/src/live.rs). No website
/// itself, as mail's frame has this policy too, and not `'self'`
pub fn frame_src(isolation: &str, live: &str) -> String {
    format!("; frame-src {isolation} {live}")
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

/// The tags of `name` in a page, each as written between `<` and `>`
fn tags<'a>(page: &'a str, name: &str) -> Vec<&'a str> {
    let lower = page.to_ascii_lowercase();
    let open = format!("<{name}");
    lower
        .match_indices(&open)
        .filter(|(i, _)| {
            lower[i + open.len()..].starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
        })
        .map(|(i, _)| &page[i..i + page[i..].find('>').unwrap_or(page.len() - i)])
        .collect()
}

/// How the page's code checks a message is the mail frame's: the one use of
/// the frame's window it may make
pub const FRAME_SENDER: &str = "!e.source || e.source !== frame.contentWindow";

/// Words the page's code never uses, its own or a vendored file's: making a
/// frame (by any quote, or by the kit's `el`), loosening a sandbox, reaching
/// into a frame's document, writing markup into the page or opening windows
const NEVER: &[&str] = &[
    "createElement(\"iframe", "createElement('iframe", "createElement(`iframe",
    "createElement(\"frame", "createElement('frame", "createElement(`frame",
    "createElement(\"object", "createElement('object", "createElement(`object",
    "createElement(\"embed", "createElement('embed", "createElement(`embed",
    "\"iframe\"", "'iframe'", "`iframe`", "\"frame\"", "'frame'", "`frame`", "\"frameset\"", "\"embed\"", "'embed'",
    "`embed`", "\"portal\"", "\"fencedframe\"",
    "sandbox", "outerHTML", "insertAdjacentHTML", "document.write", "createContextualFragment", "contentDocument",
    "window.open",
];

/// Words the app's own code never uses either; a pinned vendored file may,
/// exactly as often as its review found (VENDORED)
const REVIEWED: &[&str] = &["allow-", "innerHTML", "DOMParser", "setAttribute", "postMessage", ".src =", ".src="];

/// A vendored script let use the REVIEWED words: its bytes pinned, each
/// word's count as reviewed. Any other byte, or any count changed, fails;
/// NEVER, `contentWindow` and `srcdoc` stay banned in it outright
pub struct Vendored {
    pub name: &'static str,
    pub sha256: &'static str,
    pub words: &'static [(&'static str, usize)],
}

/// MapLibre GL JS 6.22.0 (app/web/vendor/maplibre/VENDOR), reviewed
/// 2026-12-10: `allow-` only in the style's `*-allow-overlap` keys;
/// `setAttribute` and `.src=` on its own elements (aria, role, tabindex,
/// images); `postMessage` to its own workers and a MessageChannel;
/// `innerHTML` in Popup.setHTML, which the app never calls; `DOMParser` in
/// its attribution control, which the app turns off. Its blob-worker and
/// `eval` fallbacks are refused by the content policy (script-src 'self')
pub const VENDORED: &[Vendored] = &[
    Vendored {
        name: "vendor/maplibre/maplibre-gl.mjs",
        sha256: "69aabd76b8f12c0ea23ad7baa1aa2450bf03779260c27cec184c17db25468dbc",
        words: &[("allow-", 14), ("innerHTML", 1), ("DOMParser", 1), ("setAttribute", 36), ("postMessage", 4), (".src=", 5)],
    },
    Vendored {
        name: "vendor/maplibre/maplibre-gl-worker.mjs",
        sha256: "14531afed0d916ee11ae33d6be255a0ed815e705f4215cf7bf742c871290f850",
        words: &[("allow-", 10), ("postMessage", 4)],
    },
];

/// The app's own workers, which no frame can be: each file's one way of
/// posting to its worker, or as the worker back to the page, as often as
/// reviewed. Any other `postMessage` in the app's code still fails
///
/// A new worker is reviewed and listed here first. The file viewers'
/// (docs/design/previews.md), reviewed 2026-12-25: a file's bytes and its
/// kind go in, a picture's numbers or a sentence shown as text come out;
/// tests/web/preview.test.mjs holds the worker to reaching nothing else.
/// Reviewed again 2026-12-26: a row's number for a line found, the sum of the
/// bytes, chosen cells as words for the clipboard, a changed sheet's size
///
/// The box of Monty's own (docs/design/monty.md, Mania mode; app/web/monty/box),
/// reviewed 2026-12-29: his program as text and the seconds of a frame go in;
/// two pictures, checked numbers for his face, and his words shown as text
/// come out, all by the one call at worker.js's end.
/// tests/web/monty_box.test.mjs holds the worker to reaching nothing else
pub const OWN_WORKER_CALLS: &[(&str, &str, usize)] =
    &[
        ("monty/box/box.js", "worker.postMessage(", 2),
        ("monty/box/worker.js", "postMessage(", 1),
        ("shared/preview/fg-worker.js", "postMessage(", 1),
        ("shared/preview/open.js", "worker?.postMessage(", 3),
        ("shared/preview/paper-worker.js", "postMessage(", 5),
        ("shared/preview/picture-worker.js", "postMessage(", 1),
        ("shared/preview/plan-worker.js", "postMessage(", 3),
        ("shared/preview/read/given.js", "postMessage(", 1),
        ("shared/preview/sheets-worker.js", "postMessage(", 9),
        ("shared/preview/solid-worker.js", "postMessage(", 1),
        ("shared/preview/table-worker.js", "postMessage(", 4),
    ];

/// The one file of the app's that makes a frame, for a website the person asked
/// to see (docs/design/pages.md, Live content). It is held to `live_frame`, and
/// pinned by its bytes besides: changed, it is read again before its sum is
/// written here
pub const LIVE: (&str, &str) = ("shared/embed-frame.js", "d4d634cb1bff5f33efc6d7f40ee32546f33acecbbc8953ce79e4b3db54a6530e");

/// What LIVE's file says, each exactly once: what is true of the frame it makes.
/// `allow-same-origin` leaves the frame the origin of its address, which the
/// second line holds to the app's `live:` pages, never the window's own
const FRAME_SAYS: &[(&str, &str)] = &[
    ("one frame", "document.createElement(\"iframe\")"),
    ("its address one of live.rs's", "if (!/^(live:\\/\\/localhost|http:\\/\\/live\\.localhost)\\/[0-9a-f]{32}$/.test(src)) throw "),
    ("a fixed sandbox", "f.setAttribute(\"sandbox\", \"allow-scripts allow-same-origin\");"),
    ("no referrer", "f.setAttribute(\"referrerpolicy\", \"no-referrer\");"),
    ("never on Android", "function made(src, title) {\n  if (/android/i.test(navigator.userAgent)) throw "),
    ("https alone", "if (!url.startsWith(\"https://\")) throw "),
    ("made by a press alone", "onclick: async () => {\n  try {\n    if (!url.startsWith(\"https://\")) throw new Error(\"Only a website over https can be shown here\");\n    put(made(await ask(url), title));\n"),
    ("a site's messages stopped before any other listener", "window.addEventListener(\"message\", (e) => { if (strange(e.source)) e.stopImmediatePropagation(); }, true);"),
];
/// How often it may use a word that could make it another frame, or a second
/// way to one. `setAttribute` twice: the sandbox and the referrer, so no `allow`
const FRAME_WORDS: &[(&str, usize)] = &[
    ("createElement", 1), ("iframe", 1), ("sandbox", 1), ("allow-", 2), ("setAttribute", 2), (".allow", 0), (".src =", 1), (".src=", 0),
    ("made(", 2), ("export", 1), ("import ", 1), ("import(", 0), ("contentWindow", 1), ("addEventListener", 1),
    ("mail-html", 0), ("srcdoc", 0), ("contentDocument", 0), ("innerHTML", 0), ("outerHTML", 0), ("insertAdjacentHTML", 0), ("document.write", 0),
    ("createContextualFragment", 0), ("DOMParser", 0), ("postMessage", 0), ("window.open", 0), ("eval(", 0), ("Function(", 0), ("__TAURI", 0),
];

/// Problems with the file that makes a website's frame
fn live_frame(name: &str, text: &str) -> Vec<String> {
    let says = FRAME_SAYS.iter().filter(|(_, line)| text.matches(line).count() != 1).map(|(what, _)| format!("{name} does not hold to: {what}"));
    let words = FRAME_WORDS.iter().map(|(w, n)| (w, n, text.matches(w).count())).filter(|(_, n, found)| *n != found);
    says.chain(words.map(|(w, n, found)| format!("{name} uses {w} {found} times, reviewed {n}"))).collect()
}

fn vendored(v: &Vendored, text: &str) -> Vec<String> {
    use sha2::{Digest, Sha256};
    let mut bad = Vec::new();
    let sum: String = Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    if sum != v.sha256 {
        bad.push(format!("{} is not the reviewed file (sha256 {sum})", v.name));
    }
    for word in NEVER.iter().chain(&["contentWindow", "srcdoc"]) {
        if text.contains(word) {
            bad.push(format!("{} uses {word}", v.name));
        }
    }
    for word in REVIEWED {
        let reviewed = v.words.iter().find(|(w, _)| w == word).map_or(0, |(_, n)| *n);
        let found = text.matches(word).count();
        if found != reviewed {
            bad.push(format!("{} uses {word} {found} times, reviewed {reviewed}", v.name));
        }
    }
    bad
}

/// The window's page held to the mail frame's rules (docs/design/email.md,
/// Reading): one frame, `mail-html`, sandboxed with scripts alone allowed
/// (the app's one script, by the frame's policy; no same origin, no forms,
/// popups or navigation), its document only what the app cleaned (srcdoc,
/// never a source); no other frame, object or embed; and the page's code
/// (but LIVE's one file) never makes a frame, loosens the sandbox, reaches into the frame (its
/// window only compared with a message's sender), posts to it or writes
/// markup. `scripts` are every script of the page by its path under the
/// page's folder; a VENDORED one is held to its review instead
pub fn audit_page(html: &str, scripts: &[(&str, &str)]) -> Vec<String> {
    audit_page_with(html, scripts, OWN_WORKER_CALLS)
}

/// `audit_page` with the table of the app's own workers' calls given (the
/// tests' own, to hold the mechanism to its promise)
fn audit_page_with(html: &str, scripts: &[(&str, &str)], worker_calls: &[(&str, &str, usize)]) -> Vec<String> {
    let mut bad = Vec::new();
    let mut no = |cond: bool, why: String| {
        if cond {
            bad.push(why);
        }
    };
    let frames = tags(html, "iframe");
    no(frames.len() != 1, format!("the page has {} frames, not the one mail frame", frames.len()));
    for f in &frames {
        let words: Vec<&str> = f.split_ascii_whitespace().collect();
        no(!words.contains(&"id=\"mail-html\""), format!("a frame other than mail-html: {f}"));
        no(
            !words.contains(&"sandbox=\"allow-scripts\""),
            format!("the mail frame is not sandboxed with scripts alone allowed: {f}"),
        );
        let lower = f.to_ascii_lowercase();
        no(
            lower.matches("sandbox").count() != 1 || lower.matches("allow-").count() != 1,
            format!("the mail frame's sandbox allows more than scripts: {f}"),
        );
        for attr in [" src=", " srcdoc=", " allow=", " name="] {
            no(lower.contains(attr), format!("the mail frame has {}: {f}", attr.trim()));
        }
    }
    for t in ["frame", "frameset", "object", "embed", "portal", "fencedframe"] {
        no(!tags(html, t).is_empty(), format!("the page has <{t}>"));
    }
    let mut js = String::new();
    for (name, text) in scripts {
        if *name == LIVE.0 {
            use sha2::{Digest, Sha256};
            let sum: String = Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
            no(sum != LIVE.1, format!("{name} is not the reviewed file (sha256 {sum})"));
            live_frame(name, text).into_iter().for_each(|why| no(true, why));
            continue;
        }
        match VENDORED.iter().find(|v| v.name == *name) {
            Some(v) => vendored(v, text).into_iter().for_each(|why| no(true, why)),
            None => {
                let mut text = text.to_string();
                for (file, call, reviewed) in worker_calls.iter().filter(|(f, _, _)| f == name) {
                    let found = text.matches(call).count();
                    no(found != *reviewed, format!("{file} makes {call} {found} times, reviewed {reviewed}"));
                    text = text.replace(call, "");
                }
                js.push_str(&text);
                js.push('\n');
            }
        }
    }
    for word in NEVER.iter().chain(REVIEWED) {
        no(js.contains(word), format!("the page's code uses {word}"));
    }
    // the frame's window, only to know a message came from it
    no(
        js.matches("contentWindow").count() != js.matches(FRAME_SENDER).count(),
        "the page's code reaches into the mail frame".into(),
    );
    let srcdoc = js.matches(".srcdoc").count();
    no(
        srcdoc != js.matches("$(\"mail-html\").srcdoc = ").count(),
        "the page's code sets a srcdoc other than the mail frame's".into(),
    );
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
                    "csp": format!("default-src 'self'; script-src 'self' {}; connect-src 'self' ipc: http://ipc.localhost photo: http://photo.localhost; img-src 'self' data: photo: http://photo.localhost pdf: http://pdf.localhost; media-src blob:; object-src 'none'", crate::message::FRAME_SCRIPT_HASH),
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
        assert!(expected_csp(&fleet).unwrap().contains("http://photo.localhost https://relay.example.dev;"));
        assert!(!audit(&conf(), &caps(), &fleet).is_empty());
        assert!(expected_csp(&json!({ "storageUrl": "http://relay" })).is_err());
        assert!(expected_csp(&json!({ "storageUrl": "https://u@relay" })).is_err());
    }

    #[test]
    fn a_looser_content_policy_fails() {
        for csp in [
            "default-src 'self'; script-src 'self' 'unsafe-inline'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' data: photo: http://photo.localhost; object-src 'none'",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost https:; img-src 'self' data: photo: http://photo.localhost; object-src 'none'",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' data: photo: http://photo.localhost; object-src 'none'; frame-src https:",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' data: photo: http://photo.localhost; object-src 'none'; child-src *",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' data:",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost photo: http://photo.localhost; img-src 'self' data: photo: http://photo.localhost; media-src *; object-src 'none'",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src * data:; object-src 'none'",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' data: https:; object-src 'none'",
            "default-src *; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' data: photo: http://photo.localhost; object-src 'none'",
            "default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' data: photo: http://photo.localhost; object-src 'none'; script-src 'unsafe-eval'",
        ] {
            let p = problems(|c, _| c["app"]["security"]["csp"] = json!(csp));
            assert!(!p.is_empty(), "{csp}");
        }
        // the frame's script by its hash, and no other
        let hash = crate::message::FRAME_SCRIPT_HASH;
        for script in ["'self'".to_string(), format!("'self' {hash} 'sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA='"), format!("'self' {hash} 'unsafe-inline'")] {
            let csp = format!("default-src 'self'; script-src {script}; connect-src 'self' ipc: http://ipc.localhost; img-src 'self' data: photo: http://photo.localhost; object-src 'none'");
            assert!(!problems(|c, _| c["app"]["security"]["csp"] = json!(csp)).is_empty(), "{csp}");
        }
        assert!(!problems(|c, _| c["app"]["security"]["csp"] = Value::Null).is_empty());
        let p = problems(|c, _| c["app"]["security"]["dangerousDisableAssetCspModification"] = json!(true));
        assert!(!p.is_empty());
    }

    #[test]
    fn only_the_reviewed_file_makes_a_frame() {
        let live = include_str!("../../web/shared/embed-frame.js");
        assert_eq!(audit_page(PAGE, &[("app.js", CODE), (LIVE.0, live)]), Vec::<String>::new());
        // a byte more
        assert!(!audit_page(PAGE, &[("app.js", CODE), (LIVE.0, &format!("{live} "))]).is_empty());
        // a second file with the same bytes, of the same name elsewhere, or with a frame of its own
        for (name, code) in [("shared/other.js", live), ("shared/live.js", live), ("screens/pages/embed-frame.js", live), ("screens/pages/live.js", "const f = document.createElement(\"iframe\");"), ("screens/pages/live.js", "el(\"iframe\")")] {
            assert!(!audit_page(PAGE, &[("app.js", CODE), (LIVE.0, live), (name, code)]).is_empty(), "{name}: {code}");
        }
        assert_eq!(frame_src("isolation-x://localhost", "live://localhost"), "; frame-src isolation-x://localhost live://localhost");
    }

    // each by the rules alone, whatever sum is written beside the name
    #[test]
    fn the_file_with_the_frame_is_held_to_its_rules() {
        let live = include_str!("../../web/shared/embed-frame.js");
        assert_eq!(live_frame("x", live), Vec::<String>::new());
        let sandbox = "\"allow-scripts allow-same-origin\"";
        for more in ["allow-top-navigation", "allow-top-navigation-by-user-activation", "allow-popups", "allow-forms", "allow-modals", "allow-downloads", "downloads"] {
            let bad = live_frame("x", &live.replace(sandbox, &format!("\"allow-scripts allow-same-origin {more}\"")));
            assert!(bad.iter().any(|b| b.contains("a fixed sandbox")), "{more}: {bad:?}");
        }
        for (from, to) in [
            ("  f.setAttribute(\"sandbox\", \"allow-scripts allow-same-origin\");\n", ""),
            (sandbox, "words"),
            ("\"no-referrer\"", "\"origin\""),
            ("  f.title = title;", "  f.title = title;\n  f.setAttribute(\"allow\", \"camera\");"),
            ("  f.title = title;", "  f.title = title;\n  f.allow = \"camera\";"),
            ("  f.title = title;", "  f.title = title;\n  f.removeAttribute(\"sandbox\");"),
            ("  f.title = title;", "  f.title = title;\n  f.srcdoc = title;"),
            ("(live:\\/\\/localhost|", "(live:\\/\\/localhost|tauri:\\/\\/localhost|"),
            ("/android/i", "/never/i"),
            ("startsWith(\"https://\")", "startsWith(\"http\")"),
            ("function made(", "export function made("),
            ("const shown = new Set();", "const shown = new Set();\nmade(\"x\", \"y\");"),
            ("const shown = new Set();", "const shown = new Set([document.getElementById(\"mail-html\")]);"),
            ("if (strange(e.source)) e.stop", "if (false) e.stop"),
        ] {
            assert!(live.contains(from), "{from}");
            assert!(!live_frame("x", &live.replacen(from, to, 1)).is_empty(), "{from} -> {to}");
        }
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

    const PAGE: &str = r#"<main><iframe id="mail-html" sandbox="allow-scripts" referrerpolicy="no-referrer" title="x" hidden></iframe><pre></pre></main>"#;
    const CODE: &str = r#"$("mail-html").srcdoc = m.html ?? "";
window.addEventListener("message", (e) => { if (!e.source || e.source !== frame.contentWindow) return; });"#;

    #[test]
    fn the_mail_frame_holds() {
        assert_eq!(audit_page(PAGE, &[("app.js", CODE)]), Vec::<String>::new());
    }

    #[test]
    fn a_looser_mail_frame_fails() {
        for page in [
            PAGE.replace(r#"sandbox="allow-scripts""#, ""),
            PAGE.replace(r#"sandbox="allow-scripts""#, r#"sandbox="""#),
            PAGE.replace(r#"sandbox="allow-scripts""#, "sandbox"),
            PAGE.replace(r#"sandbox="allow-scripts""#, r#"sandbox="allow-scripts allow-same-origin""#),
            PAGE.replace(r#"sandbox="allow-scripts""#, r#"sandbox="allow-same-origin allow-scripts""#),
            PAGE.replace(r#"sandbox="allow-scripts""#, r#"sandbox="allow-same-origin""#),
            PAGE.replace(r#"sandbox="allow-scripts""#, r#"sandbox="allow-scripts allow-popups""#),
            PAGE.replace(r#"sandbox="allow-scripts""#, r#"sandbox="allow-scripts allow-top-navigation""#),
            PAGE.replace(r#"sandbox="allow-scripts""#, r#"sandbox="allow-scripts allow-forms""#),
            PAGE.replace(r#"sandbox="allow-scripts""#, r#"sandbox="allow-scripts" sandbox="allow-same-origin""#),
            PAGE.replace(r#"sandbox="allow-scripts""#, r#"sandbox="allow-scripts" allow-same-origin"#),
            PAGE.replace(r#"sandbox="allow-scripts""#, r#"SANDBOX="allow-forms""#),
            PAGE.replace("<iframe ", r#"<iframe src="https://example.com" "#),
            PAGE.replace("<iframe ", r#"<iframe srcdoc="<script>x</script>" "#),
            PAGE.replace("<iframe ", r#"<iframe allow="camera" "#),
            PAGE.replace("mail-html", "other"),
            format!("{PAGE}<iframe id=\"mail-html\" sandbox=\"allow-scripts\"></iframe>"),
            format!("{PAGE}<IFRAME src=x>"),
            format!("{PAGE}<object data=x></object>"),
            format!("{PAGE}<embed src=x>"),
            format!("{PAGE}<frame src=x>"),
            PAGE.replace("<iframe", "<span").replace("</iframe>", "</span>"),
        ] {
            assert!(!audit_page(&page, &[("app.js", CODE)]).is_empty(), "{page}");
        }
        assert!(audit_page(&format!("{PAGE}<iframely>"), &[("app.js", CODE)]).is_empty(), "only frames are frames");
    }

    #[test]
    fn page_code_that_loosens_the_frame_fails() {
        for code in [
            r#"$("mail-html").sandbox = "allow-scripts";"#,
            r#"$("mail-html").removeAttribute("sandbox");"#,
            r#"$("mail-html").setAttribute("src", u);"#,
            r#"$("mail-html").src = u;"#,
            r#"const f = document.createElement("iframe");"#,
            r#"$("mail-text").innerHTML = m.html;"#,
            r#"$("mail-html").contentWindow.document.body.append(x);"#,
            r#"frame.contentWindow.postMessage(x, "*");"#,
            r#"const w = frame.contentWindow;"#,
            r#"$("other").srcdoc = m.html;"#,
            r#"x.insertAdjacentHTML("beforeend", m.html);"#,
            r#"window.open(url);"#,
        ] {
            assert!(!audit_page(PAGE, &[("app.js", CODE), ("other.js", code)]).is_empty(), "{code}");
        }
    }

    #[test]
    fn the_kit_making_a_frame_fails() {
        for code in [r#"el("iframe", { srcdoc: x })"#, "document.createElement(`iframe`)", r#"el('embed')"#] {
            assert!(!audit_page(PAGE, &[("app.js", CODE), ("other.js", code)]).is_empty(), "{code}");
        }
    }

    fn pin(text: &str, words: &'static [(&'static str, usize)]) -> Vendored {
        use sha2::{Digest, Sha256};
        let sum: String = Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        Vendored { name: "vendor/x.mjs", sha256: Box::leak(sum.into_boxed_str()), words }
    }

    // a worker of the app's own may be posted to, by the reviewed call
    // alone, as often as reviewed; nothing else in its file or any other
    #[test]
    fn the_apps_own_worker_calls_are_held_to_their_review() {
        // a table of the test's own
        const REVIEWED: &[(&str, &str, usize)] = &[
            ("screens/photos/photos.js", "worker.postMessage(", 1),
            ("screens/photos/tiles.js", "self.postMessage(", 3),
        ];
        let page = |name: &'static str, text: &'static str| audit_page_with(PAGE, &[("main.js", CODE), (name, text)], REVIEWED);
        assert_eq!(page("screens/photos/photos.js", "worker.postMessage({ job });"), Vec::<String>::new());
        assert_eq!(page("screens/photos/tiles.js", "self.postMessage(a); self.postMessage(b); self.postMessage(c, [c]);"), Vec::<String>::new());
        assert!(!page("screens/photos/photos.js", "worker.postMessage(a); worker.postMessage(b);").is_empty(), "more than reviewed");
        assert!(!page("screens/photos/photos.js", "worker.postMessage(a); frame.contentWindow.postMessage(x, '*');").is_empty());
        assert!(!page("screens/photos/photos.js", "worker.postMessage(a); parent.postMessage(x, '*');").is_empty());
        assert!(!page("screens/other.js", "worker.postMessage(a);").is_empty(), "another file");
    }

    // an unlisted worker, or one call more than listed, still fails
    #[test]
    fn the_app_has_no_worker_of_its_own_unreviewed() {
        for (file, call, reviewed) in OWN_WORKER_CALLS {
            let calls = |n: usize| format!("{call}x);").repeat(n);
            assert_eq!(audit_page(PAGE, &[("main.js", CODE), (file, &calls(*reviewed))]), Vec::<String>::new());
            assert!(!audit_page(PAGE, &[("main.js", CODE), (file, &calls(reviewed + 1))]).is_empty(), "{file}: one more");
            assert!(!audit_page(PAGE, &[("main.js", CODE), ("shared/other.js", &calls(*reviewed))]).is_empty(), "{call} elsewhere");
        }
        assert!(!audit_page(PAGE, &[("main.js", CODE), ("screens/photos/photos.js", "worker.postMessage({ job });")]).is_empty());
    }

    #[test]
    fn a_vendored_file_is_held_to_its_review() {
        const TEXT: &str = "a.setAttribute(`role`,`region`);w.postMessage(m);";
        const WORDS: &[(&str, usize)] = &[("setAttribute", 1), ("postMessage", 1)];
        let v = pin(TEXT, WORDS);
        assert_eq!(vendored(&v, TEXT), Vec::<String>::new());
        // one byte more; a count not as reviewed
        assert!(!vendored(&v, &format!("{TEXT} ")).is_empty());
        assert!(!vendored(&Vendored { words: &[("setAttribute", 1)], ..pin(TEXT, WORDS) }, TEXT).is_empty());
        // banned outright even in the pinned bytes
        for word in ["document.createElement(`iframe`)", "f.contentWindow", "f.srcdoc=x", "window.open(u)", "x.outerHTML=y"] {
            let text = format!("{TEXT}{word}");
            assert!(!vendored(&pin(&text, WORDS), &text).is_empty(), "{word}");
        }
    }

    #[test]
    fn only_a_pinned_path_is_let_off() {
        let mut maplibre = VENDORED[0].name.to_string();
        // the same words anywhere else are the page's own
        maplibre.insert(0, '_');
        assert!(!audit_page(PAGE, &[("app.js", CODE), (&maplibre, "a.setAttribute(`x`,1)")]).is_empty());
        // at the pinned path, other bytes fail
        assert!(!audit_page(PAGE, &[("app.js", CODE), (VENDORED[0].name, "a.setAttribute(`x`,1)")]).is_empty());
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
