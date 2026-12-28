//! A form on a phone's screen, as Android describes it to the app that fills
//! (docs/design/passwords.md, Filling on a phone): whose it is, and which of
//! its fields a login goes into. The phone's side only hands over what the
//! system says; everything is decided here. What a site or an app says about
//! a field itself is believed before any word beside it

use crate::fit::Site;
use serde_json::Value;

/// One field, as the system tells it
#[derive(Debug, Default, Clone)]
struct Field {
    // the app's own hints (`password`), or a page's `autocomplete`
    said: Vec<String>,
    // a page's `type`
    html: String,
    // Android's kind of keyboard and of text
    input: i64,
    // its id, name and label, in small letters
    words: String,
    host: Option<String>,
    scheme: Option<String>,
    focused: bool,
    // the most signs it takes
    max: Option<i64>,
}

/// What a field is for
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    User,
    Password,
    New,
    Text,
    Other,
}

/// A form a login can go into: whose it is, and where the user name and the
/// password go, as places in the list the phone handed over
#[derive(Debug, PartialEq, Eq)]
pub struct Form {
    pub site: Site,
    pub user: Option<usize>,
    pub password: Option<usize>,
}

// Android's InputType: the class, and the variations a password has
const CLASS: i64 = 0xf;
const TEXT: i64 = 1;
const NUMBER: i64 = 2;
const KIND: i64 = 0xff0;

const USER: [&str; 24] = ["user", "login", "e-mail", "email", "account", "member", "kunde", "benutzer", "anmelde", "kennung", "identifiant", "utilisateur", "courriel", "usuario", "correo", "utente", "usuário", "gebruiker",
    "användar", "bruger", "użytkownik", "пользовател", "логин", "ユーザー"];
const NOT_USER: [&str; 14] = ["search", "suche", "recherche", "buscar", "cerca", "captcha", "coupon", "promo", "voucher", "newsletter", "comment", "message", "url", "address bar"];
const NEW: [&str; 12] = ["new", "confirm", "repeat", "again", "create", "neues", "wiederhol", "bestätig", "nouveau", "nueva", "nuova", "retype"];
const NO_LOGIN: [&str; 7] = ["cvc", "cvv", "csc", "card", "one-time", "otp", "captcha"];

// words beside a field for a one-time code, `-`, `_` and `.` read as spaces, and short ones that stand alone
const CODE: [&str; 21] = ["one time", "onetime", "two factor", "twofactor", "two step", "authenticator", "authentication code", "verification code", "verificationcode", "login code", "sign in code", "access code", "digit code",
    "bestätigungscode", "einmal", "code de vérification", "código de verificación", "codice di verifica", "verificatiecode", "認証コード", "验证码"];
const NOT_CODE: [&str; 17] = ["post", "zip", "plz", "promo", "coupon", "discount", "voucher", "gift", "referral", "invit", "country", "area code", "gutschein", "captcha", "sort code", "swift", "card"];

fn has(words: &str, any: &[&str]) -> bool {
    any.iter().any(|w| words.contains(w))
}

impl Field {
    fn read(v: &Value) -> Field {
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_lowercase();
        let mut said: Vec<String> = v["hints"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_lowercase).collect();
        said.extend(s("auto").split_whitespace().map(str::to_string));
        Field { said, html: s("type"), input: v["input"].as_i64().unwrap_or(0), words: format!("{} {} {}", s("id"), s("name"), s("label")), host: v["host"].as_str().filter(|h| !h.is_empty()).map(str::to_string),
            scheme: v["scheme"].as_str().map(str::to_lowercase), focused: v["focused"] == true, max: v["max"].as_i64().filter(|m| *m > 0) }
    }

    fn code(&self) -> bool {
        if self.said.iter().any(|s| matches!(s.as_str(), "one-time-code" | "smsotpcode" | "2faappotpcode" | "emailotpcode")) {
            return true;
        }
        // it says that it is something else
        if self.said.iter().any(|s| !matches!(s.as_str(), "off" | "on")) {
            return false;
        }
        let words: String = self.words.chars().map(|c| if matches!(c, '-' | '_' | '.') { ' ' } else { c }).collect();
        let alone = |any: &[&str]| words.split(|c: char| !c.is_alphanumeric()).any(|w| any.contains(&w));
        let short = || self.max.is_some_and(|m| (4..=8).contains(&m)) && self.input & CLASS == NUMBER && alone(&["code", "pin", "token"]);
        !has(&words, &NOT_CODE) && (has(&words, &CODE) || alone(&["otp", "totp", "2fa", "mfa", "otpcode", "totpcode", "mfacode"]) || short())
    }

    fn what(&self) -> What {
        for s in &self.said {
            match s.as_str() {
                "username" | "email" | "emailaddress" => return What::User,
                "password" | "current-password" => return What::Password,
                "newpassword" | "new-password" => return What::New,
                "one-time-code" | "smsotpcode" | "2faappotpcode" | "emailotpcode" => return What::Other,
                // a card or an address, said by the form itself
                s if s.starts_with("cc-") || s.starts_with("creditcard") || s.starts_with("postal") || s.starts_with("street") => return What::Other,
                _ => {}
            }
        }
        let (class, kind) = (self.input & CLASS, self.input & KIND);
        let hidden = self.html == "password" || (class == TEXT && (kind == 0x80 || kind == 0xe0)) || (class == NUMBER && kind == 0x10);
        if hidden {
            return match () {
                () if has(&self.words, &NO_LOGIN) => What::Other,
                () if has(&self.words, &NEW) => What::New,
                () => What::Password,
            };
        }
        let text = matches!(self.html.as_str(), "" | "text" | "email" | "tel") && (class == TEXT || class == NUMBER || class == 3 || (class == 0 && !self.html.is_empty()));
        if !text || has(&self.words, &NOT_USER) || has(&self.words, &NO_LOGIN) {
            return What::Other;
        }
        let email = self.html == "email" || (class == TEXT && (kind == 0x20 || kind == 0xd0));
        if email || has(&self.words, &USER) { What::User } else { What::Text }
    }
}

impl Form {
    /// The form the person is in, from what the phone says: `app`, the app
    /// that shows it; `browser`, whether that is a browser whose word for a
    /// page's site is taken; and `fields`, in the order of the screen. None
    /// where a login has no place, or the field they are in is not one of its
    pub fn read(seen: &Value) -> Option<Form> {
        let (site, what, at) = Self::seen(seen)?;
        let every = |w: What| what.iter().enumerate().filter(move |(_, x)| **x == w).map(|(i, _)| i);
        let mut old: Vec<usize> = every(What::Password).collect();
        // two alike and nothing said: a new one, asked for twice. More: the one before, first
        if old.len() == 2 && what[old[0] + 1..old[1]].iter().all(|w| *w == What::Other) && every(What::New).next().is_none() {
            old.clear();
        }
        // of several forms on one page, the one the person is in
        let password = old.iter().copied().find(|p| *p >= at).filter(|p| what[at + 1..(*p).max(at + 1)].iter().all(|w| *w == What::Other)).or_else(|| old.iter().copied().find(|p| *p == at));
        let password = password.filter(|_| what[at] != What::New);
        let user = match password {
            Some(p) => (0..p).rev().take_while(|i| !matches!(what[*i], What::Password | What::New)).find(|i| matches!(what[*i], What::User | What::Text)),
            // the first page of two: a user name alone, and it says that it is one; never where a new password is asked for
            None => (what[at] == What::User && every(What::New).next().is_none() && every(What::Password).next().is_none()).then_some(at),
        };
        let into = |i: Option<usize>| i == Some(at);
        (into(password) || into(user)).then_some(Form { site, user, password })
    }

    /// Where a login's one-time code goes, the field the person is in being one
    /// for it: that field, or every box of a row that takes one digit each
    pub fn code(seen: &Value) -> Option<(Site, Vec<usize>)> {
        let (site, _, at) = Self::seen(seen)?;
        let fields: Vec<Field> = seen["fields"].as_array()?.iter().take(400).map(Field::read).collect();
        let boxed = |f: &Field| f.max == Some(1) && f.host == fields[at].host && f.scheme == fields[at].scheme;
        if boxed(&fields[at]) {
            let first = (0..at).rev().take_while(|i| boxed(&fields[*i])).last().unwrap_or(at);
            let row: Vec<usize> = (first..fields.len()).take_while(|i| boxed(&fields[*i])).collect();
            return (4..=8).contains(&row.len()).then_some((site, row));
        }
        fields[at].code().then(|| (site, vec![at]))
    }

    // whose it is, what each field is for, and the one the person is in
    fn seen(seen: &Value) -> Option<(Site, Vec<What>, usize)> {
        let fields: Vec<Field> = seen["fields"].as_array()?.iter().take(400).map(Field::read).collect();
        let at = fields.iter().position(|f| f.focused)?;
        let site = match seen["browser"] == true {
            // the browser's own fields, the address bar above all, are no site's
            true => Site::origin(&format!("{}://{}", fields[at].scheme.as_deref().unwrap_or("http"), fields[at].host.as_deref()?))?,
            // an app says of a page inside it what it likes: it is the app that asks
            false => Site::app(seen["app"].as_str()?)?,
        };
        // a field of another site's frame is never filled along
        let mine = |f: &Field| f.host == fields[at].host && f.scheme == fields[at].scheme;
        let what = fields.iter().map(|f| if mine(f) { f.what() } else { What::Other }).collect();
        Some((site, what, at))
    }

    /// Where a login typed by hand is read, to be kept: like [`Form::read`], and
    /// a form that asks for a new password too, whose first new one it is
    pub fn typed(seen: &Value) -> Option<Form> {
        let (site, what, at) = Self::seen(seen)?;
        let secret = |i: &usize| matches!(what[*i], What::Password | What::New);
        // the passwords of one form stand together: old, new, and new again
        let mut blocks: Vec<Vec<usize>> = vec![];
        for i in (0..what.len()).filter(secret) {
            match blocks.last_mut() {
                Some(b) if what[b[b.len() - 1] + 1..i].iter().all(|w| *w == What::Other) => b.push(i),
                _ => blocks.push(vec![i]),
            }
        }
        let block = blocks.into_iter().find(|b| b[b.len() - 1] >= at)?;
        let user = (0..block[0]).rev().take_while(|i| !secret(i)).find(|i| matches!(what[*i], What::User | What::Text));
        if user != Some(at) && !block.contains(&at) {
            return None;
        }
        // three and nothing said: the one before stands first
        let first = if block.len() > 2 { block[1] } else { block[0] };
        let password = block.iter().copied().find(|i| what[*i] == What::New).unwrap_or(first);
        Some(Form { site, user, password: Some(password) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(fields: Value) -> Option<Form> {
        Form::read(&json!({ "app": "com.android.chrome", "browser": true, "fields": fields }))
    }

    // a page's field: type, autocomplete, words
    fn f(kind: &str, auto: &str, name: &str) -> Value {
        json!({ "type": kind, "auto": auto, "name": name, "input": if kind == "password" { 0xe1 } else { 0xa1 }, "host": "bank.example", "scheme": "https" })
    }

    fn at(mut v: Vec<Value>, i: usize) -> Value {
        v[i]["focused"] = true.into();
        v.into()
    }

    fn places(x: Option<Form>) -> Option<(Option<usize>, Option<usize>)> {
        x.map(|x| (x.user, x.password))
    }

    #[test]
    fn a_sign_in_is_found_from_either_field() {
        for i in [1, 2] {
            let x = page(at(vec![f("text", "", "q search"), f("text", "", "user_login"), f("password", "", "pw"), f("text", "", "note")], i)).unwrap();
            assert_eq!((x.user, x.password, x.site.address().as_str()), (Some(1), Some(2), "https://bank.example"));
        }
        // nothing said at all of the field before the password
        assert_eq!(places(page(at(vec![f("text", "", "x1"), f("password", "", "x2")], 0))), Some((Some(0), Some(1))));
        // the search beside it, and a field after it, get nothing
        for i in [0, 3] {
            assert_eq!(page(at(vec![f("text", "", "q search"), f("text", "", "user_login"), f("password", "", "pw"), f("text", "", "note")], i)), None);
        }
        // the name first and the password on the next page
        assert_eq!(places(page(at(vec![f("email", "", "e")], 0))), Some((Some(0), None)));
        assert_eq!(page(at(vec![f("text", "", "city")], 0)), None);
        assert_eq!(places(page(at(vec![f("password", "", "pw")], 0))), Some((None, Some(0))));
    }

    #[test]
    fn a_new_password_a_card_and_a_code_get_none() {
        // joining, by what is said and by two alike; the user name of such a form neither
        assert_eq!(page(at(vec![f("email", "", "email"), f("password", "new-password", "p")], 1)), None);
        assert_eq!(page(at(vec![f("email", "", "email"), f("password", "new-password", "p")], 0)), None);
        assert_eq!(page(at(vec![f("password", "", "a"), f("password", "", "b")], 0)), None);
        // changing: the one there is, never the new
        let change = || vec![f("password", "", "current"), f("password", "", "new"), f("password", "", "repeat")];
        assert_eq!(places(page(at(change(), 0))), Some((None, Some(0))));
        assert_eq!(page(at(change(), 1)), None);
        assert_eq!(page(at(vec![f("text", "cc-number", "n"), f("password", "", "cvc")], 1)), None);
        assert_eq!(page(at(vec![f("text", "one-time-code", "code")], 0)), None);
    }

    #[test]
    fn the_form_the_person_is_in_and_no_other() {
        let two = || vec![f("text", "username", "a"), f("password", "current-password", "b"), f("text", "username", "c"), f("password", "current-password", "d")];
        assert_eq!(places(page(at(two(), 0))), Some((Some(0), Some(1))));
        assert_eq!(places(page(at(two(), 2))), Some((Some(2), Some(3))));
        assert_eq!(places(page(at(two(), 3))), Some((Some(2), Some(3))));
    }

    #[test]
    fn another_sites_frame_is_never_filled_along() {
        let mut v = vec![f("text", "username", "u"), f("password", "current-password", "p")];
        v[1]["host"] = "evil.example".into();
        assert_eq!(places(page(at(v.clone(), 0))), Some((Some(0), None)));
        let x = page(at(v, 1)).unwrap();
        assert_eq!((x.user, x.password, x.site.host.as_str()), (None, Some(1), "evil.example"), "in the frame it is the frame's");
        // the same name without the encryption is another site
        let mut v = vec![f("text", "username", "u"), f("password", "current-password", "p")];
        v[1]["scheme"] = "http".into();
        assert_eq!(places(page(at(v, 0))), Some((Some(0), None)));
    }

    #[test]
    fn an_apps_word_for_a_site_is_not_taken() {
        let fields = at(vec![f("text", "username", "u"), f("password", "current-password", "p")], 1);
        let x = Form::read(&json!({ "app": "org.evil.app", "browser": false, "fields": fields })).unwrap();
        assert_eq!((x.site.app, x.site.host.as_str()), (true, "org.evil.app"));
        assert_eq!(Form::read(&json!({ "app": "org.evil.app/x", "browser": false, "fields": fields })), None);
        // the browser's own field has no site; one that says no scheme is not taken for an encrypted one
        let mut bar = f("text", "username", "u");
        bar.as_object_mut().unwrap().remove("host");
        assert_eq!(page(at(vec![bar], 0)), None);
        let mut bare = f("text", "username", "u");
        bare.as_object_mut().unwrap().remove("scheme");
        assert!(!page(at(vec![bare], 0)).unwrap().site.https);
    }

    #[test]
    fn a_code_goes_where_one_is_asked_for() {
        let code = |v: Vec<Value>, i: usize| Form::code(&json!({ "app": "com.android.chrome", "browser": true, "fields": at(v, i) })).map(|(s, c)| (s.host, c));
        let one = |auto: &str, words: &str| code(vec![f("text", "", "q search"), f("text", auto, words)], 1).is_some();
        assert!(one("one-time-code", "x") && one("off", "totp_code") && one("", "Enter the 6-digit code") && one("", "two_factor") && one("", "Einmalpasswort"));
        for no in ["postal code", "promo-code", "footprint", "Gift card code", "code", "E-mail", "area.code"] {
            assert!(!one("", no), "{no}");
        }
        assert!(!one("username", "otp"), "it says itself that it is something else");
        // a bare word counts on a short field for digits alone
        let mut v = f("text", "", "code");
        (v["input"], v["max"]) = (2.into(), 6.into());
        assert!(code(vec![v], 0).is_some());
        // six boxes, whichever the person is in; the field after them is none
        let digit = || { let mut v = f("text", "", "d"); v["max"] = 1.into(); v };
        let six = || { let mut v = vec![f("text", "", "name")]; v.extend((0..6).map(|_| digit())); v.push(f("text", "", "note")); v };
        for i in 1..=6 {
            assert_eq!(code(six(), i), Some(("bank.example".into(), (1..=6).collect())), "{i}");
        }
        assert_eq!((code(six(), 0), code(six(), 7), code(vec![digit(), digit()], 0)), (None, None, None));
        // a box of another site's frame ends the row
        let mut v = six();
        v[4]["host"] = "evil.example".into();
        assert_eq!(code(v, 1), None);
    }

    #[test]
    fn what_is_typed_is_kept_from_the_right_field() {
        let typed = |v: Vec<Value>, i: usize| places(Form::typed(&json!({ "app": "com.android.chrome", "browser": true, "fields": at(v, i) })));
        let sign_in = || vec![f("text", "", "q search"), f("email", "", "e"), f("password", "", "pw")];
        assert_eq!((typed(sign_in(), 1), typed(sign_in(), 2), typed(sign_in(), 0)), (Some((Some(1), Some(2))), Some((Some(1), Some(2))), None));
        // joining, with the password asked for once and twice
        assert_eq!(typed(vec![f("email", "", "email"), f("password", "new-password", "p"), f("password", "new-password", "again")], 0), Some((Some(0), Some(1))));
        assert_eq!(typed(vec![f("password", "", "a"), f("password", "", "b")], 1), Some((None, Some(0))));
        // changing: the new one, whether a field says so or not
        for words in [["current", "new", "repeat"], ["a", "b", "c"]] {
            assert_eq!(typed(words.iter().map(|w| f("password", "", w)).collect(), 0), Some((None, Some(1))), "{words:?}");
        }
        // a name alone, a card's code and a one-time code are no login to keep
        assert_eq!(typed(vec![f("email", "", "e")], 0), None);
        assert_eq!(typed(vec![f("text", "cc-number", "n"), f("password", "", "cvc")], 1), None);
        // two forms: the one the person is in; and never a field of another site
        let two = || vec![f("text", "username", "a"), f("password", "current-password", "b"), f("text", "username", "c"), f("password", "new-password", "d")];
        assert_eq!((typed(two(), 0), typed(two(), 2)), (Some((Some(0), Some(1))), Some((Some(2), Some(3)))));
        let mut v = vec![f("text", "username", "u"), f("password", "", "p")];
        v[1]["host"] = "evil.example".into();
        assert_eq!(typed(v, 0), None);
    }

    #[test]
    fn an_apps_own_fields() {
        // Android's: an e-mail keyboard, and a hidden text or number
        let a = |input: i64, id: &str| json!({ "input": input, "id": id });
        let app = |v: Vec<Value>, i: usize| places(Form::read(&json!({ "app": "org.example.App", "browser": false, "fields": at(v, i) })));
        assert_eq!(app(vec![a(0x21, "field1"), a(0x81, "field2")], 0), Some((Some(0), Some(1))));
        assert_eq!(app(vec![a(0x1, "member_id"), a(0x12, "field2")], 1), Some((Some(0), Some(1))));
        assert_eq!(app(vec![a(0x1, "message")], 0), None);
        assert_eq!(app(vec![json!({ "input": 0, "id": "button" })], 0), None);
        assert_eq!(app(vec![json!({ "hints": ["username"], "input": 1 }), json!({ "hints": ["password"], "input": 1 })], 1), Some((Some(0), Some(1))));
        assert_eq!(Form::read(&json!({ "app": "org.example.App", "fields": [] })), None);
    }
}
