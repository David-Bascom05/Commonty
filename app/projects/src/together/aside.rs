//! Teams this person made in a space that this device's list does not have
//! (docs/design/projects.md, Teams not in your list): their files are in the
//! person's own storage, and no namespace was ever made of them. Nothing is
//! put back, and nothing shared, until the person asks for it.
use super::*;
use crate::log::Part;
use commonty_projects::store::Entity;

/// One such team
pub struct Aside {
    pub team: String,
    pub name: String,
    pub space: String,
}

// what the person's own files say of a team not in the list: its name and
// space, if they made it
fn founded(team: &str, parts: &[Part], me: &str) -> Option<Aside> {
    let of = |field: &str| parts.iter().flat_map(|p| &p.changes).filter(|c| c.key.entity == Entity::Team && c.key.field == field).max_by_key(|c| c.stamp);
    of("founder").filter(|c| c.author == me)?;
    let name = of("name")?.value.as_str()?.to_string();
    Some(Aside { team: team.into(), name, space: parts.first()?.space.clone() })
}

/// Every team of this person's that is not in the list. One they may no longer
/// reach is none: its space is not theirs any more, or they do not write there
pub fn all(device: &Device) -> Result<Vec<Aside>, String> {
    use commonty_app_core::org::Org;
    use commonty_app_org::prelude::*;
    let known = Known::read(device);
    let mut parts: BTreeMap<String, Vec<Part>> = BTreeMap::new();
    for name in crate::files(device)?.1.into_keys().filter(|n| n.shared && n.given.is_none() && !known.0.contains_key(&n.team)) {
        parts.entry(name.team.clone()).or_default().extend(crate::parts(device, &name)?.0);
    }
    if parts.is_empty() {
        return Ok(vec![]);
    }
    let (users, account) = (device.users()?, device.account_key()?);
    let me = hex::encode(account);
    let mut found: BTreeMap<String, Vec<Aside>> = BTreeMap::new();
    for a in parts.iter().filter_map(|(t, p)| founded(t, p, &me)) {
        found.entry(a.space.clone()).or_default().push(a);
    }
    let spaces: BTreeSet<String> = device.org(&Org::List)?.as_array().into_iter().flatten().filter_map(|o| o["id"].as_str().map(String::from)).collect();
    let mut out = vec![];
    for (space, teams) in found.into_iter().filter(|f| spaces.contains(&f.0)) {
        // one with a namespace is brought by the next round, not from here
        let listed: BTreeSet<String> = device.shared_namespaces(&space, Service::Files)?.iter().filter_map(team_of).collect();
        let teams: Vec<Aside> = teams.into_iter().filter(|a| !listed.contains(&a.team)).collect();
        if teams.is_empty() {
            continue;
        }
        let id = commonty_accounts::users::hex32(&space)?;
        let key = device.with_client(|c| Ok(c.device_key()))?;
        let chain = users.access_read(&id, &account, &Speak(key.as_ref()) as &dyn Speaker)?;
        let things = teams.iter().map(|a| Ok((a.team.clone(), commonty_accounts::users::hex32(&namespace(&space, &a.team).thing)?))).collect::<Result<Vec<_>, String>>()?;
        let people = fold(&chain, &users, &id, crate::now() as u64, &things)?;
        out.extend(teams.into_iter().filter(|a| people.get(&a.team).and_then(|p| p.get(&me)).is_some_and(|s| s.level() >= given::WRITE)));
    }
    Ok(out)
}

/// Puts one back in the list, as if it was just made
pub fn put_back(device: &Device, who: &str, team: &str) -> Result<(), String> {
    let a = all(device)?.into_iter().find(|a| a.team == team).ok_or("That team is in your list already, or its family or organisation is not yours any more")?;
    let (_, seats) = begin(device, who, &a.space)?;
    made(device, team, &seats)
}
