//! The pictures of a shared team's texts (docs/design/projects.md, Teams with
//! other people): each is in its writer's own storage under its address
//! (../pictures.rs), and is put under the same address in the namespace that
//! has the text, before it. Another's is brought when it is first looked at,
//! and kept on this device
use super::*;
use commonty_app_device::kept::KeptFiles;
use commonty_projects::store::{Entity, Key as Field, Team};
use serde_json::Value;

// the pictures' addresses in a value, whatever holds them
fn addresses(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::String(s) => {
            for (i, _) in s.match_indices(".commonty/projects/") {
                let end = s[i..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '/')).map_or(s.len(), |e| i + e);
                if crate::pictures::is_one(&s[i..end]) {
                    out.insert(s[i..end].to_string());
                }
            }
        }
        Value::Array(all) => all.iter().for_each(|x| addresses(x, out)),
        Value::Object(o) => o.values().for_each(|x| addresses(x, out)),
        _ => {}
    }
}

// not what was taken back, nor a comment or an update as it read before it was
// changed
fn stands(t: &Team, c: &Change) -> bool {
    let of = |field: &str| t.reg(&Field::new(c.key.entity, &c.key.id, field));
    let again = c.key.entity == Entity::Comment && c.key.field == "created" && of("text").is_some()
        || c.key.entity == Entity::Update && c.key.field == "update" && of("edited").is_some_and(|r| !r.value.is_null());
    of(&c.key.field).is_some_and(|r| r.stamp == c.stamp) && !again && of("deleted").is_none_or(|r| r.value != true)
}

/// Those that the person's own words show, as they stand: no text of another
/// makes this device hand out a picture. `project`: only that one's texts
/// Others' words that came with an issue the person moved here show only what
/// the team they were written in has
pub(super) fn shown(s: &Sitting, team: &str, me: &str, project: Option<&str>) -> BTreeSet<String> {
    let known = std::cell::LazyCell::new(|| Known::read(s.device()));
    let mut out = BTreeSet::new();
    let _ = s.memory(|o: &mut crate::Open| {
        let Some(t) = o.ws.as_ref().and_then(|w| w.teams.iter().find(|e| e.team.id == team)).map(|e| &e.team) else { return };
        let mut take = |c: &Change| {
            if c.author != me {
                return;
            }
            let Some(from) = t.others_of(&c.key) else { return addresses(&c.value, &mut out) };
            let mut all = BTreeSet::new();
            addresses(&c.value, &mut all);
            let of = |name: &String, team: &str| name.strip_prefix(".commonty/projects/").and_then(|n| n.strip_prefix(team)).is_some_and(|n| n.starts_with('/'));
            all.retain(|n| of(n, team) || of(n, from) && known.0.get(from).is_some_and(|s| s.pictures.contains(n)));
            out.append(&mut all);
        };
        match project {
            Some(p) => t.copy_of(p, &Default::default()).iter().for_each(&mut take),
            None => t.changes().iter().filter(|c| stands(t, c)).for_each(&mut take),
        }
    });
    out
}

/// Puts those of `shown` that are not in the namespace yet, one by one. One
/// that cannot be read here now holds up nothing: the next round tries again
pub(super) fn give(device: &Device, ns: &Namespace, shown: BTreeSet<String>, there: &mut BTreeSet<String>) {
    for name in shown {
        if there.contains(&name) {
            continue;
        }
        // (one of another in a text moved here: from their team, or as it was brought)
        let put = crate::pictures::kept(device).read(device, &name).or_else(|_| read(device, &name)).and_then(|bytes| {
            device.with_shared(ns.clone(), true, |c| {
                if c.entries().iter().any(|e| e.name == name) {
                    return Ok(());
                }
                c.put(&name, &bytes, crate::now() as u64)?;
                c.commit().map(|_| ())
            })
        });
        match put {
            Ok(()) => { there.insert(name); }
            Err(e) => eprintln!("projects: a picture is not in its team yet: {e}"),
        }
    }
}

// apart from the person's own, which go to their storage
fn brought(device: &Device) -> KeptFiles {
    KeptFiles { dir: device.dir.join(APP).join("theirs"), ..crate::pictures::kept(device) }
}

/// Another's picture, from this device or from the team that has it
pub fn read(device: &Device, name: &str) -> Result<Vec<u8>, String> {
    let kept = brought(device);
    if kept.at(name).is_some() {
        return kept.read(device, name);
    }
    let known = Known::read(device);
    let team = known.0.iter().filter(|(_, s)| s.pictures.contains(name)).map(|(t, s)| namespace(&s.space, t));
    let given = known.0.values().flat_map(|s| s.projects.iter().filter(|(_, g)| g.pictures.contains(name)).map(|(p, _)| given::namespace(&s.space, p)));
    let mut out = Err("That picture is not here yet".to_string());
    for ns in team.chain(given) {
        out = device.with_shared(ns, false, |c| {
            let e = c.entries().into_iter().find(|e| e.name == name).ok_or("That picture is not here yet")?;
            if e.size > crate::pictures::MOST as u64 {
                return Err("That is not a picture".into());
            }
            c.signed(name)?.ok_or("nobody signed it")?;
            c.get(name)
        });
        if let Ok(bytes) = &out {
            let seal = device.read_copy()?.device_key().seal_public();
            // shown all the same when it cannot be kept
            if let Err(e) = kept.keep(&seal, name, &mut bytes.as_slice()) {
                eprintln!("projects: a picture is not kept here: {e}");
            }
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_pictures_of_a_text_are_found_and_nothing_else_is() {
        let one = |n: char| format!(".commonty/projects/{}/f/{}", "a".repeat(32), n.to_string().repeat(32));
        let text = format!("See ![x]({}) and ![]({}). Not .commonty/projects/you nor {}/more", one('1'), one('2'), one('3'));
        let mut out = BTreeSet::new();
        addresses(&json!({ "text": text, "n": [one('4')] }), &mut out);
        assert_eq!(out, BTreeSet::from([one('1'), one('2'), one('4')]));
    }
}
