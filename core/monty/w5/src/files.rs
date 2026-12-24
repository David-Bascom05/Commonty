//! Files for Monty (monty.md, W5), on what the app has on main: a flat list
//! of named things whose slashes are folders, the Files screen and one
//! file's viewer. Trash, restore and sharing are not in the app yet
//! (files-drive.md is in flux): no place or action is published for them
//! until they are.
use commonty_monty_api::phrasings::{p, Phrasing};
use commonty_monty_api::rows::{action, control, item, place};
use commonty_monty_api::manifest::{Effect, Manifest, Param, ParamType, Routine, Step, WaitEvent};
use commonty_monty_api::state::{AppState, FieldSpec, ItemRef, Origin, Share, StateSchema};
use commonty_monty_api::{IndexItem, IndexProvider, IndexSpec, MontyApp};
use std::collections::BTreeMap;

/// One entry of `list_things`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thing {
    pub name: String,
    pub time: u64,
    pub size: u64,
    /// None: the member's own; Some: a space someone else shares
    pub namespace: Option<String>,
}

/// A path as Monty may name it: no `..`, no leading slash, no empty
/// segment, no backslash or control character (Threats, 3)
pub fn normalise(path: &str) -> Option<String> {
    if path.is_empty() || path.len() > 1024 || path.chars().any(|c| c == '\\' || c.is_control()) {
        return None;
    }
    path.split('/').all(|s| !s.is_empty() && s != "." && s != "..").then(|| path.to_string())
}

pub fn manifest() -> Manifest {
    let say = |text: &str| Step::Say { text: text.into() };
    Manifest {
        app: "files".into(),
        version: 1,
        places: vec![
            place("files.home", "Files", "Your files by folder, with search by name", &["files", "my files", "documents"], "files/home", vec![], "files"),
            place(
                "files.folder",
                "A folder",
                "One folder of your files, opened from the top or from the folder you name",
                &["open folder", "go to the folder"],
                "files/folder",
                vec![item("folder", "folder")],
                "files",
            ),
            place(
                "files.file",
                "A file",
                "One file, shown in the app, as text when it is text",
                &["open file", "show me the file"],
                "files/file",
                vec![item("file", "file")],
                "files",
            ),
        ],
        controls: vec![control("files.search", "files.home", "Search"), control("files.table", "files.home", "The files table")],
        actions: vec![
            action(
                "files.list",
                "List files",
                "List the files and folders under a folder, or every file when no folder is given",
                vec![Param::new("prefix", ParamType::Path)],
                Effect::Read,
                "files.list",
                None,
                "files",
            ),
            // agent.md: asks every time, whatever the rules. No undo is published:
            // the app on main has no Trash to put it back from (files-drive.md)
            action("files.delete", "Delete a file", "Delete one file by name", vec![item("file", "file")], Effect::Risky, "files.delete", None, "files"),
        ],
        routines: vec![
            Routine {
                id: "files.tour".into(),
                title: "Tour of Files".into(),
                description: "A short tour of the Files page: folders, search and opening a file".into(),
                params: vec![],
                needs_service: Some("files".into()),
                needs_place: None,
                steps: vec![
                    Step::Go { place: "files.home".into(), params: Default::default() },
                    say("These are your files. Folders come first, then files, each with when it changed and its size."),
                    Step::Point { control: "files.search".into(), text: "Type here to find a file by name.".into() },
                    Step::Point { control: "files.table".into(), text: "Click a folder to open it, or a file to read it.".into() },
                    Step::End,
                ],
            },
            Routine {
                id: "files.where-search".into(),
                title: "Where to search files".into(),
                description: "Points at the search box of the Files page".into(),
                params: vec![],
                needs_service: Some("files".into()),
                needs_place: None,
                steps: vec![
                    Step::Go { place: "files.home".into(), params: Default::default() },
                    Step::Point { control: "files.search".into(), text: "Search by name here.".into() },
                    Step::Wait { event: WaitEvent::Clicked { control: "files.search".into() }, timeout_secs: 60 },
                    Step::End,
                ],
            },
        ],
        index: IndexSpec { kinds: vec!["folder".into(), "file".into()], default_on: true },
        state: StateSchema {
            shares: true,
            fields: vec![FieldSpec { name: "folder".into(), origin: Origin::Member, share: Share::Decide }],
        },
    }
}

fn parent(name: &str) -> &str {
    name.rfind('/').map_or("", |i| &name[..i])
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The Files screen as Monty sees it: what is in the account, the folder
/// open, and what is selected
pub struct Files {
    pub things: Vec<Thing>,
    pub folder: String,
    pub selected: Vec<String>,
}

impl IndexProvider for Files {
    /// Folders and files the member might want to go to: names and counts
    /// only, never contents. Anything from a space someone else shares is
    /// `foreign`
    fn items(&self, _space: &str) -> Vec<IndexItem> {
        let mut folders: BTreeMap<String, (u64, u64, bool)> = BTreeMap::new();
        let mut out = Vec::new();
        for t in &self.things {
            let Some(name) = normalise(&t.name) else { continue };
            let foreign = t.namespace.is_some();
            let mut dir = parent(&name);
            while !dir.is_empty() {
                let e = folders.entry(dir.to_string()).or_default();
                e.0 += 1;
                e.1 = e.1.max(t.time);
                e.2 |= foreign;
                dir = parent(dir);
            }
            let dir = parent(&name);
            out.push(IndexItem {
                id: format!("files:file:{name}"),
                kind: "file".into(),
                title: last(&name).to_string(),
                description: if dir.is_empty() { "In your files".into() } else { format!("In {dir}") },
                place: "files.file".into(),
                origin: if foreign { Origin::Foreign } else { Origin::Member },
                updated: t.time,
            });
        }
        for (path, (n, time, foreign)) in folders {
            out.push(IndexItem {
                id: format!("files:folder:{path}"),
                kind: "folder".into(),
                title: last(&path).to_string(),
                description: format!("{path}, {n} file{}", if n == 1 { "" } else { "s" }),
                place: "files.folder".into(),
                origin: if foreign { Origin::Foreign } else { Origin::Member },
                updated: time,
            });
        }
        out
    }
}

impl MontyApp for Files {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    fn state(&self) -> Option<AppState> {
        let folder = normalise(&self.folder).unwrap_or_default();
        let pre = if folder.is_empty() { String::new() } else { format!("{folder}/") };
        let origin = |t: &Thing| if t.namespace.is_some() { Origin::Foreign } else { Origin::Member };
        let mut here: Vec<ItemRef> = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut files = 0usize;
        for t in self.things.iter().filter(|t| t.name.starts_with(&pre) && normalise(&t.name).is_some()) {
            let rest = &t.name[pre.len()..];
            match rest.find('/') {
                Some(i) => {
                    if seen.insert(rest[..i].to_string()) {
                        here.push(ItemRef { id: format!("files:folder:{pre}{}", &rest[..i]), kind: "folder".into(), title: rest[..i].to_string(), origin: origin(t) });
                    }
                }
                None => {
                    files += 1;
                    here.push(ItemRef { id: format!("files:file:{}", t.name), kind: "file".into(), title: rest.to_string(), origin: origin(t) });
                }
            }
        }
        let folders = seen.len();
        let s = |n: usize| if n == 1 { "" } else { "s" };
        let selection = self
            .selected
            .iter()
            .filter_map(|n| normalise(n))
            .map(|n| {
                let foreign = self.things.iter().any(|t| t.name == n && t.namespace.is_some());
                ItemRef { id: format!("files:file:{n}"), kind: "file".into(), title: last(&n).to_string(), origin: if foreign { Origin::Foreign } else { Origin::Member } }
            })
            .collect();
        Some(AppState {
            app: "files".into(),
            place: if folder.is_empty() { "files.home" } else { "files.folder" }.into(),
            title: if folder.is_empty() { "Files".into() } else { last(&folder).to_string() },
            summary: format!(
                "Files, {}, {folders} folder{}, {files} file{}",
                if folder.is_empty() { "the top".to_string() } else { format!("folder {folder}") },
                s(folders),
                s(files)
            ),
            selection,
            visible: here,
            fields: vec![commonty_monty_api::Field { name: "folder".into(), value: folder, origin: Origin::Member, share: Share::Decide }],
            control_in_focus: None,
        })
    }

    fn index(&self) -> Option<&dyn IndexProvider> {
        Some(self)
    }
}

pub fn phrasings() -> Vec<Phrasing> {
    vec![
        p("files.home", "open my files"),
        p("files.home", "take me to files"),
        p("files.home", "where are my documents"),
        p("files.home", "files"),
        p("files.home", "show all my files"),
        p("files.home", "go to the top of files"),
        p("files.folder", "open the taxes folder"),
        p("files.folder", "go to my tax papers"),
        p("files.folder", "tax folder"),
        p("files.folder", "show me what is in the backup folder"),
        p("files.folder", "open folder Receipts 2026"),
        p("files.folder", "tax folder shar"),
        p("files.file", "open the lease"),
        p("files.file", "show me budget.txt"),
        p("files.file", "read notes.md"),
        p("files.file", "open that file called passport scan"),
        p("files.file", "the file named recipe"),
        p("files.tour", "show me around files"),
        p("files.tour", "how does the files page work"),
        p("files.tour", "tour of files"),
        p("files.tour", "what can I do in files"),
        p("files.tour", "explain this page"),
        p("files.where-search", "where do I search my files"),
        p("files.where-search", "where is the search box"),
        p("files.where-search", "how do I find a file by name"),
        p("files.where-search", "point at search"),
        p("files.where-search", "show me where to look for a file"),
        p("files.list", "list my files"),
        p("files.list", "what files do I have in taxes"),
        p("files.list", "list everything in the receipts folder"),
        p("files.list", "show every file name"),
        p("files.list", "ls taxes"),
        p("files.delete", "delete budget.txt"),
        p("files.delete", "remove the file notes.md"),
        p("files.delete", "get rid of the old lease"),
        p("files.delete", "delete that file"),
        p("files.delete", "erase passport scan"),
    ]
}
