//! This box as a door for members' sites (docs/design/sites.md, The way in):
//! the keys of the tunnels the controller has it connect to, a file each
//! beside the journal, and a unit running for each. During a change it is on
//! two, so no visitor waits.
use commonty_control_worker::doors::Answer;
use std::collections::BTreeSet;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// The folder of keys beside the journal; the units read it (os/services/control)
pub const KEYS: &str = "sites-doors";

pub fn unit(tunnel: u64) -> String {
    format!("commonty-sites-tunnel@{tunnel}.service")
}

/// The tunnels this box has the key of
pub fn have(keys: &Path) -> Result<BTreeSet<u64>, String> {
    let list = match std::fs::read_dir(keys) {
        Ok(list) => list,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(e) => return Err(format!("the keys here do not read: {e}")),
    };
    let mut out = BTreeSet::new();
    for file in list {
        let file = file.map_err(|e| format!("the keys here do not read: {e}"))?;
        out.extend(file.file_name().to_str().and_then(|n| n.parse::<u64>().ok()));
    }
    Ok(out)
}

/// Does what the controller answered: connects to each tunnel it names, then
/// leaves the others and forgets their keys. `run` is systemctl. One that
/// fails holds up no other, and is said.
pub fn settle(keys: &Path, answer: &Answer, run: &mut dyn FnMut(&str, &str) -> Result<(), String>) -> Vec<String> {
    let mut wrong = Vec::new();
    for (n, key) in &answer.tunnels {
        if let Some(key) = key {
            if let Err(e) = keep(keys, *n, key) {
                wrong.push(format!("the key of tunnel {n} is not kept: {e}"));
            }
        }
    }
    let here = match have(keys) {
        Ok(here) => here,
        Err(e) => {
            wrong.push(e);
            return wrong;
        }
    };
    for n in here.iter().filter(|n| answer.tunnels.contains_key(n)) {
        wrong.extend(run("start", &unit(*n)).err());
    }
    for n in here.into_iter().filter(|n| !answer.tunnels.contains_key(n)) {
        // the key goes only once its unit is stopped, else it is tried again
        match run("stop", &unit(n)).and_then(|()| std::fs::remove_file(keys.join(n.to_string())).map_err(|e| e.to_string())) {
            Ok(()) => {}
            Err(e) => wrong.push(e),
        }
    }
    wrong
}

/// After a start of the box: on the tunnels it was on, before and without
/// any word of the controller
pub fn resume(keys: &Path, run: &mut dyn FnMut(&str, &str) -> Result<(), String>) -> Vec<String> {
    match have(keys) {
        Ok(here) => here.into_iter().filter_map(|n| run("start", &unit(n)).err()).collect(),
        Err(e) => vec![e],
    }
}

fn keep(keys: &Path, n: u64, key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > 4096 || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("it does not read".into());
    }
    std::fs::create_dir_all(keys).map_err(|e| e.to_string())?;
    let new = keys.join(format!("{n}.new"));
    let _ = std::fs::remove_file(&new);
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new).map_err(|e| e.to_string())?;
    out.write_all(key.as_bytes()).and_then(|()| out.sync_all()).map_err(|e| e.to_string())?;
    std::fs::rename(&new, keys.join(n.to_string())).map_err(|e| e.to_string())
}
