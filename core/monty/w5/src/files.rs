//! Files for Monty (monty.md, W5). Built on what the app has on main: a
//! flat list of named things whose slashes are folders, the Files screen
//! and one file's viewer. Trash, restore and sharing are not in the app yet
//! (files-drive.md is in flux): no place or action is published for them
//! until they are (see Gaps in the handoff).
use crate::standin::*;
use std::collections::BTreeMap;

/// One entry of `list_things`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thing {
    pub name: String,
    pub time: i64,
    pub size: u64,
    /// None: the member's own; Some: a space someone else shares
    pub namespace: Option<String>,
}

/// A path as Monty may name it: no `..`, no leading slash, no empty
/// segment, no backslash or control character (Threats, 3)
pub fn normalise(path: &str) -> Option<String> {
    if path.is_empty() || path.len() > 1024 {
        return None;
    }
    if path.chars().any(|c| c == '\\' || c.is_control()) {
        return None;
    }
    let ok = path.split('/').all(|s| !s.is_empty() && s != "." && s != "..");
    ok.then(|| path.to_string())
}

fn place(id: &str, title: &str, description: &str, say: &[&str], screen: &str, params: &[(&str, Param)], route: &[(&str, &str)]) -> Place {
    Place {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        say: say.iter().map(|s| s.to_string()).collect(),
        route: ScreenRoute { screen: screen.into(), params: route.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() },
        params: params.iter().map(|(n, p)| (n.to_string(), p.clone())).collect(),
        needs: "files".into(),
    }
}

pub fn manifest() -> Manifest {
    Manifest {
        app: "files".into(),
        version: 1,
        places: vec![
            place("files.home", "Files", "Your files by folder, with search by name", &["files", "my files", "documents"], "files", &[], &[]),
            place(
                "files.folder",
                "A folder",
                "One folder of your files, opened from the top or from the folder you name",
                &["open folder", "go to the folder"],
                "files",
                &[("folder", Param::Item("folder".into()))],
                &[("folder", "$folder")],
            ),
            place(
                "files.file",
                "A file",
                "One file, shown in the app, as text when it is text",
                &["open file", "show me the file"],
                "file",
                &[("file", Param::Item("file".into()))],
                &[("name", "$file")],
            ),
        ],
        routines: vec![Routine {
            id: "files.tour".into(),
            title: "Tour of Files".into(),
            description: "A short tour of the Files page: folders, search and opening a file".into(),
            needs: "files".into(),
            steps: vec![
                Step::Go("files.home".into()),
                Step::Say("These are your files. Folders come first, then files, each with when it changed and its size.".into()),
                Step::Point { control: "files.search".into(), text: "Type here to find a file by name.".into() },
                Step::Point { control: "files.table".into(), text: "Click a folder to open it, or a file to read it.".into() },
                Step::End,
            ],
        }],
        controls: vec![
            Control { id: "files.search".into(), place: "files.home".into(), label: "Search".into() },
            Control { id: "files.table".into(), place: "files.home".into(), label: "The files table".into() },
        ],
        actions: vec![Action {
            id: "files.list".into(),
            title: "List files".into(),
            description: "List the files and folders under a folder, or every file when no folder is given".into(),
            params: vec![("prefix".into(), Param::Path)],
            effect: Effect::Read,
            request: "files.list".into(),
            undo: None,
        }],
        index_kinds: vec!["folder".into(), "file".into()],
    }
}

fn parent(name: &str) -> &str {
    name.rfind('/').map_or("", |i| &name[..i])
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Folders and files the member might want to go to. Names and counts only,
/// never contents. Anything from a space someone else shares is `foreign`
pub fn index(things: &[Thing]) -> Vec<IndexItem> {
    let mut folders: BTreeMap<String, (u64, i64, bool)> = BTreeMap::new();
    let mut out = Vec::new();
    for t in things {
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
            id: format!("file:{name}"),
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
            id: format!("folder:{path}"),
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

/// What the Files screen says about itself. `selected` are file names (the
/// screen has no multi-select on main, so it is at most the open file)
pub fn state(folder: &str, things: &[Thing], selected: &[String]) -> AppState {
    let folder = normalise(folder).unwrap_or_default();
    let pre = if folder.is_empty() { String::new() } else { format!("{folder}/") };
    let mut here: Vec<ItemRef> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut files = 0usize;
    for t in things.iter().filter(|t| t.name.starts_with(&pre)) {
        let rest = &t.name[pre.len()..];
        match rest.find('/') {
            Some(i) => {
                if seen.insert(rest[..i].to_string()) {
                    here.push(ItemRef { id: format!("folder:{pre}{}", &rest[..i]), kind: "folder".into(), title: rest[..i].to_string() });
                }
            }
            None => {
                files += 1;
                here.push(ItemRef { id: format!("file:{}", t.name), kind: "file".into(), title: rest.to_string() });
            }
        }
    }
    let folders = seen.len();
    let s = |n: usize| if n == 1 { "" } else { "s" };
    AppState {
        app: "files".into(),
        place: if folder.is_empty() { "files.home" } else { "files.folder" }.into(),
        title: if folder.is_empty() { "Files".into() } else { last(&folder).to_string() },
        summary: format!(
            "Files, {}, {folders} folder{}, {files} file{}",
            if folder.is_empty() { "the top".to_string() } else { format!("folder {folder}") },
            s(folders),
            s(files)
        ),
        selection: selected
            .iter()
            .filter_map(|n| normalise(n))
            .map(|n| ItemRef { id: format!("file:{n}"), kind: "file".into(), title: last(&n).to_string() })
            .collect(),
        visible: here,
        fields: vec![Field { name: "folder".into(), value: folder, origin: Origin::Member, share: Share::Decide }],
    }
    .capped()
}

fn p(target: &'static str, text: &'static str) -> Phrasing {
    Phrasing { target, text }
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
        p("files.list", "list my files"),
        p("files.list", "what files do I have in taxes"),
        p("files.list", "list everything in the receipts folder"),
        p("files.list", "show every file name"),
        p("files.list", "ls taxes"),
    ]
}
