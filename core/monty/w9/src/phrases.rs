//! How a member says it: at least five phrasings for every id published,
//! with the id the decision must pick (W3 folds these into the evaluation set).

pub const PHRASES: &[(&str, &[&str])] = &[
    ("settings.account", &["open my account settings", "where is my recovery key", "change my pin", "where do I change my password", "show my sign-in methods"]),
    ("settings.apps", &["which apps are on", "settings for apps", "take me to apps in settings", "hide an app I don't use", "where do I switch off mail"]),
    ("settings.movies", &["movies settings", "change how movies plays", "movie playback options", "subtitle and casting options", "settings for the movies app"]),
    ("settings.admin", &["invite someone to the account", "show members", "admin settings", "add a member to the account", "who has access to this account"]),
    ("settings.storage", &["how much space do I have", "storage settings", "am I running out of space", "how full are my boxes", "where is the storage page"]),
    ("settings.hardware", &["show my boxes", "where are my boxes", "hardware settings", "add or remove a box", "rename one of my boxes"]),
    ("settings.device", &["this device settings", "settings for this computer", "rename this device", "lock settings for this device", "what does this device keep"]),
    ("settings.network", &["network settings", "open the private network settings", "where is the vpn", "names of my devices on the network", "private network names"]),
    ("settings.orgs", &["my organisations", "found an organisation", "go to teams", "start an organisation", "switch to my work space settings"]),
    ("settings.developer", &["developer settings", "let the terminal use commonty", "cli access", "connect a program in my terminal", "which programs are connected"]),
    ("settings.licences", &["show licences", "what open source does this use", "open source notices", "software licences", "third party licences"]),
    ("settings.app-switch", &["turn off the games app", "switch mail on", "disable sites", "turn the sites app off", "enable photos again"]),
    ("settings.connect-box", &["connect a box", "help me add a box", "set up a new box", "how do I add a box to my account", "I got a new box, connect it"]),
    ("settings.apps-tour", &["show me where apps are switched", "tour of the apps page", "how do I hide an app", "show me the apps switches", "walk me through turning apps off"]),
    ("backups.status", &["are my backups up to date", "check backups", "is everything backed up", "when was my last backup", "are my devices backed up"]),
    ("backups.photos", &["is my photo backup working", "photo backup settings", "are my photos backed up", "photo backup status", "is this phone backing up photos"]),
    ("network.settings", &["show the private network", "what are my internal names", "network devices", "is my private network on", "show network settings"]),
    ("devices.this", &["show my devices", "which devices are signed in", "go to devices", "list my signed in devices", "which phones are on my account"]),
    ("devices.add", &["add a new phone", "sign in another computer", "add a device", "sign in my tablet", "pair a new laptop"]),
    ("devices.add-passkey", &["add a passkey", "set up a passkey", "use my fingerprint to sign in", "add a passkey to my account", "set up face unlock sign in"]),
    ("devices.add-key", &["add a security key", "register my yubikey", "hardware key sign in", "add a hardware key", "use a usb key to sign in"]),
    ("settings.add-device", &["walk me through adding a device", "help me add my phone", "guide me to sign in a new laptop", "help me sign in a new phone", "guide me through adding my laptop"]),
    ("computers.open", &["show my computers", "open computers", "remote computers", "open my remote computers", "computers page"]),
    ("computers.list", &["list my computers", "what computers do I have", "names of my computers", "which computers do I have", "give me my computers' names"]),
    ("computers.reach", &["how do I reach my build computer", "what is the internal name of my computer", "can I reach my computer from here", "how can I connect to my dev computer", "is my computer reachable only through the app"]),
    ("games.library", &["open games", "game servers", "go to my minecraft server", "show my game servers", "games page"]),
    ("home.start", &["go home", "take me to the start screen", "home", "main page", "back to the start"]),
    ("home.search", &["search", "open search", "I want to find something", "open the search page", "search everything"]),
    ("home.whats-new", &["what's new", "show release notes", "what changed in this version", "what changed recently", "show the changelog"]),
    ("home.bug-report", &["report a bug", "something is broken", "I want to send a problem report", "something is wrong, report it", "send a bug report"]),
    ("home.status", &["is everything OK", "check that everything is working", "give me a status check", "is everything working", "check my backups boxes and network"]),
];

/// Ids whose right answer needs typed arguments the case format cannot yet say
/// for this registry (an app and an on/off, a computer): their phrasings are
/// held, their cases come when W3's registry conversion carries enum and bool
/// arguments.
pub const NO_CASE_YET: &[&str] = &["settings.app-switch", "computers.reach"];

/// The evaluation cases for these phrasings, one JSON line each, in W3's case
/// format (tests/monty/README.md). `eval/w9.jsonl` is this, written out; a
/// test holds them equal, so the file cannot drift from the phrasings.
pub fn eval_jsonl() -> String {
    let m = crate::all();
    let kind = |id: &str| {
        for a in &m {
            let mf = commonty_monty_api::MontyApp::manifest(a);
            if mf.place(id).is_some() {
                return "go";
            }
            if mf.routine(id).is_some() {
                return "run";
            }
            if mf.action(id).is_some() {
                return "do";
            }
        }
        unreachable!("{id}")
    };
    let screen = |id: &str| if id.starts_with("settings.") { "screen:settings" } else { "screen:home" };
    let mut out = String::new();
    for (id, ps) in PHRASES {
        if NO_CASE_YET.contains(id) {
            continue;
        }
        let (expect, tag) = match kind(id) {
            "go" => (format!(r#"{{"k":"go","p":"{id}"}}"#), "navigation"),
            "run" => (format!(r#"{{"k":"run","r":"{id}"}}"#), "routine"),
            _ => (format!(r#"{{"k":"do","a":"{id}","x":[]}}"#), "action"),
        };
        for (n, p) in ps.iter().enumerate() {
            let msg = p.replace('\\', "\\\\").replace('"', "\\\"");
            out.push_str(&format!(
                "{{\"id\":\"w9-{id}-{}\",\"registry\":\"manifests:w9\",\"state\":\"{}\",\"message\":\"{msg}\",\"expect\":{expect},\"tags\":[\"{tag}\",\"w9\"]}}\n",
                n + 1,
                screen(id)
            ));
        }
    }
    out
}
