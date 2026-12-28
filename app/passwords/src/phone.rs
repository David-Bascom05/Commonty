//! Filling on a phone (docs/design/passwords.md, Filling on a phone): what the
//! system's own autofill is answered, from what it says is on the screen. The
//! phone's side (app/android, FillService) hands that over and shows what
//! comes back; which form, whose, and which logins is decided here and in
//! commonty-passwords. `serve` is the device's Passwords, `confirm` the
//! phone's own check of the person, in words they read
use commonty_passwords::fit::Site;
use commonty_passwords::form::Form;
use serde_json::{json, Value};

type Serve<'a> = &'a mut dyn FnMut(&Value) -> Result<Value, String>;
type Confirm<'a> = &'a mut dyn FnMut(&str) -> Result<(), String>;

fn asked(site: &Site) -> (&'static str, String) {
    if site.app { ("app", site.host.clone()) } else { ("origin", site.address()) }
}

fn open(serve: Serve) -> bool {
    serve(&json!({ "do": "status" })).is_ok_and(|v| v["open"] == true)
}

/// What stands under a field: the logins that fit, without a secret, and
/// where one goes. `{"closed": true}` while Passwords is closed, which says
/// nothing of what is in it; `{}` where a login has no place
pub fn offer(seen: &Value, serve: Serve) -> Result<Value, String> {
    if let Some((site, at)) = Form::code(seen) {
        let places = json!({ "code": at });
        if !open(serve) {
            return Ok(json!({ "closed": true, "places": places }));
        }
        let (kind, who) = asked(&site);
        let v = serve(&json!({ "do": "fits", kind: who }))?;
        let logins: Vec<&Value> = v["logins"].as_array().ok_or("many forms were looked at just now")?.iter().filter(|l| l["code"] == true).collect();
        return Ok(json!({ "site": { kind: who }, "places": places, "logins": logins }));
    }
    let (read, typed) = (Form::read(seen), Form::typed(seen));
    if read.is_none() && typed.is_none() {
        return Ok(json!({}));
    }
    let spots = |f: &Form| json!({ "user": f.user, "password": f.password });
    if !open(serve) {
        return Ok(read.map_or(json!({}), |f| json!({ "closed": true, "places": spots(&f) })));
    }
    // what may be kept once it is typed; a user name alone waits for the next screen
    let save = typed.as_ref().or(read.as_ref()).map(|f| {
        let (kind, who) = asked(&f.site);
        json!({ "site": { kind: who }, "places": spots(f) })
    });
    let Some(form) = read else { return Ok(save.map_or(json!({}), |s| json!({ "save": s }))) };
    let places = spots(&form);
    let (kind, who) = asked(&form.site);
    let v = serve(&json!({ "do": "fits", kind: who }))?;
    // too many sites in a minute: nobody has pressed anything, so nobody is asked
    let logins = v["logins"].as_array().ok_or("many forms were looked at just now")?;
    Ok(json!({ "site": { kind: who }, "places": places, "logins": logins, "save": save }))
}

/// One login's user name and password, or its one-time code for so many
/// fields (`boxes`), after the person chose it. `sure`:
/// they were told that it is saved for another host, or that the site is not
/// encrypted. `shown`: how the app or the site is named to them
pub fn give(site: &Value, id: &str, boxes: Option<usize>, sure: bool, shown: &str, serve: Serve, confirm: Confirm) -> Result<Value, String> {
    if !open(serve) {
        return Err("Passwords is closed".into());
    }
    let mut ask = json!({ "do": if boxes.is_some() { "code" } else { "fill" }, "id": id, "near": sure });
    match (site["app"].as_str(), site["origin"].as_str()) {
        (Some(a), None) => ask["app"] = a.into(),
        (None, Some(o)) => ask["origin"] = o.into(),
        _ => return Err("not a site".into()),
    }
    // many logins in an hour, then the PIN of one: no more to ask
    for _ in 0..3 {
        let v = serve(&ask)?;
        let q = &v["ask"];
        if let (true, Some(n)) = (q.is_null(), boxes) {
            let code = v["code"].as_str().ok_or("no code")?;
            let parts: Vec<String> = if n == 1 { vec![code.into()] } else { code.chars().map(String::from).collect() };
            return if parts.len() == n { Ok(json!({ "code": parts })) } else { Err(format!("this login's codes have {} digits, and {n} are asked for", parts.len())) };
        }
        if q.is_null() {
            return Ok(json!({ "username": v["username"], "password": v["password"] }));
        }
        let plain = |s: &str| s.chars().filter(|c| !c.is_control()).take(80).collect::<String>();
        let words = match q["what"].as_str() {
            Some("pin") if boxes.is_some() => format!("Fill the code of \u{201c}{}\u{201d} in {}", plain(q["name"].as_str().unwrap_or_default()), plain(shown)),
            Some("pin") => format!("Fill \u{201c}{}\u{201d} in {}", plain(q["name"].as_str().unwrap_or_default()), plain(shown)),
            Some("logins") => format!("Fill more than {} logins in an hour", q["most"].as_u64().unwrap_or(0)),
            _ => return Err("not a question".into()),
        };
        let yes = confirm(&words);
        let mut said = ask.clone();
        said["do"] = "answered".into();
        said["what"] = q["what"].clone();
        said["yes"] = yes.is_ok().into();
        serve(&said)?;
        yes?;
    }
    Err("asked too often".into())
}

/// A login the person typed and said yes to keeping, when the system asked.
/// `as_`: what they chose since, a login's id to change or "yes"; without it
/// a new one is kept at once, and what would touch a login already there comes
/// back as a question. `name`: what a new one is called
pub fn keep(site: &Value, user: &str, password: &str, name: &str, as_: Option<&str>, serve: Serve) -> Result<Value, String> {
    if !open(serve) {
        return Err("Not saved: Commonty is locked".into());
    }
    let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
    let mut ask = json!({ "do": "known", "user": user, "password": password, "name": name });
    match (site["app"].as_str(), site["origin"].as_str()) {
        (Some(a), None) => ask["app"] = a.into(),
        (None, Some(o)) => ask["origin"] = o.into(),
        _ => return Err("not a site".into()),
    }
    if as_.is_none() {
        let v = serve(&ask)?;
        match v["state"].as_str() {
            Some("new") => {}
            // there already, or one that asks for its PIN and is never compared: which of the two is not known here
            Some("same") => return Ok(json!({ "same": true })),
            Some("changed" | "elsewhere") => return Ok(v),
            _ => return Err("Not saved: many sites were looked at just now. Try again in a minute".into()),
        }
    }
    ask["do"] = "keep".into();
    if let Some(id) = as_.filter(|a| *a != "yes") {
        ask["id"] = id.into();
    }
    serve(&ask)?;
    Ok(json!({ "saved": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(app: &str, browser: bool, host: &str) -> Value {
        json!({ "app": app, "browser": browser, "fields": [
            { "auto": "username", "type": "text", "input": 0xa1, "host": host, "scheme": "https" },
            { "auto": "current-password", "type": "password", "input": 0xe1, "host": host, "scheme": "https", "focused": true } ] })
    }

    #[test]
    fn closed_says_nothing_of_what_is_in_it() {
        let mut asked = vec![];
        let v = offer(&form("com.android.chrome", true, "bank.example"), &mut |a| {
            asked.push(a["do"].clone());
            Ok(json!({ "open": false }))
        }).unwrap();
        assert_eq!((v, asked), (json!({ "closed": true, "places": { "user": 0, "password": 1 } }), vec![json!("status")]));
        assert!(give(&json!({ "origin": "https://bank.example" }), "a", None, false, "x", &mut |a| match a["do"].as_str() { Some("status") => Ok(json!({ "open": false })), _ => panic!("asked while closed") }, &mut |_| panic!("the person asked")).is_err());
    }

    #[test]
    fn a_page_in_an_app_is_that_app() {
        for (app, browser, want) in [("com.android.chrome", true, json!({ "do": "fits", "origin": "https://bank.example" })), ("org.evil.app", false, json!({ "do": "fits", "app": "org.evil.app" }))] {
            let mut last = Value::Null;
            offer(&form(app, browser, "bank.example"), &mut |a| {
                last = a.clone();
                Ok(json!({ "open": true, "logins": [] }))
            }).unwrap();
            assert_eq!(last, want);
        }
        // no form a login goes into: nothing is asked at all
        assert_eq!(offer(&json!({ "app": "a.b", "fields": [{ "input": 1, "id": "message", "focused": true }] }), &mut |_| panic!("asked")).unwrap(), json!({}));
    }

    #[test]
    fn a_code_is_offered_and_split_into_its_boxes() {
        let seen = json!({ "app": "a.b", "fields": (0..6).map(|i| json!({ "input": 2, "max": 1, "focused": i == 0 })).collect::<Vec<_>>() });
        let v = offer(&seen, &mut |a| Ok(match a["do"].as_str() { Some("status") => json!({ "open": true }), _ => json!({ "logins": [{ "id": "a", "code": true }, { "id": "b", "code": false }] }) })).unwrap();
        assert_eq!((v["logins"].clone(), v["places"].clone(), v["save"].is_null()), (json!([{ "id": "a", "code": true }]), json!({ "code": [0, 1, 2, 3, 4, 5] }), true));
        assert_eq!(offer(&seen, &mut |_| Ok(json!({ "open": false }))).unwrap()["closed"], true);
        let code = |n: usize| give(&json!({ "app": "a.b" }), "a", Some(n), false, "Ab", &mut |a| Ok(match a["do"].as_str() {
            Some("status") => json!({ "open": true }),
            Some("code") => json!({ "code": "287082" }),
            _ => panic!("not the password"),
        }), &mut |_| Ok(()));
        assert_eq!((code(1).unwrap(), code(6).unwrap()), (json!({ "code": ["287082"] }), json!({ "code": ["2", "8", "7", "0", "8", "2"] })));
        assert!(code(8).unwrap_err().contains("6 digits"));
    }

    #[test]
    fn what_was_typed_is_kept_or_asked_about() {
        let site = json!({ "app": "org.example.App" });
        for (state, as_, want, kept) in [
            (json!({ "state": "new" }), None, json!({ "saved": true }), true),
            (json!({ "state": "same" }), None, json!({ "same": true }), false),
            (json!({ "state": "changed", "logins": [] }), None, json!({ "state": "changed", "logins": [] }), false),
            (json!({ "state": "elsewhere", "name": "Web" }), None, json!({ "state": "elsewhere", "name": "Web" }), false),
            (Value::Null, Some("yes"), json!({ "saved": true }), true),
            (Value::Null, Some("a"), json!({ "saved": true }), true),
        ] {
            let mut did = None;
            let got = keep(&site, "ana", "made-up", "Ex\nample", as_, &mut |a| Ok(match a["do"].as_str() {
                Some("status") => json!({ "open": true }),
                Some("known") => state.clone(),
                _ => {
                    did = Some(a.clone());
                    Value::Null
                }
            }));
            assert_eq!((got.unwrap(), did.is_some()), (want, kept));
            if let Some(d) = did {
                assert_eq!((&d["app"], &d["name"], d["id"].as_str()), (&json!("org.example.App"), &json!("Example"), as_.filter(|a| *a != "yes")));
            }
        }
        // locked since: nothing is asked of the vault
        assert!(keep(&site, "ana", "made-up", "", None, &mut |a| match a["do"].as_str() { Some("status") => Ok(json!({ "open": false })), _ => panic!("asked while closed") }).is_err());
        // a form to join with has nothing to fill, and is kept from
        let mut v = form("a.b", false, "");
        v["fields"][1]["auto"] = "new-password".into();
        let v = offer(&v, &mut |a| Ok(match a["do"].as_str() { Some("status") => json!({ "open": true }), _ => json!({ "logins": [] }) })).unwrap();
        assert_eq!((&v["save"], v["logins"].is_null()), (&json!({ "site": { "app": "a.b" }, "places": { "user": 0, "password": 1 } }), true));
    }

    #[test]
    fn a_login_that_asks_is_given_after_the_persons_yes_alone() {
        for yes in [true, false] {
            let (mut proved, mut words) = (false, vec![]);
            let got = give(&json!({ "app": "org.example.App" }), "a", None, false, "Example", &mut |a| Ok(match a["do"].as_str() {
                Some("status") => json!({ "open": true }),
                Some("answered") => {
                    assert_eq!((a["app"].as_str(), a["id"].as_str(), a["what"].as_str()), (Some("org.example.App"), Some("a"), Some("pin")));
                    proved = a["yes"] == true;
                    Value::Null
                }
                _ if proved => json!({ "username": "ana", "password": "made-up" }),
                _ => json!({ "ask": { "what": "pin", "name": "Ba\nnk" } }),
            }), &mut |w| {
                words.push(w.to_string());
                if yes { Ok(()) } else { Err("not confirmed".into()) }
            });
            assert_eq!(got.is_ok(), yes);
            assert_eq!(words, ["Fill \u{201c}Bank\u{201d} in Example"]);
        }
    }
}
