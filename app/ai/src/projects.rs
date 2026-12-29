//! Projects on this device (core/ai/core/src/project.rs): the page's calls,
//! and what a chat is given of its project as it is asked.
use crate::{change, copies, files, gone, load_path, names, now, purge_mark, AiDevice};
use commonty_ai::chat::{id_ok, new_id, Meta};
use commonty_ai::files::{File, MOST_FILES};
use commonty_ai::keep::Loaded;
use commonty_ai::project::{about_path, file_path, About, Project, FOLDER, MOST_NAME, MOST_TOLD};
use commonty_app_device::device::Device;
use serde_json::{json, Value};

const UNREAD: &str = "This chat's project can't be read now, so nothing was sent";

fn about(d: &Device, id: &str) -> Loaded<About> {
    about_path(id).map_or(Loaded::Unreadable, |p| load_path(d, &p, About::parse, About::merge))
}

/// Its files by their ids, those taken out left out
fn files_of(d: &Device, id: &str) -> Result<Vec<(String, File)>, String> {
    let gone = gone(d)?;
    let folder = format!("{FOLDER}{id}/");
    let mut out = vec![];
    for n in names(d, &folder)? {
        let file = &n[folder.len()..];
        if !id_ok(file) || gone.contains(file) {
            continue;
        }
        let bytes = copies(d, &n)?.0;
        out.push((file.to_string(), bytes.first().and_then(|b| serde_json::from_slice(b).ok()).ok_or("a file of this project cannot be read")?));
    }
    out.sort_by(|a: &(String, File), b| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()).then(a.0.cmp(&b.0)));
    Ok(out)
}

/// What the project of a chat gives it. A deleted one gives nothing, nor one another device has not sent yet
pub fn of(d: &Device, meta: &Meta) -> Result<Project, String> {
    let id = &meta.folder;
    if !id_ok(id) || gone(d)?.contains(id) {
        return Ok(Project::default());
    }
    let About { name, told, .. } = match about(d, id) {
        Loaded::Value(a) => a,
        Loaded::Missing => return Ok(Project::default()),
        Loaded::Unreadable => return Err(UNREAD.into()),
    };
    Ok(Project { id: id.clone(), name, told, remembered: vec![], files: files_of(d, id).map_err(|_| UNREAD)?.into_iter().map(|f| f.1).collect() })
}

/// For a chat that is put into one: it is there
pub fn there(d: &Device, id: &str) -> Result<(), String> {
    if gone(d)?.contains(id) || !matches!(about(d, id), Loaded::Value(_)) { Err("this project is not here any more".into()) } else { Ok(()) }
}

pub fn list(d: &Device) -> Result<Vec<Value>, String> {
    let gone = gone(d)?;
    let mut all: Vec<(String, String)> = names(d, FOLDER)?
        .into_iter()
        .filter_map(|n| Some(n.strip_prefix(FOLDER)?.strip_suffix("/about")?.to_string()))
        .filter(|id| !gone.contains(id))
        .filter_map(|id| match about(d, &id) {
            Loaded::Value(a) => Some((a.name, id)),
            _ => None,
        })
        .collect();
    all.sort_by_key(|(name, id)| (name.to_lowercase(), id.clone()));
    Ok(all.into_iter().map(|(name, id)| json!({ "id": id, "name": name })).collect())
}

fn view(d: &Device, id: &str) -> Result<Value, String> {
    there(d, id)?;
    let a = about(d, id).for_write(About::default())?;
    let files: Vec<Value> = files_of(d, id)?.into_iter().map(|(id, f)| json!({ "id": id, "name": f.name, "chars": f.text.chars().count(), "cut": f.cut })).collect();
    Ok(json!({ "id": id, "name": a.name, "told": a.told, "files": files }))
}

/// `what`: one of the page's `project…` calls
pub fn handle(d: &Device, what: &str, action: &Value) -> Result<Value, String> {
    let id = match action["id"].as_str() {
        Some(id) if id_ok(id) => id.to_string(),
        None if what == "projectSet" => new_id(),
        _ => return Err("which project".into()),
    };
    match what {
        "project" => {}
        "projectSet" => {
            let new = action["id"].is_null();
            if !new {
                there(d, &id)?;
            }
            let name = action["name"].as_str().map(|n| n.split_whitespace().collect::<Vec<_>>().join(" "));
            if name.as_deref().map_or(new, str::is_empty) {
                return Err("Name the project".into());
            }
            let told = action["told"].as_str();
            if name.as_ref().is_some_and(|n| n.chars().count() > MOST_NAME) || told.is_some_and(|t| t.chars().count() > MOST_TOLD) {
                return Err("too long".into());
            }
            change(d, &about_path(&id).ok_or("which project")?, About::parse, About::merge, serde_json::to_vec, |a| {
                if let Some(n) = &name {
                    a.name = n.clone();
                }
                if let Some(t) = told {
                    a.told = t.into();
                }
                a.at = now().max(a.at);
            })?;
        }
        "projectFile" => {
            there(d, &id)?;
            if files_of(d, &id)?.len() >= MOST_FILES {
                return Err(format!("A project has at most {MOST_FILES} files"));
            }
            // its words: the file itself is not kept
            let f: File = serde_json::from_value(files::read(action)?).map_err(|e| e.to_string())?;
            if f.name.chars().count() > 255 {
                return Err("its name is too long".into());
            }
            d.ai_write(&file_path(&id, &new_id()).ok_or("which project")?, &serde_json::to_vec(&f).map_err(|e| e.to_string())?)?;
        }
        // marked at once; the files themselves go behind the window, with every version of them
        "projectFileOff" => purge_mark(d, action["file"].as_str().filter(|f| id_ok(f)).ok_or("which file")?)?,
        "projectDelete" => {
            purge_mark(d, &id)?;
            return Ok(json!({ "ok": true }));
        }
        _ => return Err("not an AI action".into()),
    }
    view(d, &id)
}

