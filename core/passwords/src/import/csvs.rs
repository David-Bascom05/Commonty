//! The CSV formats: Chromium browsers (Chrome, Edge, Brave), Firefox,
//! Safari and Apple Passwords, Google Password Manager, Bitwarden's own,
//! LastPass, Dashlane, 1Password, KeePassXC, and any other with a column
//! mapping. Columns are found by their header names, so a format that adds
//! a column does not break

use super::{csv, login, note, Entry, Parsed};
use std::collections::HashMap;

/// Where each kind of value is, by column number (the member's own mapping for
/// a file whose headers are not known)
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mapping {
    pub name: Option<usize>,
    pub url: Option<usize>,
    pub username: Option<usize>,
    pub password: Option<usize>,
    pub notes: Option<usize>,
    pub totp: Option<usize>,
    pub folder: Option<usize>,
}

const NAME: &[&str] = &["name", "title", "login_name"];
const URL: &[&str] = &["url", "website", "login_uri", "web site", "login uri"];
const USER: &[&str] = &["username", "login_username", "user", "login", "login name", "user name"];
const PASS: &[&str] = &["password", "login_password"];
const NOTES: &[&str] = &["note", "notes", "extra", "comments"];
const TOTP: &[&str] = &["totp", "otpauth", "otpsecret", "login_totp", "otp", "otp auth"];
const FOLDER: &[&str] = &["folder", "group", "grouping", "category", "folders"];

fn find(header: &[String], names: &[&str]) -> Option<usize> {
    names.iter().find_map(|n| header.iter().position(|h| h == n))
}

/// The mapping the headers say, or None when they say none of a password
pub fn headers(header: &[String]) -> Option<Mapping> {
    let h: Vec<String> = header.iter().map(|s| s.trim().to_lowercase()).collect();
    let m = Mapping {
        name: find(&h, NAME),
        url: find(&h, URL),
        username: find(&h, USER),
        password: find(&h, PASS),
        notes: find(&h, NOTES),
        totp: find(&h, TOTP),
        folder: find(&h, FOLDER),
    };
    // a file with neither a password nor a site is not a password list
    (m.password.is_some() && (m.url.is_some() || m.name.is_some() || m.username.is_some())).then_some(m)
}

/// The format, in words, from the headers
fn which(header: &[String]) -> &'static str {
    let h: Vec<String> = header.iter().map(|s| s.trim().to_lowercase()).collect();
    let has = |c: &str| h.iter().any(|x| x == c);
    if has("login_uri") && has("login_username") {
        "Bitwarden CSV"
    } else if has("httprealm") || has("formactionorigin") {
        "Firefox CSV"
    } else if has("grouping") && has("extra") {
        "LastPass CSV"
    } else if has("otpsecret") || has("username2") {
        "Dashlane CSV"
    } else if has("group") && has("title") && has("totp") {
        "KeePassXC CSV"
    } else if has("otpauth") && has("favorite") {
        "1Password CSV"
    } else if has("title") && has("url") && has("otpauth") {
        "Safari or Apple Passwords CSV"
    } else if has("name") && has("url") && has("username") && has("password") {
        "Chromium or Google Password Manager CSV"
    } else {
        "CSV"
    }
}

fn host(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split(['/', '?', '#']).next().unwrap_or("").trim_start_matches("www.").to_string()
}

/// The rows of a file under a mapping (or the one its headers say)
pub fn parse(text: &str, mapping: Option<&Mapping>) -> Result<Parsed, String> {
    let rows = csv::parse(text)?;
    let (header, body) = rows.split_first().ok_or("the file is empty")?;
    let given = mapping.cloned();
    let m = match &given {
        Some(m) => m.clone(),
        None => headers(header).ok_or("no column looks like a password: choose the columns")?,
    };
    let mut out = Parsed { format: if given.is_some() { "CSV, columns chosen" } else { which(header) }, ..Default::default() };
    let at = |row: &Vec<String>, c: Option<usize>| c.and_then(|i| row.get(i)).map(|s| s.trim().to_string()).unwrap_or_default();
    // a quoted folder path "a/b" stays as written
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for (n, row) in body.iter().enumerate() {
        let (mut name, url, user, pass, notes, totp, folder) = (at(row, m.name), at(row, m.url), at(row, m.username), at(row, m.password), at(row, m.notes), at(row, m.totp), at(row, m.folder));
        if row.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        let record = if url == "http://sn" {
            // LastPass's secure notes
            note(&name, &notes)
        } else if user.is_empty() && pass.is_empty() && url.is_empty() && totp.is_empty() && !notes.is_empty() {
            note(&name, &notes)
        } else if user.is_empty() && pass.is_empty() && totp.is_empty() {
            out.skipped.push(format!("row {}: nothing to keep", n + 2));
            *counts.entry("empty").or_default() += 1;
            continue;
        } else {
            if name.is_empty() {
                name = host(&url);
            }
            login(&name, &url, &user, &pass, &notes, &totp)
        };
        // an `otpauth://` URI stays one (the apps read both); a bare secret too
        let folder = (!folder.is_empty() && folder != "(none)").then_some(folder);
        out.push(Entry::new(record, folder))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> Parsed {
        parse(text, None).unwrap()
    }

    #[test]
    fn chromium_and_google() {
        let p = one("name,url,username,password,note\nBank,https://www.bank.example/login,ana,hunter2,\"a note\"\n,https://shop.example/,bob,pw,\n");
        assert_eq!(p.format, "Chromium or Google Password Manager CSV");
        assert_eq!(p.items.len(), 2);
        let r = &p.items[0].record;
        assert_eq!((r["name"].as_str(), r["login"]["username"].as_str(), r["login"]["password"].as_str(), r["notes"].as_str()), (Some("Bank"), Some("ana"), Some("hunter2"), Some("a note")));
        assert_eq!(r["login"]["uris"][0]["uri"], "https://www.bank.example/login");
        assert_eq!(p.items[1].record["name"], "shop.example", "a nameless row is named by its site");
    }

    #[test]
    fn firefox() {
        let p = one("url,username,password,httpRealm,formActionOrigin,guid,timeCreated,timeLastUsed,timePasswordChanged\nhttps://a.example,ana,pw,,https://a.example,{x},1,2,3\n");
        assert_eq!(p.format, "Firefox CSV");
        assert_eq!(p.items[0].record["name"], "a.example");
    }

    #[test]
    fn safari_apple_one_password_keepassxc_lastpass_dashlane_bitwarden() {
        let p = one("Title,URL,Username,Password,Notes,OTPAuth\nSite,https://s.example,ana,pw,n,otpauth://totp/x?secret=ABC\n");
        assert_eq!(p.format, "Safari or Apple Passwords CSV");
        assert_eq!(p.items[0].record["login"]["totp"], "otpauth://totp/x?secret=ABC", "TOTP seeds ride along");
        let p = one("Title,Url,Username,Password,OTPAuth,Favorite,Archived,Tags,Notes\nOne,https://o.example,ana,pw,,0,0,,n\n");
        assert_eq!(p.format, "1Password CSV");
        let p = one("\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Notes\",\"TOTP\",\"Icon\",\"Last Modified\",\"Created\"\n\"Root/Bank\",\"B\",\"ana\",\"pw\",\"https://b.example\",\"\",\"JBSWY3DP\",\"0\",\"x\",\"y\"\n");
        assert_eq!((p.format, p.items[0].folder.as_deref(), p.items[0].record["login"]["totp"].as_str()), ("KeePassXC CSV", Some("Root/Bank"), Some("JBSWY3DP")));
        let p = one("url,username,password,totp,extra,name,grouping,fav\nhttps://l.example,ana,pw,,note,L,Work,0\nhttp://sn,,,,secret words,A note,,0\n");
        assert_eq!(p.format, "LastPass CSV");
        assert_eq!((p.items[0].folder.as_deref(), p.items[1].record["type"].as_i64(), p.items[1].record["notes"].as_str()), (Some("Work"), Some(2), Some("secret words")));
        let p = one("username,username2,username3,title,password,note,url,category,otpSecret\nana,,,D,pw,n,https://d.example,Web,JBSWY3DP\n");
        assert_eq!(p.format, "Dashlane CSV");
        assert_eq!(p.items[0].record["login"]["totp"], "JBSWY3DP");
        let p = one("folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\nBanks,1,login,Bank,,,0,https://b.example,ana,pw,\n");
        assert_eq!((p.format, p.items[0].folder.as_deref()), ("Bitwarden CSV", Some("Banks")));
    }

    #[test]
    fn columns_chosen() {
        let m = Mapping { name: Some(2), url: Some(0), username: Some(1), password: Some(3), ..Default::default() };
        let p = parse("a.example,ana,Mine,pw\n", Some(&m)).unwrap();
        // the first row is the header when columns are chosen
        assert!(p.items.is_empty());
        let p = parse("h1,h2,h3,h4\na.example,ana,Mine,pw\n", Some(&m)).unwrap();
        assert_eq!(p.items[0].record["name"], "Mine");
        assert!(parse("a,b\n1,2\n", None).is_err(), "no column looks like a password");
    }

    #[test]
    fn rows_that_hold_nothing_are_said() {
        let p = one("name,url,username,password\nA,https://a.example,,\n,,,\nB,https://b.example,ana,pw\n");
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.skipped, ["row 2: nothing to keep"]);
    }
}
