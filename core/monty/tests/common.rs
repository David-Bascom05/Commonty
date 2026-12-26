#![allow(dead_code)]
use commonty_monty::types::*;

pub fn place(id: &str, title: &str, d: &str) -> Place {
    Place { id: id.into(), title: title.into(), description: d.into(), aliases: vec![] }
}

/// A frozen stand-in for W2's `files+git+settings` fixture.
pub fn registry() -> Registry {
    Registry {
        places: vec![
            place("files.home", "Files", "All your files and folders"),
            place("files.trash", "Trash", "Deleted files kept 30 days; restore or empty them"),
            place("files.sharing", "Sharing", "Who has access to a folder"),
            place("git.repos", "Repositories", "Your code repositories"),
            place("settings.apps", "Apps", "Switch Commonty apps on or off"),
            place("settings.devices", "Devices", "Your devices"),
        ],
        routines: vec![
            Routine { id: "files.tour".into(), title: "Files tour".into(), description: "A walk through Files".into(), params: vec![] },
            Routine {
                id: "settings.point".into(),
                title: "Where is it".into(),
                description: "Point at a button".into(),
                params: vec![Param { name: "what".into(), ty: ParamType::Enum(vec!["share".into(), "trash".into()]) }],
            },
        ],
        actions: vec![
            Action {
                id: "files.move".into(),
                title: "Move".into(),
                description: "Move an item into a folder".into(),
                params: vec![
                    Param { name: "item".into(), ty: ParamType::Item("file".into()) },
                    Param { name: "to".into(), ty: ParamType::Item("folder".into()) },
                ],
                effect: Effect::Change,
            },
            Action {
                id: "git.star".into(),
                title: "Star".into(),
                description: "Star a repository".into(),
                params: vec![Param { name: "repo".into(), ty: ParamType::Item("repo".into()) }],
                effect: Effect::Change,
            },
            Action {
                id: "files.note".into(),
                title: "Note".into(),
                description: "Add a note".into(),
                params: vec![Param { name: "text".into(), ty: ParamType::Text(20) }, Param { name: "n".into(), ty: ParamType::Int(1, 5) }, Param { name: "pin".into(), ty: ParamType::Bool }],
                effect: Effect::Change,
            },
            // never allowed to be chosen, whatever an app publishes
            Action { id: "devices.remove".into(), title: "Remove device".into(), description: "x".into(), params: vec![], effect: Effect::Risky },
        ],
    }
}

pub fn item(id: &str, kind: &str, title: &str, origin: Origin) -> ItemRef {
    ItemRef { id: id.into(), kind: kind.into(), title: title.into(), origin }
}

pub fn state() -> AppState {
    AppState {
        app: "files".into(),
        place: "files.home".into(),
        title: "Files".into(),
        summary: "Files, folder Taxes 2026, 3 selected".into(),
        selection: vec![item("f1", "file", "invoice.pdf", Origin::Member)],
        visible: vec![],
        fields: vec![],
    }
}
