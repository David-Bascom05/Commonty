//! What Settings, Backups, Network, Devices, Computers, Games and Home publish
//! to Monty (docs/design/monty.md, W9, pull request 1: places, controls,
//! actions, routines and phrasings; state and the index come with the panel).
//!
//! Account actions are places only: "go to Devices" is a place, a device
//! change is never an action (agent.md, What a program may ask).

pub mod phrases;
pub mod stand_in;

use stand_in::*;

/// Screens this window does not have yet; their places are published so the
/// phrasings and the contract test exist, and `needs` them to be built.
pub const PENDING_SCREENS: &[&str] = &["whatsNew", "bugReport"];

/// agent.md's request names that exist today, for the actions' `request`.
pub const AGENT_REQUESTS: &[&str] = &[
    "computers.list",
    "computers.reach",
    "computers.key",
];

/// Requests an action here needs that agent.md does not list. Adding one is a
/// promise change (W2 PR 3 and agent.md, and David's say: it is a thing the
/// member would notice). The contract test names them so none is silent.
pub const REQUESTS_TO_AGREE: &[&str] = &["apps.set"];

/// Id prefixes no action may carry (monty.md, Registration).
pub const FORBIDDEN_ACTION_PREFIXES: &[&str] = &["account.", "manage.", "devices.", "passwords."];

const fn route(screen: &'static str, tab: Option<&'static str>) -> ScreenRoute {
    ScreenRoute { screen, tab }
}

fn place(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    say: &'static [&'static str],
    r: ScreenRoute,
    needs: Option<&'static str>,
) -> Place {
    Place { id, title, description, say, route: r, needs }
}

fn control(id: &'static str, place: &'static str, label: &'static str) -> Control {
    Control { id, place, label }
}

pub fn settings() -> Manifest {
    let tab = |t| route("settings", Some(t));
    Manifest {
        app: "settings",
        version: 1,
        places: vec![
            place("settings.account", "Account", "Your name, sign-in methods, PIN, password and recovery key", &["my account", "recovery key", "pin"], tab("account"), None),
            place("settings.apps", "Apps", "Turn Commonty's apps on or off for you, on every device", &["apps", "turn apps on or off"], tab("apps"), None),
            place("settings.movies", "Movies settings", "How Movies plays, converts and casts", &["movie settings"], tab("movies"), Some("movies")),
            place("settings.admin", "Admin", "Members and invites, for the account's admin", &["members", "invites", "admin"], tab("admin"), None),
            place("settings.storage", "Storage", "How much space your boxes give and use, and Backups", &["storage", "space", "backups"], tab("storage"), None),
            place("settings.hardware", "Hardware", "Your boxes: add, rename, change or remove one", &["boxes", "my boxes"], tab("hardware"), None),
            place("settings.device", "This device", "This device's name, lock and what it keeps", &["this device", "this computer"], tab("device"), None),
            place("settings.network", "Network", "Your private network and its names", &["private network", "vpn"], tab("network"), None),
            place("settings.orgs", "Organisations", "Organisations you belong to or can found", &["organisations", "teams", "my team"], tab("orgs"), None),
            place("settings.developer", "Developer settings", "Let programs in a terminal use the app, and see which are connected", &["developer", "terminal access", "cli"], tab("developer"), None),
            place("settings.licences", "Licences", "The licences of the software Commonty is built from", &["licences", "open source"], route("licences", None), None),
        ],
        controls: vec![
            control("settings.apps-list", "settings.apps", "The list of apps with a switch each"),
            control("settings.add-box-button", "settings.hardware", "Add a box"),
            control("settings.add-device-button", "settings.device", "Add a device"),
        ],
        actions: vec![Action {
            id: "settings.app-switch",
            title: "Turn an app on or off",
            description: "Turn one of Commonty's apps on or off for the member, on every device",
            params: vec![
                ("app", Param::Enum(&["mail", "files", "photos", "movies", "git", "games", "computers", "sites"])),
                ("on", Param::Bool),
            ],
            effect: Effect::Change,
            request: "apps.set",
        }],
        routines: vec![
            Routine {
                id: "settings.connect-box",
                title: "Connect a box",
                description: "Walk through adding a box to the account",
                steps: vec![
                    Step::Go("settings.hardware"),
                    Step::Point { control: "settings.add-box-button", text: "Press Add a box" },
                    Step::Wait { text: "Follow the steps on screen; tell me when the box shows in the list" },
                    Step::Say("Done: the box is part of your account."),
                ],
            },
            Routine {
                id: "settings.apps-tour",
                title: "Tour of Apps",
                description: "Show where apps are switched on and off",
                steps: vec![
                    Step::Go("settings.apps"),
                    Step::Point { control: "settings.apps-list", text: "Each app has a switch; an app that is off disappears from Home" },
                ],
            },
        ],
        has_index: false,
    }
}

pub fn backups() -> Manifest {
    Manifest {
        app: "backups",
        version: 1,
        places: vec![
            place("backups.status", "Backups", "Whether your devices' backups are up to date and where they are kept", &["backup", "is my stuff backed up"], route("settings", Some("storage")), None),
            place("backups.photos", "Photos backup", "Whether this device's photos are backed up", &["photo backup"], route("photoSettings", None), Some("photos")),
        ],
        controls: vec![],
        actions: vec![],
        routines: vec![],
        has_index: false,
    }
}

pub fn network() -> Manifest {
    Manifest {
        app: "network",
        version: 1,
        places: vec![place("network.settings", "Private network", "Which of your devices and boxes are on your private network and their names", &["network", "vpn", "internal names"], route("settings", Some("network")), None)],
        controls: vec![],
        actions: vec![],
        routines: vec![],
        has_index: false,
    }
}

/// Places only: devices, passkeys, keys and boxes are account actions.
pub fn devices() -> Manifest {
    Manifest {
        app: "devices",
        version: 1,
        places: vec![
            place("devices.this", "This device", "This device and the others signed in to the account", &["my devices", "devices"], route("settings", Some("device")), None),
            place("devices.add", "Add a device", "Sign in a new phone or computer to the account", &["add a phone", "add a computer", "new device"], route("addDevice", None), None),
            place("devices.add-passkey", "Add a passkey", "Add a passkey as a way to sign in", &["passkey"], route("addPasskey", None), None),
            place("devices.add-key", "Add a security key", "Add a hardware security key as a way to sign in", &["security key", "yubikey"], route("addKey", None), None),
        ],
        controls: vec![control("devices.add-button", "devices.this", "Add a device")],
        actions: vec![],
        routines: vec![Routine {
            id: "devices.add-device",
            title: "Add a device",
            description: "Walk through signing in a new phone or computer",
            steps: vec![
                Step::Go("devices.this"),
                Step::Point { control: "devices.add-button", text: "Press Add a device" },
                Step::Wait { text: "Open Commonty on the new device and follow its steps; tell me when it is in" },
                Step::Say("Done: the new device is signed in."),
            ],
        }],
        has_index: false,
    }
}

pub fn computers() -> Manifest {
    Manifest {
        app: "computers",
        version: 1,
        places: vec![place("computers.open", "Computers", "Computers running on your boxes, reached from anywhere", &["my computers", "remote computers", "vms"], route("computers", None), Some("computers"))],
        controls: vec![],
        actions: vec![
            Action {
                id: "computers.list",
                title: "List computers",
                description: "Read the names of the member's computers",
                params: vec![],
                effect: Effect::Read,
                request: "computers.list",
            },
            Action {
                id: "computers.reach",
                title: "How to reach a computer",
                description: "Read a computer's internal name and whether it is reached only through the app",
                params: vec![("name", Param::Item("computer"))],
                effect: Effect::Read,
                request: "computers.reach",
            },
        ],
        routines: vec![],
        has_index: false,
    }
}

pub fn games() -> Manifest {
    Manifest {
        app: "games",
        version: 1,
        places: vec![place("games.library", "Games", "Game servers for you and your friends", &["game servers", "minecraft"], route("games", None), Some("games"))],
        controls: vec![],
        actions: vec![],
        routines: vec![],
        has_index: false,
    }
}

pub fn home() -> Manifest {
    Manifest {
        app: "home",
        version: 1,
        places: vec![
            place("home.start", "Home", "The start screen with every app", &["home", "start", "main screen"], route("home", None), None),
            place("home.search", "Search", "Search everything across your apps", &["search", "find"], route("search", None), None),
            place("home.whats-new", "What's new", "What changed in this version of Commonty", &["what's new", "release notes", "changelog"], route("whatsNew", None), None),
            place("home.bug-report", "Report a bug", "Send a report of something that went wrong", &["bug", "report a problem", "something is broken"], route("bugReport", None), None),
        ],
        controls: vec![control("home.status-tile", "home.start", "Status")],
        actions: vec![],
        routines: vec![Routine {
            id: "home.status",
            title: "Is everything OK?",
            description: "Check backups, boxes, devices and the network, and say what needs attention",
            steps: vec![
                Step::Go("backups.status"),
                Step::Say("Backups checked."),
                Step::Go("settings.hardware"),
                Step::Say("Boxes checked."),
                Step::Go("network.settings"),
                Step::Say("Network checked."),
            ],
        }],
        has_index: false,
    }
}

pub fn all() -> Vec<Manifest> {
    vec![settings(), backups(), network(), devices(), computers(), games(), home()]
}
