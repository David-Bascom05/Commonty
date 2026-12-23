//! The fixture registries the other workstreams work against until their
//! own manifests land: `files+git+settings@v3`, Passwords (the sensitivity
//! case), and a large synthetic one for grammar-size tests.
//!
//! A fixture is data, but it is built through the real validators in the
//! tests, so it is a worked example of a clean manifest too.

use crate::index::{IndexItem, IndexSpec};
use crate::limits::Limits;
use crate::manifest::*;
use crate::registry::Registry;
use crate::requests::RequestSet;
use crate::state::*;

/// agent.md's requests, plus the three the design page's examples need that
/// are not in agent.md yet (a service adds its own in its pull request).
pub fn requests() -> RequestSet {
    RequestSet::agent()
        .with("files.move", Effect::Change)
        .with("git.star", Effect::Change)
        .with("settings.setApp", Effect::Change)
}

fn place(id: &str, title: &str, description: &str, screen: &str, needs: Option<&str>) -> Place {
    Place {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        say: vec![],
        route: ScreenRoute {
            screen: screen.into(),
        },
        params: vec![],
        needs: needs.map(Into::into),
    }
}

fn item(kind: &str) -> Vec<Param> {
    vec![Param::new("item", ParamType::Item { kind: kind.into() })]
}

fn action(
    id: &str,
    title: &str,
    description: &str,
    params: Vec<Param>,
    effect: Effect,
    request: &str,
    needs: Option<&str>,
) -> Action {
    Action {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        params,
        effect,
        request: request.into(),
        undo: None,
        needs: needs.map(Into::into),
    }
}

fn say(text: &str) -> Step {
    Step::Say { text: text.into() }
}

pub fn files() -> Manifest {
    let mut trash = place(
        "files.trash",
        "Trash",
        "Deleted files kept 30 days; restore or empty them",
        "files/trash",
        Some("files"),
    );
    trash.say = vec!["trash".into(), "bin".into(), "deleted files".into()];
    let mut folder = place(
        "files.folder",
        "Folder",
        "The contents of one folder",
        "files/folder",
        Some("files"),
    );
    folder.params = item("folder");
    let mut sharing = place(
        "files.sharing",
        "Sharing",
        "Who has access to a folder, and how to change it",
        "files/sharing",
        Some("files"),
    );
    sharing.params = item("folder");
    let mut mv = action(
        "files.move",
        "Move",
        "Move files or folders into another folder",
        vec![
            Param::new(
                "what",
                ParamType::Item {
                    kind: "file".into(),
                },
            ),
            Param::new(
                "to",
                ParamType::Item {
                    kind: "folder".into(),
                },
            ),
        ],
        Effect::Change,
        "files.move",
        Some("files"),
    );
    mv.undo = Some("files.move-back".into());
    Manifest {
        app: "files".into(),
        version: 3,
        places: vec![
            place(
                "files.home",
                "Files",
                "All the member's files and folders",
                "files/home",
                Some("files"),
            ),
            trash,
            folder,
            sharing,
        ],
        controls: vec![Control {
            id: "files.share-button".into(),
            place: "files.folder".into(),
            label: "Share".into(),
        }],
        actions: vec![
            action(
                "files.list",
                "List files",
                "List the files under a folder",
                vec![Param::new("prefix", ParamType::Path)],
                Effect::Read,
                "files.list",
                Some("files"),
            ),
            mv,
            action(
                "files.move-back",
                "Move back",
                "Put moved files back where they were",
                vec![Param::new(
                    "what",
                    ParamType::Item {
                        kind: "file".into(),
                    },
                )],
                Effect::Change,
                "files.move",
                Some("files"),
            ),
            action(
                "files.delete",
                "Delete",
                "Delete a file; it stays in Trash for 30 days",
                vec![Param::new(
                    "what",
                    ParamType::Item {
                        kind: "file".into(),
                    },
                )],
                Effect::Risky,
                "files.delete",
                Some("files"),
            ),
        ],
        routines: vec![
            Routine {
                id: "files.tour".into(),
                title: "Tour of Files".into(),
                description: "A short tour of the Files page".into(),
                params: vec![],
                needs_service: Some("files".into()),
                needs_place: Some("files.home".into()),
                steps: vec![
                    say("This is where your files live."),
                    Step::Go {
                        place: "files.trash".into(),
                        params: Default::default(),
                    },
                    say("Deleted files wait here for 30 days."),
                ],
            },
            Routine {
                id: "files.where-share".into(),
                title: "Where is the Share button".into(),
                description: "Point at the Share button in a folder".into(),
                params: vec![],
                needs_service: Some("files".into()),
                needs_place: None,
                steps: vec![
                    Step::Go {
                        place: "files.folder".into(),
                        params: Default::default(),
                    },
                    Step::Point {
                        control: "files.share-button".into(),
                        text: "Share a folder from here.".into(),
                    },
                    Step::Wait {
                        event: WaitEvent::Clicked {
                            control: "files.share-button".into(),
                        },
                        timeout_secs: 60,
                    },
                    Step::End,
                ],
            },
        ],
        index: IndexSpec {
            kinds: vec!["folder".into(), "file".into()],
            default_on: true,
        },
        state: StateSchema {
            shares: true,
            fields: vec![
                FieldSpec {
                    name: "sort".into(),
                    origin: Origin::App,
                    share: Share::Decide,
                },
                FieldSpec {
                    name: "folder".into(),
                    origin: Origin::Member,
                    share: Share::Handoff,
                },
                FieldSpec {
                    name: "shared-with".into(),
                    origin: Origin::Foreign,
                    share: Share::Decide,
                },
                FieldSpec {
                    name: "link".into(),
                    origin: Origin::App,
                    share: Share::Never,
                },
            ],
        },
    }
}

pub fn git() -> Manifest {
    let mut repo = place(
        "git.repo",
        "Repository",
        "One repository: code, branches, issues and pull requests",
        "git/repo",
        Some("git"),
    );
    repo.params = item("repo");
    Manifest {
        app: "git".into(),
        version: 3,
        places: vec![
            place(
                "git.repos",
                "Repositories",
                "The member's repositories",
                "git/repos",
                Some("git"),
            ),
            repo,
        ],
        controls: vec![Control {
            id: "git.add-repo".into(),
            place: "git.repos".into(),
            label: "Add repository".into(),
        }],
        actions: vec![
            action(
                "git.star",
                "Star",
                "Star a repository",
                item("repo"),
                Effect::Change,
                "git.star",
                Some("git"),
            ),
            action(
                "git.public",
                "Make public",
                "Make a repository public",
                item("repo"),
                Effect::Risky,
                "git.public",
                Some("git"),
            ),
            action(
                "git.repos-list",
                "List repositories",
                "List the member's repositories",
                vec![],
                Effect::Read,
                "git.repos",
                Some("git"),
            ),
        ],
        routines: vec![Routine {
            id: "git.add-repo-tour".into(),
            title: "Add a repository".into(),
            description: "Walk through adding a repository".into(),
            params: vec![],
            needs_service: Some("git".into()),
            needs_place: None,
            steps: vec![
                Step::Go {
                    place: "git.repos".into(),
                    params: Default::default(),
                },
                Step::Point {
                    control: "git.add-repo".into(),
                    text: "Start here.".into(),
                },
                Step::Wait {
                    event: WaitEvent::Clicked {
                        control: "git.add-repo".into(),
                    },
                    timeout_secs: 120,
                },
                Step::Ask {
                    text: "Do you want it public or private?".into(),
                    buttons: vec![
                        Button {
                            id: "private".into(),
                            label: "Private".into(),
                        },
                        Button {
                            id: "public".into(),
                            label: "Public".into(),
                        },
                    ],
                },
                Step::Branch {
                    cond: "git.has-repos".into(),
                    then: vec![say("Your new repository is in the list.")],
                    otherwise: vec![Step::End],
                },
            ],
        }],
        index: IndexSpec {
            kinds: vec!["repo".into()],
            default_on: true,
        },
        state: StateSchema {
            shares: true,
            fields: vec![
                FieldSpec {
                    name: "branch".into(),
                    origin: Origin::App,
                    share: Share::Decide,
                },
                FieldSpec {
                    name: "last-commit".into(),
                    origin: Origin::Foreign,
                    share: Share::Decide,
                },
            ],
        },
    }
}

pub fn settings() -> Manifest {
    Manifest {
        app: "settings".into(),
        version: 3,
        places: vec![
            place(
                "settings.home",
                "Settings",
                "All the settings, by page",
                "settings/home",
                None,
            ),
            place(
                "settings.apps",
                "Apps",
                "Switch each Commonty app on or off",
                "settings/apps",
                None,
            ),
            // account screens: a place to go, never an action
            place(
                "settings.devices",
                "Devices",
                "The devices that can open this account; add or remove one",
                "settings/devices",
                None,
            ),
            place(
                "settings.network",
                "Network",
                "Boxes and how this device reaches them",
                "settings/network",
                None,
            ),
        ],
        controls: vec![Control {
            id: "settings.apps-games".into(),
            place: "settings.apps".into(),
            label: "Games".into(),
        }],
        actions: vec![action(
            "settings.apps.set",
            "Turn an app on or off",
            "Switch one app on or off in this space",
            vec![
                Param::new(
                    "app",
                    ParamType::Enum {
                        values: vec!["files".into(), "git".into(), "games".into()],
                    },
                ),
                Param::new("on", ParamType::Bool),
            ],
            Effect::Change,
            "settings.setApp",
            None,
        )],
        routines: vec![Routine {
            id: "settings.tour".into(),
            title: "Tour of Settings".into(),
            description: "A short tour of the Settings page".into(),
            params: vec![],
            needs_service: None,
            needs_place: None,
            steps: vec![
                Step::Go {
                    place: "settings.apps".into(),
                    params: Default::default(),
                },
                Step::Point {
                    control: "settings.apps-games".into(),
                    text: "Each app has a switch.".into(),
                },
            ],
        }],
        index: IndexSpec::none(),
        state: StateSchema {
            shares: true,
            fields: vec![FieldSpec {
                name: "page".into(),
                origin: Origin::App,
                share: Share::Decide,
            }],
        },
    }
}

/// Places and routines and nothing else: "connect a Bitwarden app".
pub fn passwords() -> Manifest {
    Manifest {
        app: "passwords".into(),
        version: 1,
        places: vec![place(
            "passwords.home",
            "Passwords",
            "The password manager",
            "passwords/home",
            Some("passwords"),
        )],
        controls: vec![],
        actions: vec![],
        routines: vec![Routine {
            id: "passwords.connect-bitwarden".into(),
            title: "Connect a Bitwarden app".into(),
            description: "Walk through connecting a Bitwarden app".into(),
            params: vec![],
            needs_service: Some("passwords".into()),
            needs_place: None,
            steps: vec![
                Step::Go {
                    place: "passwords.home".into(),
                    params: Default::default(),
                },
                say("Open your Bitwarden app and add this server."),
            ],
        }],
        index: IndexSpec::none(),
        state: StateSchema::none(),
    }
}

/// `files+git+settings@v3`: the registry W1, W3 and W4 use until the real
/// ones land.
pub fn files_git_settings() -> Registry {
    Registry::new(
        vec![files(), git(), settings()],
        &requests(),
        &Limits::default(),
    )
    .expect("the fixture is clean")
}

/// A well-formed state for each fixture app at its first place.
pub fn files_state() -> AppState {
    AppState {
        app: "files".into(),
        place: "files.folder".into(),
        title: "Taxes 2026".into(),
        summary: "Files, folder Taxes 2026, 12 items, 3 selected, sorted by date".into(),
        selection: vec![ItemRef {
            id: "files:f1".into(),
            kind: "file".into(),
            title: "w2.pdf".into(),
            origin: Origin::Member,
        }],
        visible: vec![],
        fields: vec![
            Field {
                name: "sort".into(),
                value: "date".into(),
                origin: Origin::App,
                share: Share::Decide,
            },
            Field {
                name: "shared-with".into(),
                value: "ana@example.org".into(),
                origin: Origin::Foreign,
                share: Share::Decide,
            },
        ],
        control_in_focus: None,
    }
}

pub fn files_items() -> Vec<IndexItem> {
    vec![
        IndexItem {
            id: "files:d1".into(),
            kind: "folder".into(),
            title: "Taxes 2026".into(),
            description: "Tax papers, 41 files".into(),
            place: "files.folder".into(),
            origin: Origin::Member,
            updated: 1_766_000_000,
        },
        IndexItem {
            id: "files:d2".into(),
            kind: "folder".into(),
            title: "Taxes 2025".into(),
            description: "Last year's tax papers, 38 files".into(),
            place: "files.folder".into(),
            origin: Origin::Member,
            updated: 1_740_000_000,
        },
    ]
}

/// A large synthetic registry: `apps` apps with `per` places each, and a
/// quarter as many actions, a tenth as many routines. For grammar-size and
/// registry-digest tests; deterministic.
pub fn large(apps: usize, per: usize) -> Registry {
    let mut ms = vec![];
    for a in 0..apps {
        let app = format!("app{a}");
        let mut m = Manifest {
            app: app.clone(),
            version: 1,
            places: vec![],
            controls: vec![],
            actions: vec![],
            routines: vec![],
            index: IndexSpec {
                kinds: vec!["thing".into()],
                default_on: true,
            },
            state: StateSchema::none(),
        };
        for p in 0..per {
            m.places.push(place(
                &format!("{app}.place-{p}"),
                &format!("Place {p} of {app}"),
                &format!("Synthetic place number {p} of the {app} app"),
                &format!("{app}/place-{p}"),
                None,
            ));
        }
        m.controls.push(Control {
            id: format!("{app}.control-0"),
            place: format!("{app}.place-0"),
            label: "Control".into(),
        });
        for x in 0..per / 4 {
            m.actions.push(action(
                &format!("{app}.act-{x}"),
                &format!("Action {x}"),
                &format!("Synthetic action number {x} of the {app} app"),
                vec![
                    Param::new(
                        "item",
                        ParamType::Item {
                            kind: "thing".into(),
                        },
                    ),
                    Param::new("n", ParamType::Int { lo: 0, hi: 99 }),
                ],
                Effect::Read,
                "files.list",
                None,
            ));
        }
        for r in 0..per / 10 {
            m.routines.push(Routine {
                id: format!("{app}.routine-{r}"),
                title: format!("Routine {r}"),
                description: format!("Synthetic routine number {r} of the {app} app"),
                params: vec![],
                needs_service: None,
                needs_place: None,
                steps: vec![
                    Step::Go {
                        place: format!("{app}.place-0"),
                        params: Default::default(),
                    },
                    Step::Point {
                        control: format!("{app}.control-0"),
                        text: "Here.".into(),
                    },
                ],
            });
        }
        ms.push(m);
    }
    let mut lim = Limits::default();
    lim.places = lim.places.max(per);
    lim.actions = lim.actions.max(per);
    lim.routines = lim.routines.max(per);
    Registry::new(ms, &requests(), &lim).expect("the large fixture is clean")
}
