//! What Settings, Backups, Network, Devices, Computers, Games and Home publish
//! to Monty (docs/design/monty.md, W9), through W2's `commonty-monty-api`.
//! Pull request 1: places, controls, actions, routines and phrasings. Each
//! screen's state comes with the panel.
//!
//! Account actions are places only: "go to Devices" is a place, a device
//! change is never an action (agent.md, What a program may ask).
//!
//! A place's route is the window's screen name. Settings is one screen with
//! tabs: [`settings_tab`] says which tab a `settings.*`/`backups.*`/
//! `network.*`/`devices.*` place opens, so the shell's `monty.rs` needs no
//! second table.

pub mod phrases;

use commonty_monty_api::*;
use std::collections::BTreeMap;

/// Screens this window does not have yet; their places are published so the
/// phrasings and the contract test exist.
pub const PENDING_SCREENS: &[&str] = &[];

/// A route is lowercase words (W2); the window's screen names are camelCase:
/// `add-device` is `addDevice`. The shell's `monty.rs` goes through this.
pub fn window_screen(route: &str) -> String {
    let mut out = String::new();
    for (i, w) in route.split('-').enumerate() {
        if i == 0 {
            out.push_str(w);
        } else {
            let mut c = w.chars();
            out.extend(c.next().map(|f| f.to_ascii_uppercase()));
            out.push_str(c.as_str());
        }
    }
    out
}

/// Requests an action here needs that agent.md does not list. Adding one is a
/// promise change (agent.md's three places, and David's say: members notice
/// it). W2's fixtures already name this one.
pub fn requests() -> RequestSet {
    RequestSet::agent().with("settings.setApp", Effect::Change)
}

/// The Settings tab a place opens, where its screen is `settings`.
pub fn settings_tab(place: &str) -> Option<&'static str> {
    Some(match place {
        "settings.account" => "account",
        "settings.apps" => "apps",
        "settings.movies" => "movies",
        "settings.admin" => "admin",
        "settings.storage" | "backups.status" => "storage",
        "settings.hardware" => "hardware",
        "settings.device" | "devices.this" => "device",
        "settings.network" | "network.settings" => "network",
        "settings.orgs" => "orgs",
        "settings.developer" => "developer",
        _ => return None,
    })
}

/// An app of this workstream: its manifest, the state of its screen as the
/// shell last built it (the shell asks when a message is sent, never on a
/// timer), no index.
pub struct W9App(pub Manifest, pub Option<AppState>);

impl W9App {
    pub fn new(m: Manifest) -> W9App {
        W9App(m, None)
    }
    pub fn with_state(mut self, s: AppState) -> W9App {
        self.1 = Some(s);
        self
    }
}

impl MontyApp for W9App {
    fn manifest(&self) -> Manifest {
        self.0.clone()
    }
    fn state(&self) -> Option<AppState> {
        self.1.clone()
    }
    fn index(&self) -> Option<&dyn IndexProvider> {
        None
    }
}

fn place(id: &str, title: &str, description: &str, say: &[&str], screen: &str, needs: Option<&str>) -> Place {
    Place {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        say: say.iter().map(|s| s.to_string()).collect(),
        route: ScreenRoute { screen: screen.into() },
        params: vec![],
        needs: needs.map(Into::into),
    }
}

fn control(id: &str, place: &str, label: &str) -> Control {
    Control { id: id.into(), place: place.into(), label: label.into() }
}

fn go(place: &str) -> Step {
    Step::Go { place: place.into(), params: BTreeMap::new() }
}

fn say(text: &str) -> Step {
    Step::Say { text: text.into() }
}

fn point(control: &str, text: &str) -> Step {
    Step::Point { control: control.into(), text: text.into() }
}

fn wait_click(control: &str) -> Step {
    Step::Wait { event: WaitEvent::Clicked { control: control.into() }, timeout_secs: 300 }
}

fn routine(id: &str, title: &str, description: &str, steps: Vec<Step>) -> Routine {
    Routine {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        params: vec![],
        needs_service: None,
        needs_place: None,
        steps,
    }
}

fn manifest(app: &str, places: Vec<Place>, controls: Vec<Control>, actions: Vec<Action>, routines: Vec<Routine>) -> Manifest {
    // Settings and Home say which page they are on and which apps are off:
    // the app's own words, to the decision model only. Nothing of the
    // account (names, devices, keys) is ever a field.
    let shares = matches!(app, "settings" | "home");
    Manifest {
        app: app.into(),
        version: 1,
        places,
        routines,
        controls,
        actions,
        // W9's apps hold settings, not items: no index; state comes with the panel
        index: IndexSpec::none(),
        state: if shares {
            StateSchema {
                shares: true,
                fields: ["page", "apps-off"]
                    .iter()
                    .map(|n| FieldSpec { name: n.to_string(), origin: Origin::App, share: Share::Decide })
                    .collect(),
            }
        } else {
            StateSchema::none()
        },
    }
}

/// What Settings says about its screen: which page, and which apps are off.
/// `apps_off` are app keys the window's catalogue has (mail, files, ...).
pub fn settings_state(place: &str, apps_off: &[&str]) -> AppState {
    page_state("settings", place, apps_off)
}

/// What Home says about its screen.
pub fn home_state(place: &str, apps_off: &[&str]) -> AppState {
    page_state("home", place, apps_off)
}

fn page_state(app: &str, place: &str, apps_off: &[&str]) -> AppState {
    let m = if app == "settings" { settings() } else { home() };
    let title = m.place(place).map(|p| p.title.clone()).unwrap_or_default();
    let off = if apps_off.is_empty() { "none".to_string() } else { apps_off.join(", ") };
    let field = |name: &str, value: String| Field { name: name.into(), value, origin: Origin::App, share: Share::Decide };
    AppState {
        app: app.into(),
        place: place.into(),
        summary: format!("{title}; apps off: {off}"),
        title,
        selection: vec![],
        visible: vec![],
        fields: vec![field("page", place.into()), field("apps-off", off)],
        control_in_focus: None,
    }
}

pub fn settings() -> Manifest {
    let apps = ["mail", "files", "photos", "movies", "git", "games", "computers", "sites"];
    manifest(
        "settings",
        vec![
            place("settings.account", "Account", "Your name, sign-in methods, PIN, password and recovery key", &["my account", "recovery key", "pin"], "settings", None),
            place("settings.apps", "Apps", "Turn Commonty's apps on or off for you, on every device", &["apps", "turn apps on or off"], "settings", None),
            place("settings.movies", "Movies settings", "How Movies plays, converts and casts", &["movie settings"], "settings", Some("movies")),
            place("settings.admin", "Admin", "Members and invites, for the account's admin", &["members", "invites", "admin"], "settings", None),
            place("settings.storage", "Storage", "How much space your boxes give and use, and Backups", &["storage", "space"], "settings", None),
            place("settings.hardware", "Hardware", "Your boxes: add, rename, change or remove one", &["boxes", "my boxes"], "settings", None),
            place("settings.device", "This device", "This device's name, lock and what it keeps", &["this device", "this computer"], "settings", None),
            place("settings.network", "Network", "Your private network and its names", &["private network", "vpn"], "settings", None),
            place("settings.orgs", "Organisations", "Organisations you belong to or can found", &["organisations", "teams", "my team"], "settings", None),
            place("settings.developer", "Developer settings", "Let programs in a terminal use the app, and see which are connected", &["developer", "terminal access", "cli"], "settings", None),
            place("settings.licences", "Licences", "The licences of the software Commonty is built from", &["licences", "open source"], "licences", None),
        ],
        vec![
            control("settings.apps-list", "settings.apps", "The list of apps with a switch each"),
            control("settings.add-box-button", "settings.hardware", "Add a box"),
            control("settings.add-device-button", "settings.account", "Add a device"),
        ],
        vec![Action {
            id: "settings.app-switch".into(),
            title: "Turn an app on or off".into(),
            description: "Turn one of Commonty's apps on or off for the member, on every device".into(),
            params: vec![
                Param::new("app", ParamType::Enum { values: apps.iter().map(|a| a.to_string()).collect() }),
                Param::new("on", ParamType::Bool),
            ],
            effect: Effect::Change,
            request: "settings.setApp".into(),
            // turning it back is the same action with the other value
            undo: None,
            needs: None,
        }],
        vec![
            routine(
                "settings.connect-box",
                "Connect a box",
                "Walk through adding a box to the account",
                vec![
                    go("settings.hardware"),
                    point("settings.add-box-button", "Press Add a box"),
                    wait_click("settings.add-box-button"),
                    say("Follow the steps on screen. When the box shows in the list, it is part of your account."),
                ],
            ),
            routine(
                "settings.add-device",
                "Add a device",
                "Walk through signing in a new phone or computer",
                vec![
                    go("settings.account"),
                    point("settings.add-device-button", "Press Add a device"),
                    wait_click("settings.add-device-button"),
                    say("Open Commonty on the new device and follow its steps. When it shows in the list, it is signed in."),
                ],
            ),
            routine(
                "settings.apps-tour",
                "Tour of Apps",
                "Show where apps are switched on and off",
                vec![go("settings.apps"), point("settings.apps-list", "Each app has a switch; an app that is off disappears from Home")],
            ),
        ],
    )
}

pub fn backups() -> Manifest {
    manifest(
        "backups",
        vec![
            place("backups.status", "Backups", "Whether your devices' backups are up to date and where they are kept", &["backup", "is my stuff backed up"], "settings", None),
            place("backups.photos", "Photos backup", "Whether this device's photos are backed up", &["photo backup"], "photo-settings", Some("photos")),
        ],
        vec![],
        vec![],
        vec![],
    )
}

pub fn network() -> Manifest {
    manifest(
        "network",
        vec![place("network.settings", "Private network", "Which of your devices and boxes are on your private network and their names", &["network", "vpn", "internal names"], "settings", None)],
        vec![],
        vec![],
        vec![],
    )
}

/// Places only: devices, passkeys, keys and boxes are account actions.
pub fn devices() -> Manifest {
    manifest(
        "devices",
        vec![
            place("devices.this", "This device", "This device and the others signed in to the account", &["my devices", "devices"], "settings", None),
            place("devices.add", "Add a device", "Sign in a new phone or computer to the account", &["add a phone", "add a computer", "new device"], "add-device", None),
            place("devices.add-passkey", "Add a passkey", "Add a passkey as a way to sign in", &["passkey"], "add-passkey", None),
            place("devices.add-key", "Add a security key", "Add a hardware security key as a way to sign in", &["security key", "yubikey"], "add-key", None),
        ],
        vec![],
        vec![],
        vec![],
    )
}

pub fn computers() -> Manifest {
    let read = |id: &str, title: &str, description: &str, params: Vec<Param>, request: &str| Action {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        params,
        effect: Effect::Read,
        request: request.into(),
        undo: None,
        needs: Some("computers".into()),
    };
    manifest(
        "computers",
        vec![place("computers.open", "Computers", "Computers running on your boxes, reached from anywhere", &["my computers", "remote computers", "vms"], "computers", Some("computers"))],
        vec![],
        vec![
            read("computers.list", "List computers", "Read the names of the member's computers", vec![], "computers.list"),
            read(
                "computers.reach",
                "How to reach a computer",
                "Read a computer's internal name and whether it is reached only through the app",
                vec![Param::new("name", ParamType::Item { kind: "computer".into() })],
                "computers.reach",
            ),
        ],
        vec![],
    )
}

pub fn games() -> Manifest {
    manifest(
        "games",
        vec![place("games.library", "Games", "Game servers for you and your friends", &["game servers", "minecraft"], "games", Some("games"))],
        vec![],
        vec![],
        vec![],
    )
}

pub fn home() -> Manifest {
    manifest(
        "home",
        vec![
            place("home.start", "Home", "The start screen with every app", &["home", "start", "main screen"], "home", None),
            place("home.search", "Search", "Search everything across your apps", &["search", "find"], "search", None),
            place("home.whats-new", "What's new", "What changed in this version of Commonty", &["what's new", "release notes", "changelog"], "whats-new", None),
            place("home.bug-report", "Report a bug", "Send a report of something that went wrong", &["bug", "report a problem", "something is broken"], "bug-report", None),
        ],
        vec![],
        vec![],
        vec![routine(
            "home.status",
            "Is everything OK?",
            "Check backups, boxes, devices and the network, and say what needs attention",
            vec![
                go("backups.status"),
                say("Backups: check that each device shows a recent backup."),
                go("settings.hardware"),
                say("Boxes: each should show as reached."),
                go("network.settings"),
                say("Network: your devices and boxes should be listed."),
                Step::End,
            ],
        )],
    )
}

pub fn all() -> Vec<W9App> {
    [settings(), backups(), network(), devices(), computers(), games(), home()].into_iter().map(W9App::new).collect()
}
