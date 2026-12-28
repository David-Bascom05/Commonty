//! The device's side: a box as a [`Host`], reached as the member's space
//! there. Every write is one the box's store checks as the member's.

use crate::{deployment, live, named, part, placed, service, PART, SITES};
use commonty_site_names::{Signed as Named, Word};
use commonty_sites::host::{Host, Told};
use commonty_sites::record::{Live, Signed};
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::Signers;
use commonty_storage_net::copies::{Ask, Placement};
use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

pub struct OnBox(pub Arc<dyn PieceStore>);

fn said(e: std::io::Error) -> String {
    e.to_string()
}

/// What a site asks of a box: it is served by a program all sites there
/// share, so little.
fn ask(label: &str, mine_only: bool) -> Ask {
    Ask { service: service(label), want: 2, cpu_millis: 50, memory: 32 << 20, mine_only }
}

/// The site's newest placement as `boxes` keep it, if the member's.
fn placement<'a>(boxes: impl IntoIterator<Item = &'a OnBox>, label: &str, signers: &Signers) -> Option<Placement> {
    let found = boxes.into_iter().filter_map(|b| {
        let last = b.under(label, "placed").ok()?.pop_last()?;
        let p = Placement::from_json(&serde_json::from_slice(&b.0.get(&format!("{SITES}{label}/placed/{last}")).ok()?).ok()?)?;
        (p.sig_ok() && signers.accepts(&p.signer) && p.owner == signers.owner && p.service == service(label)).then_some(p)
    });
    found.max_by_key(|p| p.gen)
}

/// Whether a placement still does: as many boxes as asked, all there and none
/// of them taken out.
fn stands(p: &Placement, ask: &Ask, out: &BTreeSet<[u8; 32]>, there: impl Fn(&[u8; 32]) -> bool) -> bool {
    p.ask() == *ask && p.boxes.len() >= ask.want && p.boxes.iter().all(|b| there(b) && !out.contains(b))
}

/// What a member's device does for a site, by box key: how it is reached,
/// how it places a service and how it gives a box the site's files.
pub struct Ways<'a> {
    pub there: &'a dyn Fn(&[u8; 32]) -> bool,
    /// The boxes chosen, none that was taken out, and how many homes they are
    /// in.
    #[allow(clippy::type_complexity)]
    pub place: &'a mut dyn FnMut(&Ask, u64, &[[u8; 32]]) -> Result<(Placement, usize), String>,
    pub tell: &'a mut dyn FnMut(&OnBox) -> Result<(), String>,
}

/// Brings `boxes` up to a site: placed anew only when its placement no longer
/// does, its files given, every box told who holds it. What came of it, for a
/// person.
pub fn bring_up(label: &str, mine_only: bool, out: &BTreeSet<[u8; 32]>, signers: &Signers, now: u64, boxes: &HashMap<[u8; 32], OnBox>, ways: Ways) -> Result<String, String> {
    let wanted = ask(label, mine_only);
    let (placed, homes) = match placement(boxes.values(), label, signers) {
        Some(p) if stands(&p, &wanted, out, ways.there) => (p, None),
        was => {
            let held = was.as_ref().map(|p| p.boxes.clone()).unwrap_or_default();
            // later than any before, whatever this device's clock says
            let gen = now.max(was.map_or(0, |p| p.gen + 1));
            let (p, homes) = (ways.place)(&wanted, gen, &held)?;
            (p, Some(homes))
        }
    };
    // its files first, then every box told where they are: a visitor is never
    // sent to a box that has nothing yet
    let mut given = 0;
    let mut why = String::from("none of the boxes that hold it answers");
    for b in placed.boxes.iter().filter_map(|k| boxes.get(k)) {
        match (ways.tell)(b) {
            Ok(()) => given += 1,
            Err(e) => why = e,
        }
    }
    if given == 0 {
        return Err(why);
    }
    for b in boxes.values() {
        // a box away reads it from the next device that looks
        if let Err(e) = b.place(label, &placed) {
            eprintln!("{label}: a box not told where it is: {e}");
        }
    }
    Ok(match homes {
        Some(1) => format!("on {given} boxes, all in one home: when that home is offline, so is the site"),
        _ => format!("on {given} boxes"),
    })
}

/// Takes a site off every box; one away is told by the next device that looks.
pub fn take_down<'a>(label: &str, boxes: impl IntoIterator<Item = &'a OnBox>) {
    for b in boxes {
        if let Err(e) = b.remove(label) {
            eprintln!("{label}: not off a box yet: {e}");
        }
    }
}

impl OnBox {
    fn under(&self, label: &str, dir: &str) -> Result<BTreeSet<String>, String> {
        let at = format!("{SITES}{label}/{dir}/");
        let all = self.0.list(&at).map_err(said)?;
        Ok(all.into_iter().filter_map(|n| n.strip_prefix(&at).map(String::from)).collect())
    }

    /// Which boxes hold the site: said to every box, for any may be asked.
    pub fn place(&self, label: &str, p: &Placement) -> Result<(), String> {
        let name = placed(label, p.gen);
        self.0.put(&name, p.to_json().to_string().as_bytes()).map_err(said)?;
        self.drop_older(label, "placed", &name)
    }

    /// The domains that show the site from now on, by the controller's words
    /// on them; one not among them shows it no more.
    pub fn name(&self, label: &str, words: &[Named]) -> Result<(), String> {
        let mut keep = BTreeSet::new();
        for w in words {
            let word: Word = serde_json::from_str(&w.word).map_err(|e| e.to_string())?;
            keep.insert(named(label, &word));
        }
        let had = self.under(label, "names")?;
        for (w, name) in words.iter().filter_map(|w| Some((w, named(label, &serde_json::from_str(&w.word).ok()?)))) {
            if !had.iter().any(|n| name.ends_with(&format!("/names/{n}"))) {
                self.0.put(&name, &serde_json::to_vec(w).map_err(|e| e.to_string())?).map_err(said)?;
            }
        }
        for n in had.iter().map(|n| format!("{SITES}{label}/names/{n}")).filter(|n| !keep.contains(n)) {
            self.0.delete(&n).map_err(said)?;
        }
        Ok(())
    }

    /// Takes the site off this box.
    pub fn remove(&self, label: &str) -> Result<(), String> {
        for name in self.0.list(&format!("{SITES}{label}/")).map_err(said)? {
            self.0.delete(&name).map_err(said)?;
        }
        Ok(())
    }

    fn drop_older(&self, label: &str, dir: &str, new: &str) -> Result<(), String> {
        for n in self.under(label, dir)? {
            let name = format!("{SITES}{label}/{dir}/{n}");
            if name.as_str() < new {
                self.0.delete(&name).map_err(said)?;
            }
        }
        Ok(())
    }
}

impl Host for OnBox {
    fn give(&self, site: &str, d: &Signed, bundle: &Path) -> Result<(), String> {
        let id = d.id();
        let mut file = std::fs::File::open(bundle).map_err(said)?;
        for n in 0.. {
            let mut bytes = Vec::new();
            (&mut file).take(PART).read_to_end(&mut bytes).map_err(said)?;
            if bytes.is_empty() {
                break;
            }
            self.0.put(&part(site, &id, n), &bytes).map_err(said)?;
        }
        // last: a deployment that is there has all its bytes there
        self.0.put(&deployment(site, &id), &d.to_file()).map_err(said)
    }

    fn show(&self, site: &str, signed: &Signed) -> Result<Told, String> {
        let l: Live = serde_json::from_slice(&signed.bytes).map_err(|e| e.to_string())?;
        let new = live(site, l.number, &signed.id());
        if self.under(site, "live")?.iter().any(|n| format!("{SITES}{site}/live/{n}") > new) {
            return Ok(Told::No);
        }
        let there = self.under(site, "d")?;
        if let Some(d) = l.recent.iter().chain(l.previews.values()).find(|d| !there.contains(*d)) {
            return Ok(Told::Missing(d.clone()));
        }
        self.0.put(&new, &signed.to_file()).map_err(said)?;
        self.drop_older(site, "live", &new)?;
        for d in there.iter().filter(|d| !l.names(d)) {
            self.0.delete(&deployment(site, d)).map_err(said)?;
        }
        for p in self.under(site, "b")? {
            if p.split_once('/').is_some_and(|(d, _)| !l.names(d)) {
                self.0.delete(&format!("{SITES}{site}/b/{p}")).map_err(said)?;
            }
        }
        Ok(Told::Yes)
    }
}
