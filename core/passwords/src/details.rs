//! Cards and identities for the forms of a page (docs/design/extension.md,
//! Cards and addresses). They belong to no site, so every site could try for
//! one: what is told before a press says little, only the parts a form shows
//! are given, and the person is asked in Commonty's own window every time
use crate::fit::Site;
use serde_json::{json, Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Card,
    Address,
}

impl Kind {
    pub fn read(s: &str) -> Option<Kind> {
        match s {
            "card" => Some(Kind::Card),
            "address" => Some(Kind::Address),
            _ => None,
        }
    }
    fn of(r: &Value) -> Option<Kind> {
        match r["type"].as_i64()? {
            3 => Some(Kind::Card),
            4 => Some(Kind::Address),
            _ => None,
        }
    }
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default().trim()
}

// the words given that say something, one after another
fn joined(all: &[&Value], between: &str) -> String {
    all.iter().map(|v| text(v)).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(between)
}

fn digits(v: &Value) -> String {
    text(v).chars().filter(char::is_ascii_digit).collect()
}

/// The kept ones of a kind for a form on `page`: favourites first, then by
/// name; of a card its last four digits, of a person the name. None over http,
/// but on this computer itself
pub fn list<'a>(items: impl Iterator<Item = &'a Value>, page: &Site, kind: Kind) -> Vec<Value> {
    if !page.shut() {
        return Vec::new();
    }
    let mut out: Vec<(bool, String, Value)> = items
        .filter(|r| Kind::of(r) == Some(kind) && r["deletedDate"].is_null())
        .filter_map(|r| {
            let about = match kind {
                Kind::Card => {
                    let n = digits(&r["card"]["number"]);
                    // too short to be one: nothing of it is told
                    (n.len() >= 12).then(|| format!("\u{2022}\u{2022}\u{2022}\u{2022} {}", &n[n.len() - 4..]))?
                }
                Kind::Address => {
                    let i = &r["identity"];
                    if joined(&[&i["firstName"], &i["lastName"], &i["address1"], &i["city"]], "").is_empty() {
                        return None;
                    }
                    joined(&[&i["firstName"], &i["lastName"]], " ")
                }
            };
            let name = text(&r["name"]);
            Some((r["favorite"] != true, name.to_lowercase(), json!({ "id": r["id"], "name": name, "about": about, "asks": crate::fit::asks(r) })))
        })
        .collect();
    out.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    out.into_iter().map(|x| x.2).collect()
}

/// The form that asks: whose it is, the parts it shows, and the site it
/// stands in when it is a frame there, a payment company's in a shop. Both
/// sites are the browser's own record
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    pub page: Site,
    pub inside: Option<Site>,
    pub parts: Vec<String>,
}

impl Form {
    /// Of a request: `origin`, `inside` and `parts`
    pub fn read(a: &Value) -> Result<Form, String> {
        let site = |v: &Value| Site::origin(v.as_str().unwrap_or_default()).ok_or("not a site");
        let inside = if a["inside"].is_null() { None } else { Some(site(&a["inside"])?) };
        Ok(Form { page: site(&a["origin"])?, inside, parts: a["parts"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect() })
    }

    /// What a yes is for: this very site, where it stands, and these parts
    pub fn once(&self) -> String {
        let mut parts = self.parts.clone();
        parts.sort_unstable();
        format!("{} {} {}", self.page.address(), self.inside.as_ref().map(Site::address).unwrap_or_default(), parts.join(" "))
    }

    /// The hosts a no holds back
    pub fn hosts(&self) -> impl Iterator<Item = &str> {
        [Some(&self.page), self.inside.as_ref()].into_iter().flatten().map(|s| s.host.as_str())
    }
}

// what a person calls the values given, each once
fn gives(v: &Value) -> Vec<&'static str> {
    const WORDS: [(&[&str], &str); 10] = [
        (&["cardNumber"], "number"),
        (&["month", "year"], "expiry date"),
        (&["cardCode"], "security code"),
        (&["cardName"], "name on it"),
        (&["given", "family", "fullName"], "name"),
        (&["company"], "company"),
        (&["line1", "line2", "postcode", "city", "region"], "address"),
        (&["country"], "country"),
        (&["phone"], "phone number"),
        (&["email"], "e-mail address"),
    ];
    WORDS.iter().filter(|(keys, _)| keys.iter().any(|k| !v[*k].is_null())).map(|(_, w)| *w).collect()
}

/// Whether `r` may be given to that form, and what is asked before: the site
/// that gets it, the one it stands in, and every kind of thing it gets. A
/// frame gets cards alone, and only where all is encrypted
pub fn question(r: &Value, form: &Form) -> Result<Value, String> {
    let (page, parts) = (&form.page, form.parts.iter().map(String::as_str).collect::<Vec<_>>());
    let kind = Kind::of(r).filter(|_| r["deletedDate"].is_null()).ok_or("neither a card nor an identity")?;
    if !page.shut() || form.inside.as_ref().is_some_and(|s| !s.shut()) {
        return Err("this site is not encrypted: nothing is filled there".into());
    }
    if form.inside.is_some() && kind != Kind::Card {
        return Err("only a card is filled in a frame of another site".into());
    }
    let gives = gives(&values(r, &parts)?);
    if gives.is_empty() {
        return Err("nothing this form asks for is kept there".into());
    }
    Ok(json!({ "ask": { "what": "details", "gives": gives, "name": r["name"], "site": page.host, "inside": form.inside.as_ref().map(|s| &s.host), "card": kind == Kind::Card, "pin": crate::fit::asks(r) } }))
}

/// The parts a form shows, and no other: `parts` are the finder's names
/// (app/extension/find.js). Numbers of a passport and the like have none
pub fn values(r: &Value, parts: &[&str]) -> Result<Value, String> {
    let (kind, c, i) = (Kind::of(r).ok_or("neither a card nor an identity")?, &r["card"], &r["identity"]);
    let mut out = Map::new();
    for part in parts {
        let v = match (kind, *part) {
            (Kind::Card, "cardNumber") => digits(&c["number"]),
            (Kind::Card, "cardName") => text(&c["cardholderName"]).into(),
            (Kind::Card, "cardCode") => text(&c["code"]).into(),
            // both, for a field that takes them together
            (Kind::Card, "expiry" | "expiryMonth" | "expiryYear") => {
                let (m, y) = (digits(&c["expMonth"]), digits(&c["expYear"]));
                if !m.is_empty() && *part != "expiryYear" {
                    out.insert("month".into(), format!("{m:0>2}").into());
                }
                if !y.is_empty() && *part != "expiryMonth" {
                    out.insert("year".into(), if y.len() == 2 { format!("20{y}") } else { y }.into());
                }
                continue;
            }
            (Kind::Address, "given") => text(&i["firstName"]).into(),
            (Kind::Address, "family") => text(&i["lastName"]).into(),
            (Kind::Address, "fullName") => joined(&[&i["firstName"], &i["middleName"], &i["lastName"]], " "),
            (Kind::Address, "company") => text(&i["company"]).into(),
            // in one line where the form has no second
            (Kind::Address, "line1") if parts.contains(&"line2") => text(&i["address1"]).into(),
            (Kind::Address, "line1") => joined(&[&i["address1"], &i["address2"], &i["address3"]], ", "),
            (Kind::Address, "line2") => joined(&[&i["address2"], &i["address3"]], ", "),
            (Kind::Address, "postcode") => text(&i["postalCode"]).into(),
            (Kind::Address, "city") => text(&i["city"]).into(),
            (Kind::Address, "region") => text(&i["state"]).into(),
            (Kind::Address, "country") => text(&i["country"]).into(),
            (Kind::Address, "phone") => text(&i["phone"]).into(),
            (Kind::Address, "email") => text(&i["email"]).into(),
            _ => return Err("no such part".into()),
        };
        if !v.is_empty() {
            out.insert((*part).into(), v.into());
        }
    }
    Ok(out.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    // made up, as every one in a test
    fn card() -> Value {
        json!({ "id": "c", "type": 3, "name": "Visa", "deletedDate": null, "card": { "cardholderName": "Ana Moreno", "number": "4111 1111 1111 1111", "expMonth": "8", "expYear": "2030", "code": "123" } })
    }
    fn person() -> Value {
        json!({ "id": "p", "type": 4, "name": "Home", "deletedDate": null, "identity": { "firstName": "Ana", "lastName": "Moreno", "address1": "Calle Mayor 1", "address2": "3 B", "city": "Madrid", "country": "ES", "ssn": "secret-ssn", "passportNumber": "secret-pass" } })
    }
    fn site(s: &str) -> Site {
        Site::origin(s).unwrap()
    }
    fn on(page: &Site, parts: &[&str]) -> Form {
        Form { page: page.clone(), inside: None, parts: parts.iter().map(|p| p.to_string()).collect() }
    }

    // a payment company's frame in a shop
    #[test]
    fn a_frame_gets_a_card_by_its_own_name() {
        let ask = |origin: &str, inside: &str, part: &str| Form::read(&json!({ "origin": origin, "inside": inside, "parts": [part] }));
        let form = ask("https://pay.example", "https://shop.example", "cardNumber").unwrap();
        let q = question(&card(), &form).unwrap();
        assert_eq!((&q["ask"]["site"], &q["ask"]["inside"]), (&json!("pay.example"), &json!("shop.example")));
        assert_eq!(form.hosts().collect::<Vec<_>>(), ["pay.example", "shop.example"]);
        // a yes there is none for the company's own page, nor in another shop
        assert_ne!(form.once(), ask("https://pay.example", "https://other.example", "cardNumber").unwrap().once());
        assert_ne!(form.once(), on(&site("https://pay.example"), &["cardNumber"]).once());
        for (origin, inside) in [("http://pay.example", "https://shop.example"), ("https://pay.example", "http://shop.example"), ("https://pay.example", "http://shop.local")] {
            assert!(question(&card(), &ask(origin, inside, "cardNumber").unwrap()).is_err(), "{origin} {inside}");
        }
        assert!(question(&person(), &ask("https://pay.example", "https://shop.example", "city").unwrap()).is_err());
        assert!(ask("null", "https://shop.example", "cardNumber").is_err() && ask("https://pay.example", "null", "cardNumber").is_err());
    }

    #[test]
    fn little_is_told_before_a_press() {
        let (shop, all) = (site("https://shop.example"), [card(), person()]);
        assert_eq!(list(all.iter(), &shop, Kind::Card), [json!({ "id": "c", "name": "Visa", "about": "\u{2022}\u{2022}\u{2022}\u{2022} 1111", "asks": false })]);
        assert_eq!(list(all.iter(), &shop, Kind::Address), [json!({ "id": "p", "name": "Home", "about": "Ana Moreno", "asks": false })]);
        // not over http; not from the Trash; not a number that is none
        assert!(list(all.iter(), &site("http://shop.example"), Kind::Card).is_empty() && question(&card(), &on(&site("http://shop.example"), &["cardNumber"])).is_err());
        let (mut gone, mut short) = (card(), card());
        gone["deletedDate"] = "2026-01-01T00:00:00Z".into();
        short["card"]["number"] = "1234".into();
        assert!(list([&gone, &short].into_iter(), &shop, Kind::Card).is_empty() && question(&gone, &on(&shop, &["cardNumber"])).is_err());
        assert!(question(&json!({ "type": 1, "deletedDate": null }), &on(&shop, &["cardNumber"])).is_err(), "a login is no card");
    }

    // a name in the house is whoever's answers to it on this network
    #[test]
    fn a_card_goes_over_https_or_to_this_computer_alone() {
        for (at, may) in [("https://shop.example", true), ("https://shop.local", true), ("http://localhost:8080", true), ("http://shop.localhost", true), ("http://127.0.0.1", true),
            ("http://shop.example", false), ("http://shop.local", false), ("http://shop.lan", false), ("http://192.168.1.4", false), ("http://10.0.0.1", false), ("http://169.254.1.1", false), ("http://shop", false), ("http://localhost.example", false)] {
            let at_ = site(at);
            assert_eq!((list([card()].iter(), &at_, Kind::Card).len() == 1, question(&card(), &on(&at_, &["cardNumber"])).is_ok()), (may, may), "{at}");
        }
    }

    #[test]
    fn the_question_says_all_that_is_given() {
        let shop = site("https://shop.example");
        let gives = |r: &Value, parts: &[&str]| question(r, &on(&shop, parts)).map(|q| q["ask"]["gives"].clone());
        assert_eq!(gives(&card(), &["cardCode", "expiryMonth", "expiryYear", "cardNumber"]).unwrap(), json!(["number", "expiry date", "security code"]));
        let mut p = person();
        p["identity"]["phone"] = "+34 600 000 000".into();
        p["identity"]["email"] = "ana@library.test".into();
        assert_eq!(gives(&p, &["given", "line1", "city", "phone", "email", "company"]).unwrap(), json!(["name", "address", "phone number", "e-mail address"]), "what is not kept is not said");
        assert!(gives(&person(), &["phone"]).is_err(), "nothing to give");
        // no value is given without a word for it
        let every = ["cardNumber", "expiry", "cardCode", "cardName", "given", "family", "fullName", "company", "line1", "line2", "postcode", "city", "region", "country", "phone", "email"];
        let (mut c, mut i) = (card(), person());
        for k in ["company", "postalCode", "state", "phone", "email"] {
            i["identity"][k] = "x".into();
        }
        for part in every {
            for r in [&mut c, &mut i] {
                if let Ok(v) = values(r, &[part]) {
                    for k in v.as_object().unwrap().keys() {
                        assert_eq!(super::gives(&json!({ k.as_str(): "x" })).len(), 1, "{k}");
                    }
                }
            }
        }
    }

    #[test]
    fn only_the_parts_a_form_shows() {
        assert_eq!(values(&card(), &["cardNumber", "expiry"]).unwrap(), json!({ "cardNumber": "4111111111111111", "month": "08", "year": "2030" }));
        assert_eq!(values(&card(), &["expiryMonth", "cardCode"]).unwrap(), json!({ "month": "08", "cardCode": "123" }));
        assert_eq!(values(&person(), &["line1", "city", "region"]).unwrap(), json!({ "line1": "Calle Mayor 1, 3 B", "city": "Madrid" }));
        assert_eq!(values(&person(), &["line1", "line2", "fullName"]).unwrap(), json!({ "line1": "Calle Mayor 1", "line2": "3 B", "fullName": "Ana Moreno" }));
        // a card gives nothing of a person, nor the other way; and no part has a passport's number
        for (r, part) in [(card(), "city"), (person(), "cardNumber"), (person(), "ssn"), (person(), "passportNumber")] {
            assert!(values(&r, &[part]).is_err(), "{part}");
        }
    }
}
