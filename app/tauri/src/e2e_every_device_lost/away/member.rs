//! The same for what several people share: ben is offline for 200 days, with
//! changes of his own in ann's space. Meanwhile ann and cara change its files
//! and album, and cara is taken out, which gives the space new keys
use super::super::shared::{adds, agrees, all_in, found, org, sees, spaces};
use super::*;

const SPACE: &str = "ann-home";

fn album(d: &Device, picture: &Value) {
    let albums = photos(d, json!({ "do": "sharedRefresh" }));
    photos(d, json!({ "do": "sharedAdd", "album": albums[0]["album"], "ids": [picture] }));
}

pub(super) fn plays(part: &str, fleet: &Fleet, at: &Path) {
    let (who, then) = part.split_once('-').unwrap();
    let d = fleet.device(&at.join(who));
    if then == "joins" {
        let invite = if who == "ann" { fleet.invite.clone() } else { read(at, "invites.json")[who].as_str().unwrap().into() };
        d.sign_in(&SignIn::Hold { invite, name: who.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        if who == "ann" {
            std::fs::write(at.join("invites.json"), json!({ "ben": d.test_invite(None), "cara": d.test_invite(None) }).to_string()).unwrap();
        }
    } else {
        d.unlock(Some(PIN)).unwrap();
    }
    goes_on(&d);
    if then == "joins" {
        known(&d, fleet);
    }
    if then == "off" {
        // the space Files was last in: with no network the list of spaces is not shown
        let space = std::fs::read_to_string(at.join("space")).unwrap();
        d.shared_save_file(&space, "Recipes/ben-away.txt", b"written with no network").unwrap();
        d.shared_save_file(&space, "Recipes/ann.txt", b"ann's soup, as ben has it").unwrap();
        d.lock(Why::Asked);
        return;
    }
    // a box hears of a new member at its next look at the users log
    until("no box takes the member's", || { d.after_unlock(); d.shared_maintenance().is_ok() });
    match then {
        "founds" => {
            found(&d, SPACE);
            std::fs::write(at.join("space"), &spaces(&d)[SPACE]).unwrap();
        }
        "agrees" => agrees(&d),
        "takes" => all_in(&d, SPACE),
        "adds" => adds(&d, who, 10 + 50 * who.len() as u8, at),
        "later" => {
            let space = spaces(&d)[SPACE].clone();
            let cara = org(&d, json!({ "do": "read", "id": space }))["people"].as_array().unwrap().iter().find(|p| p["username"] == "cara").unwrap()["key"].clone();
            org(&d, json!({ "do": "remove", "id": space, "person": cara, "pin": PIN }));
            until("the space has no new keys", || d.shared_maintenance().is_ok());
            d.shared_save_file(&space, "Recipes/ann.txt", b"ann's soup, 200 days later").unwrap();
            d.shared_save_file(&space, "Recipes/later.txt", b"after cara").unwrap();
            let picture = d.photos_add(vec![("later.jpg".into(), jpeg(133), 1_700_200_000)]).unwrap()[0]["id"].clone();
            album(&d, &picture);
        }
        _ => {}
    }
    if matches!(then, "looks" | "back" | "end") {
        std::fs::write(at.join(format!("{part}.json")), serde_json::to_vec(&sees(&d, usize::from(then != "looks"))).unwrap()).unwrap();
    }
    sent(&d);
    d.lock(Why::Asked);
}

/// What ben saw before, what he sees once he is back, and what ann sees then
fn seen() -> &'static [Value; 3] {
    static SEEN: OnceLock<Result<[Value; 3], String>> = OnceLock::new();
    once(&SEEN, || {
        let parts = [("ann-joins", 0), ("ben-joins", 0), ("cara-joins", 0), ("ann-founds", 0), ("ben-agrees", 0), ("cara-agrees", 0), ("ann-takes", 0), ("ann-adds", 0), ("ben-adds", 0), ("cara-adds", 0), ("ben-looks", 0), ("ben-off", 0),
            ("ann-look", 100), ("ann-later", 200), ("ben-back", 200), ("ann-end", 200)].map(|(p, d)| (format!("member-{p}"), d));
        let parts: Vec<(&str, u32)> = parts.iter().map(|(p, d)| (p.as_str(), *d)).collect();
        scene(&parts, |at| ["ben-looks", "ben-back", "ann-end"].map(|n| read(at, &format!("{n}.json"))))
    })
}

#[test]
fn a_member_who_was_away_sees_what_the_others_did() {
    let [_, ben, ann] = seen();
    for of in [ben, ann] {
        assert_eq!(of[SPACE]["Recipes/later.txt"][2], hash(b"after cara"), "{of}");
        assert_eq!(of[SPACE]["album"]["entries"].as_array().unwrap().len(), 4, "{of}");
        assert_eq!(of[SPACE]["Recipes/ann.txt"][2], hash(b"ann's soup, 200 days later"), "{of}");
        assert!(!of[SPACE]["people"].to_string().contains("cara"), "{of}");
        // cara's files stay the space's; a photo in an album stays cara's own
        // and closes when cara goes (photos.md), which `sees` counts
        assert!(!of[SPACE]["Recipes/cara.txt"].is_null(), "{of}");
    }
}

#[test]
fn what_a_member_did_offline_is_kept() {
    let [_, ben, ann] = seen();
    for of in [ben, ann] {
        assert_eq!(of[SPACE]["Recipes/ben-away.txt"][2], hash(b"written with no network"), "{of}");
        // changed by ann too: both are kept
        assert!(of.to_string().contains(&hash(b"ann's soup, as ben has it")), "{of}");
    }
}
