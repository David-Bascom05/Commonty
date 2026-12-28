//! Which of a server's files its install put there (games.md, Worlds): noted
//! as they are when the install script ends, by size and time of last change.
//! A file that differs from its note since is the server's own, and so is one
//! never noted: in doubt a file belongs to the world.
use crate::confined::{Folder, Mark};
use std::collections::BTreeMap;

const NOTED: &str = ".commonty/installed.json";
// what was here before an install that has not ended well yet
const BEFORE: &str = ".commonty/before-install.json";

type Marks = BTreeMap<String, Mark>;

fn read(server: &Folder, at: &str) -> Option<Marks> {
    server.exists(at).then(|| server.read(at).ok().and_then(|b| serde_json::from_slice(&b).ok())).flatten()
}

/// Before the install script runs. A try after one that failed keeps the
/// first one's look: what that one fetched is the install's too.
pub fn begin(server: &Folder) -> std::io::Result<()> {
    if read(server, BEFORE).is_none() {
        server.write(BEFORE, &serde_json::to_vec(&server.marks()?)?)?;
    }
    Ok(())
}

/// After it ended well: what was not here before is the install's, and what it
/// had put here that nothing else changed. A file of the server's own stays
/// that, whatever the script did to it (some touch every file's rights).
pub fn end(server: &Folder) -> std::io::Result<()> {
    let Some(before) = read(server, BEFORE) else { return Ok(()) };
    let had = read(server, NOTED).unwrap_or_default();
    let mut now = server.marks()?;
    now.retain(|p, _| before.get(p).is_none_or(|b| had.get(p) == Some(b)));
    server.write(NOTED, &serde_json::to_vec(&now)?)?;
    server.remove(BEFORE)
}

/// The game runs, or a world is put back, with a try that failed behind it:
/// nothing that comes now is taken for that try's. What it had fetched counts
/// as the server's own then.
pub fn play(server: &Folder) -> std::io::Result<()> {
    server.remove(BEFORE)
}

/// The files here that no install put there as they are now, with their sizes
pub fn own(server: &Folder) -> std::io::Result<Vec<(String, u64)>> {
    let noted = read(server, NOTED).unwrap_or_default();
    Ok(server.marks()?.into_iter().filter(|(p, m)| noted.get(p) != Some(m)).map(|(p, m)| (p, m.0)).collect())
}
