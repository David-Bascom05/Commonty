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
    let Some(form) = Form::read(seen) else { return Ok(json!({})) };
    let places = json!({ "user": form.user, "password": form.password });
    if !open(serve) {
        return Ok(json!({ "closed": true, "places": places }));
    }
    let (kind, who) = asked(&form.site);
    let v = serve(&json!({ "do": "fits", kind: who }))?;
    // too many sites in a minute: nobody has pressed anything, so nobody is asked
    let logins = v["logins"].as_array().ok_or("many forms were looked at just now")?;
    Ok(json!({ "site": { kind: who }, "places": places, "logins": logins }))
}

/// One login's user name and password, after the person chose it. `sure`:
/// they were told that it is saved for another host, or that the site is not
/// encrypted. `shown`: how the app or the site is named to them
pub fn give(site: &Value, id: &str, sure: bool, shown: &str, serve: Serve, confirm: Confirm) -> Result<Value, String> {
    if !open(serve) {
        return Err("Passwords is closed".into());
    }
    let mut ask = json!({ "do": "fill", "id": id, "near": sure });
    match (site["app"].as_str(), site["origin"].as_str()) {
        (Some(a), None) => ask["app"] = a.into(),
        (None, Some(o)) => ask["origin"] = o.into(),
        _ => return Err("not a site".into()),
    }
    // many logins in an hour, then the PIN of one: no more to ask
    for _ in 0..3 {
        let v = serve(&ask)?;
        let q = &v["ask"];
        if q.is_null() {
            return Ok(json!({ "username": v["username"], "password": v["password"] }));
        }
        let plain = |s: &str| s.chars().filter(|c| !c.is_control()).take(80).collect::<String>();
        let words = match q["what"].as_str() {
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
        assert!(give(&json!({ "origin": "https://bank.example" }), "a", false, "x", &mut |a| match a["do"].as_str() { Some("status") => Ok(json!({ "open": false })), _ => panic!("asked while closed") }, &mut |_| panic!("the person asked")).is_err());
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
    fn a_login_that_asks_is_given_after_the_persons_yes_alone() {
        for yes in [true, false] {
            let (mut proved, mut words) = (false, vec![]);
            let got = give(&json!({ "app": "org.example.App" }), "a", false, "Example", &mut |a| Ok(match a["do"].as_str() {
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
