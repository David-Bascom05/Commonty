// The walk's Friends (docs/design/people.md), made up: two friends, one who
// asks (the sam of walk_games.rs), and people only an exact username finds
use commonty_app_people::face::{self, Face};
use serde_json::{json, Value};
use std::sync::Mutex;

// (first byte of the id, name, how things stand)
type Person = (&'static str, &'static str, &'static str);
struct World {
    people: Vec<Person>,
    who: String,
    // the boxes and the users service can take an ask
    live: bool,
    links: Vec<String>,
    // Games: the person's own servers they show, and what a friend shows
    shown: Vec<String>,
    joined: bool,
    // whether any friend shows one
    show: bool,
    // what waits to be sent, and whether that is for a box
    unsent: usize,
    away: bool,
    // or for the newest key of the one it goes to
    no_key: bool,
    // what friends see of the walk's person
    face: Face,
    // ann with the longest names there are, and a picture
    long: bool,
    // the notification pressed and not opened yet
    pressed: Value,
}

// 40 characters, as long as a name may be, and the longest username
const LONG: &str = "Maximiliana Alexandrina von Hohenzollern";
const LONG_USER: &str = "maximiliana-von-hohenzollern-mm1";
// a small red and blue JPEG
const PICTURE: &str = "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDABQODxIPDRQSEBIXFRQYHjIhHhwcHj0sLiQySUBMS0dARkVQWnNiUFVtVkVGZIhlbXd7gYKBTmCNl4x9lnN+gXz/2wBDARUXFx4aHjshITt8U0ZTfHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHx8fHz/wAARCABgAGADASIAAhEBAxEB/8QAGAABAQEBAQAAAAAAAAAAAAAAAAMEAgH/xAAiEAEBAAICAQQDAQAAAAAAAAAAAQIDETFRBCFBcRIigZH/xAAZAQEBAQEBAQAAAAAAAAAAAAAABQEEAwL/xAAcEQEBAAMBAQEBAAAAAAAAAAAAAQIDEQQhEyL/2gAMAwEAAhEDEQA/AMYDlWQAAAAAAAAAAAAHOzL8MLf8bJbeRlsxna82bJr7974Qy353riJ23K8280UMNGOM+/albPTnnfl5FJvzndl+4tr2zP26vhlOum56MMp8nGa/Rnhft7G4cas/zw9+527TssbjeVVxymUmUAGPoAAQ9TfbGfC6PqMecJfD102TZOvD0S3VeM4CmjgAK+mv72fHDSh6bHvL+Lp3os/Sq3llmqdAHg6QAAs5ll6oAybdd13zPiuG7vtPLRhfM+nbh6ZzmSfs8l73Blda8LnlxP7V5ownfN+6rJJOJOIZ+mc/lmvyXvc3mOMxxknUeg4re/VGTk5AAAAAAAAAAAAAAAAAAAAAAAAAAH//2Q==";

static WORLD: Mutex<Option<World>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut World) -> T) -> T {
    f(WORLD.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| World {
        people: vec![("aa", "ann", "friend"), ("cc", "cleo", "friend"), ("02", "sam", "wants"), ("bb", "ben", "none"), ("ee", "lee", "none"), ("11", "tom", "none")],
        who: "anyone".into(),
        live: true,
        links: vec![],
        shown: vec![],
        joined: false,
        show: true,
        unsent: 0,
        away: false,
        no_key: false,
        face: Face::default(),
        long: false,
        pressed: Value::Null,
    }))
}

pub fn set(value: &Value) {
    if let Some(live) = value["friendsLive"].as_bool() {
        with(|w| w.live = live);
    }
    if let Some(away) = value["friendsAway"].as_bool() {
        with(|w| (w.unsent, w.away) = (1, away));
    }
    if let Some(no_key) = value["friendsNoKey"].as_bool() {
        with(|w| (w.unsent, w.no_key) = (1, no_key));
    }
    if let Some(show) = value["friendsShow"].as_bool() {
        with(|w| w.show = show);
    }
    if value["friendsLong"] == true {
        with(|w| {
            (w.long, w.face.name) = (true, LONG.into());
            stand(w, "aa", "friend");
        });
    }
    if value["notePressed"].is_object() {
        with(|w| w.pressed = value["notePressed"].clone());
    }
    if value["friendAsks"] == true {
        with(|w| stand(w, "ee", "wants"));
    }
}

/// The window's side of notifications: a pressed one, once
pub fn notices(action: &Value) -> Value {
    if action["do"] == "pressed" { with(|w| w.pressed.take()) } else { Value::Null }
}

fn servers(w: &World) -> Value {
    let theirs: Vec<Value> = [("longhouse", "valheim-bepinex", "ann", w.joined), ("a-server-with-a-rather-long-name-of-its-own", "terraria", "cleo", false)]
        .iter().map(|(n, g, o, asked)| json!({ "id": n, "name": n, "game": g, "owner": o, "asked": asked })).collect();
    let friends = w.people.iter().filter(|p| p.2 == "friend").count();
    json!({ "live": w.live, "friends": friends, "mine": w.shown, "joined": 0, "theirs": if w.live && w.show { theirs } else { vec![] } })
}

fn stand(w: &mut World, id: &str, state: &'static str) {
    if let Some(p) = w.people.iter_mut().find(|p| id.starts_with(p.0)) {
        p.2 = state;
    }
}

/// Whether the walk's person blocked `name`
pub fn blocked(name: &str) -> bool {
    with(|w| w.people.iter().any(|p| p.1 == name && p.2 == "blocked"))
}

fn list(w: &World) -> Value {
    let at = commonty_app_people::now();
    // ann set a name, cleo nothing
    let long = |p: &Person| w.long && p.0 == "aa";
    let face = |p: &Person| if long(p) { json!({ "name": LONG, "picture": PICTURE }) } else if p.1 == "ann" { json!({ "name": "Ann Lindqvist" }) } else { json!({}) };
    let of = |s: &str| -> Vec<Value> { w.people.iter().filter(|p| p.2 == s).map(|p| json!({ "id": p.0.repeat(32), "name": if long(p) { LONG_USER } else { p.1 }, "at": at, "face": face(p), "servers": u8::from(["ann", "cleo"].contains(&p.1) && s == "friend") })).collect() };
    json!({ "me": "david", "face": w.face, "friends": of("friend"), "asks": of("wants"), "asked": of("asked"), "blocked": of("blocked"),
        "links": w.links.iter().map(|a| json!({ "address": a, "until": at + 86_400 })).collect::<Vec<_>>(),
        "who": w.who, "unsent": w.unsent, "away": w.away, "noKey": w.no_key, "usedUp": false })
}

pub fn people(action: &Value) -> Result<Value, String> {
    with(|w| {
        let id = action["person"].as_str().unwrap_or("");
        match action["do"].as_str().unwrap_or("") {
            "list" | "listAgain" => {}
            "setName" => w.face.name = face::name(action["name"].as_str().unwrap_or(""))?,
            "setPicture" => {
                let tries: Vec<String> = serde_json::from_value(action["pictures"].clone()).map_err(|e| e.to_string())?;
                w.face.picture = if tries.is_empty() { String::new() } else { face::picture(&tries)? };
            }
            "servers" => return Ok(servers(w)),
            "showServer" => {
                let name = action["server"].as_str().unwrap_or("").to_string();
                w.shown.retain(|n| *n != name);
                if action["on"] == true {
                    w.shown.push(name);
                }
                return Ok(servers(w));
            }
            "joinServer" => {
                w.joined = action["id"] == "longhouse";
                return Ok(servers(w));
            }
            "count" if !w.live => return Ok(json!({ "count": null })),
            "count" => return Ok(json!({ "count": w.people.iter().filter(|p| p.2 == "wants").count() })),
            "find" => {
                let p = w.people.iter().find(|p| action["name"] == p.1).ok_or("Nobody has that username. Check the spelling.")?;
                return Ok(json!({ "id": p.0.repeat(32), "name": p.1, "state": p.2, "me": false }));
            }
            "ask" => stand(w, id, "asked"),
            "accept" => stand(w, id, "friend"),
            "block" => stand(w, id, "blocked"),
            "decline" | "withdraw" | "remove" | "unblock" => stand(w, id, "none"),
            "who" => w.who = action["who"].as_str().unwrap_or("").into(),
            "link" => {
                let a = format!("https://commonty.org/friend#{}", "x7Kd".repeat(22));
                w.links.push(a.clone());
                let mut v = list(w);
                v["made"] = json!({ "address": a, "until": commonty_app_people::now() + 86_400, "qr": commonty_app_device::signin::qr(&a) });
                return Ok(v);
            }
            "unlink" => w.links.retain(|a| action["address"] != a.as_str()),
            other => return Err(format!("no action {other}")),
        }
        Ok(list(w))
    })
}
