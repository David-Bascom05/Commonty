//! The command's own table (src/commands.rs) is what the command does: its
//! verbs and options and no other, each option explained, and what each
//! command does to the account as the app holds it to
use commonty_agent::commands::{self, Does, COMMANDS};
use commonty_agent::proto;
use serde_json::{json, Value};
use std::process::Command;

#[test]
fn every_option_in_a_usage_line_is_explained_and_the_other_way_round() {
    for c in COMMANDS {
        let mut shown: Vec<&str> = c.usage.split(|x: char| !(x.is_ascii_alphanumeric() || x == '-')).filter_map(|w| w.strip_prefix("--")).collect();
        let mut told: Vec<&str> = c.opts.iter().map(|o| o.name).collect();
        shown.sort_unstable();
        told.sort_unstable();
        assert_eq!(shown, told, "{}", c.line());
        for o in c.opts.iter().filter(|o| !o.value.is_empty()) {
            assert!(c.usage.contains(&format!("--{} {}", o.name, o.value)), "{}: --{}", c.line(), o.name);
        }
    }
}

// The command as built, with no app to reach: a listed command gets as far
// as asking for the app or saying what it lacks, any other prints the help
#[test]
fn the_command_takes_the_tables_verbs_and_no_other() {
    let run = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_commonty-cli")).args(args).env("COMMONTY_AGENT", "/nonexistent/agent.sock").stdin(std::process::Stdio::null()).output().unwrap();
        (o.status.code(), String::from_utf8_lossy(&o.stderr).into_owned())
    };
    for c in COMMANDS.iter().filter(|c| !c.verb.is_empty()) {
        // enough of everything for the ones that answer the help to a missing word
        let mut words = vec![c.group, c.verb, "tool", "1", "approve"];
        for (name, value) in [("title", "--title"), ("head", "--head"), ("body", "--body")] {
            if c.opt(name).is_some() {
                words.extend([value, "x"]);
            }
        }
        let (_, said) = run(&words);
        assert!(said.matches("commonty ").count() < 4, "{}: {said}", c.line());
    }
    for (group, verb) in [("git", "clone"), ("files", "rename"), ("mail", "delete"), ("photos", "purge"), ("computer", "create"), ("pr", "close"), ("issue", "merge")] {
        assert!(commands::find(group, verb).is_none());
        let (code, said) = run(&[group, verb, "x", "1"]);
        assert_eq!(code, Some(1));
        assert!(said.matches("commonty ").count() >= 4 && said.contains(&format!("commonty {group} ")), "{group} {verb}: {said}");
    }
}

// the request a command makes, as the command's code makes it
fn asked(group: &str, verb: &str) -> Value {
    let (photo, album, commit) = ("ab".repeat(32), "cd".repeat(16), "0".repeat(40));
    let talk = |mut a: Value| {
        a["repo"] = json!("tool");
        a["number"] = json!(1);
        json!({ "do": "git.talk", "action": a })
    };
    match (group, verb) {
        ("git", "list") => json!({ "do": "git.repos" }),
        ("git", "public" | "delete" | "private" | "describe" | "runs" | "releases" | "packages" | "caches" | "secrets" | "actions") => json!({ "do": format!("git.{verb}"), "repo": "tool" }),
        ("git", "action-updates") => json!({ "do": "git.actionUpdates", "repo": "tool" }),
        ("git", "checks") => json!({ "do": "git.checks", "repo": "tool", "commit": commit }),
        ("git", "rerun") => json!({ "do": "git.rerun", "repo": "tool", "commit": commit, "all": false }),
        ("git", "workflows") => json!({ "do": "git.workflows", "repo": "tool" }),
        ("git", "run-workflow") => json!({ "do": "git.runWorkflow", "repo": "tool", "workflow": "ci.yml", "inputs": {} }),
        ("git", "wait") => json!({ "do": "git.wait", "seconds": 60 }),
        ("git", "run-output") => json!({ "do": "git.runOutput", "repo": "tool", "run": "1", "name": "log" }),
        ("git", "run-delete") => json!({ "do": "git.runDelete", "repo": "tool", "run": "1" }),
        ("git", "release") => json!({ "do": "git.releasePublish", "repo": "tool", "tag": "v1" }),
        ("git", "release-download") => json!({ "do": "git.releaseDownload", "repo": "tool", "tag": "v1", "name": "a.txt" }),
        ("git", "release-delete") => json!({ "do": "git.releaseDelete", "repo": "tool", "tag": "v1" }),
        ("git", "package-publish") => json!({ "do": "git.packagePublish", "repo": "tool", "kind": "npm", "file": "a.tgz", "size": 1 }),
        ("git", "package-download") => json!({ "do": "git.packageDownload", "repo": "tool", "kind": "npm", "name": "a", "version": "1", "file": "a.tgz" }),
        ("git", "package-delete") => json!({ "do": "git.packageDelete", "repo": "tool", "kind": "npm", "name": "a", "version": "1" }),
        ("git", "cache-delete") => json!({ "do": "git.cacheDelete", "repo": "tool" }),
        ("git", "secret-set") => json!({ "do": "git.secretSet", "repo": "tool", "name": "TOKEN", "value": "x" }),
        ("git", "secret-delete") => json!({ "do": "git.secretDelete", "repo": "tool", "name": "TOKEN" }),
        ("git", "on-failure") => json!({ "do": "git.onFailure", "repo": "tool", "choice": "stop" }),
        ("git", "action-update") => json!({ "do": "git.actionUpdate", "repo": "tool", "uses": "ann/act@v1", "to": commit }),
        ("git", "action-add") => json!({ "do": "git.actionAdd", "repo": "tool", "uses": "ann/act@v1" }),
        ("pr" | "issue", "list") => talk(json!({ "do": "issues" })),
        ("pr" | "issue", "view") => talk(json!({ "do": "issue" })),
        ("pr", "create") => talk(json!({ "do": "newPull" })),
        ("issue", "create") => talk(json!({ "do": "newIssue" })),
        ("pr" | "issue", "comment") => talk(json!({ "do": "comment" })),
        ("pr", "diff") => talk(json!({ "do": "pullDiff" })),
        ("pr", "review") => talk(json!({ "do": "review" })),
        ("pr", "resolve") | ("pr" | "issue", "edit") => talk(json!({ "do": "setIssue" })),
        ("pr", "merge") => talk(json!({ "do": "merge" })),
        ("pr", "queue") => talk(json!({ "do": "queue", "on": true })),
        ("pr", "unqueue") => talk(json!({ "do": "queue", "on": false })),
        ("queue", "") => talk(json!({ "do": "queuePass" })),
        ("files", "list") => json!({ "do": "files.list" }),
        ("files", "get" | "delete") => json!({ "do": format!("files.{verb}"), "name": "a.txt" }),
        ("files", "put") => json!({ "do": "files.put", "name": "a.txt", "size": 1 }),
        ("mail", "list") => json!({ "do": "mail.list" }),
        ("mail", "read") => json!({ "do": "mail.read", "id": "7f3a91c2e5d84b06" }),
        ("mail", "send") => json!({ "do": "mail.send", "to": "bo", "subject": "s", "body": "b" }),
        ("find", "") => json!({ "do": "find", "app": "files", "words": "dog" }),
        ("photos", "find") => json!({ "do": "find", "app": "photos", "words": "dog" }),
        ("photos", "list" | "albums" | "people" | "memories") => json!({ "do": format!("photos.{verb}") }),
        ("photos", "video") => json!({ "do": "photos.video", "from": "2026-06-01", "to": "2026-08-31" }),
        ("photos", "collages" | "stickers") => json!({ "do": format!("photos.{verb}") }),
        ("photos", "cutout") => json!({ "do": "photos.cutout", "id": photo, "selection": "0".repeat(32) }),
        ("photos", "collage") => json!({ "do": "photos.collage", "ids": [photo], "size": "a4" }),
        ("photos", "fonts") => json!({ "do": "fonts.list" }),
        ("translate", "") => json!({ "do": "translate.text", "text": "Good morning", "to": "zh" }),
        ("photos", "get") => json!({ "do": "photos.get", "id": photo, "what": "original" }),
        ("photos", "text") => json!({ "do": "photos.text", "id": photo }),
        ("photos", "import") => json!({ "do": "photos.import", "name": "a.jpg", "size": 1 }),
        ("photos", "export") => json!({ "do": "photos.export", "album": album }),
        ("photos", "album-add") => json!({ "do": "photos.albumAdd", "album": album, "ids": [photo] }),
        ("photos", "album-remove") => json!({ "do": "photos.albumRemove", "album": album, "ids": [photo] }),
        ("photos", "edit") => json!({ "do": "photos.edit", "id": photo, "adjust": { "exposure": 1 } }),
        ("photos", "select") => json!({ "do": "photos.select", "id": photo, "words": "the red car" }),
        ("photos", "looks") => json!({ "do": "photos.looks", "change": { "delete": { "look": "Sun" } } }),
        ("photos", "faces") => json!({ "do": "photos.faces", "id": photo }),
        ("photos", "date") => json!({ "do": "photos.edit", "ids": [photo], "date": { "at": "about 1974" } }),
        ("photos", "place") => json!({ "do": "photos.edit", "ids": [photo], "place": "Obertraun" }),
        ("photos", "trash") => json!({ "do": "photos.trash", "ids": [photo] }),
        ("photos", "restore" | "hide") => json!({ "do": format!("photos.{verb}"), "ids": [photo] }),
        ("photos", "archive") => json!({ "do": "photos.archive", "ids": [photo], "on": true }),
        ("photos", "favourite") => json!({ "do": "photos.favourite", "ids": [photo], "on": true }),
        ("photos", "similar") => json!({ "do": "photos.similar" }),
        ("photos", "compare") => json!({ "do": "photos.compare", "ids": [photo] }),
        ("photos", "propose") => json!({ "do": "photos.propose", "keep": [photo], "go": ["1".repeat(64)] }),
        ("computer", "list") => json!({ "do": "computers.list" }),
        // the login ssh asks the app to sign
        ("computer", "ssh") => json!({ "do": "computers.sign", "data": "00" }),
        ("computer", "connect") => json!({ "do": "computers.connect", "name": "workshop" }),
        _ => panic!("{group} {verb}: which request does it make?"),
    }
}

// what a command does to the account, as the table says, is what the app
// holds its request to
#[test]
fn what_the_table_says_a_command_does_is_what_the_app_holds_it_to() {
    for c in COMMANDS {
        let v = asked(c.group, c.verb);
        let r: proto::Request = serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"));
        let does = if r.risk().is_some() { Does::Asks } else if r.writes() { Does::Changes } else { Does::Reads };
        assert_eq!(does, c.does, "{}", c.line());
    }
}

// --to is where something goes: a folder, a member
#[test]
fn the_last_day_has_one_name_in_photos() {
    for verb in ["list", "memories", "video"] {
        let c = COMMANDS.iter().find(|c| (c.group, c.verb) == ("photos", verb)).unwrap();
        let has = |name| c.opts.iter().any(|o| o.name == name);
        assert!(has("from") && has("until") && !has("to"), "{verb}");
    }
}
