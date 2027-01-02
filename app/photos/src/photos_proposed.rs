//! Similar photos for programs (docs/design/photos-similar.md, For programs):
//! what belongs together and why, what is known of photos beside each other,
//! and a proposal of which to keep. A proposal moves nothing: it waits in
//! Clean up for the person, who alone approves it.
use crate::photos::with_looks;
use crate::photos_agent::{id_of, reach, reached, view, write_ok};
use crate::photos_clean::Offer;
use commonty_agent::proto::{Grant, Request};
use commonty_agent::server::Reply;
use commonty_app_device::device::Device;
use commonty_photos_core::clean::Kind;
use commonty_photos_store::Photos;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

type Id = [u8; 32];

// Kept sealed on this device; `waiting` and `wait` alone know where
const PROPOSED: &str = "clean-proposed";
const MOST: usize = 1000;
#[derive(Serialize, Deserialize)]
struct Proposal { keep: Vec<String>, go: Vec<String> }

fn read(lib: &Photos) -> Vec<Proposal> { lib.locals().get(PROPOSED).ok().flatten().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }

/// The proposals of which every photo is still there to choose from:
/// those to keep, those to go.
pub(crate) fn waiting(lib: &Photos) -> Vec<(Vec<Id>, Vec<Id>)> {
    let ids = |l: &[String]| l.iter().map(|i| id_of(i).ok().filter(|i| lib.get(i, false).is_some_and(|i| i.trashed.is_none()))).collect::<Option<Vec<Id>>>();
    read(lib).into_iter().filter_map(|p| Some((ids(&p.keep)?, ids(&p.go)?))).collect()
}

// One more, in the place of every earlier one with a photo of it: of two that
// share photos an approval of both could take all of them
fn wait(lib: &Photos, keep: Vec<String>, go: Vec<String>) -> Result<(), String> {
    let there = |i: &String| id_of(i).is_ok_and(|i| lib.library().get(&i).is_some());
    let mut all = read(lib);
    all.retain(|p| p.keep.iter().chain(&p.go).all(there) && !p.keep.iter().chain(&p.go).any(|i| keep.contains(i) || go.contains(i)));
    if all.len() >= MOST { return Err(format!("{MOST} groups wait for the person already, in Photos, Clean up")); }
    all.push(Proposal { keep, go });
    lib.locals().put(PROPOSED, &serde_json::to_vec(&all).map_err(|e| e.to_string())?)
}

fn why(kind: Kind) -> &'static str {
    match kind {
        Kind::Copies => "the same picture more than once",
        Kind::Series => "taken within seconds of each other, and alike",
        Kind::Edited => "an edited copy and its original",
        Kind::Blurred => "blurred",
        Kind::Clutter => "screenshots",
        Kind::Videos => "videos of 200 MB or more",
    }
}

/// A program's request, within its grant: photos it does not reach are in
/// nothing it is told.
pub(crate) fn agent(device: &Device, req: Request, grant: &Grant) -> Result<Reply, String> {
    with_looks(device, |p, looks| match req {
        Request::PhotosSimilar { kind, limit, skip } => {
            let lib = p.read();
            let (offer, reach) = (Offer::now(device, &lib, looks), reach(&lib, grant));
            let may = |i: &Id| reach.as_ref().is_none_or(|r| r.contains(i));
            let kinds = Kind::ALL.iter().filter(|k| kind.as_deref().is_none_or(|one| one == k.1));
            let all: Vec<Value> = kinds.flat_map(|(kind, key)| offer.sets(*kind).into_iter().filter_map(|s| {
                let hex = |l: &[Id]| l.iter().filter(|i| may(i)).map(hex::encode).collect::<Vec<_>>();
                let photos = hex(&s.ids);
                if photos.len() < if kind.together() { 2 } else { 1 } { return None; }
                Some(json!({ "kind": key, "why": why(*kind), "sure": s.sure, "photos": photos, "best": s.best.filter(may).map(hex::encode), "go": hex(&s.go) }))
            }).collect::<Vec<_>>()).collect();
            let (skip, limit) = (skip.unwrap_or(0) as usize, limit.unwrap_or(100) as usize);
            Ok(Reply::Json(json!({ "more": all.len() > skip.saturating_add(limit), "groups": all.into_iter().skip(skip).take(limit).collect::<Vec<_>>(), "left": looks.found_left(&lib) })))
        }
        Request::PhotosCompare { ids } => {
            let keys = ids.iter().map(|i| id_of(i)).collect::<Result<Vec<_>, _>>()?;
            let (items, albums) = {
                let lib = p.read();
                (keys.iter().map(|k| reached(&lib, grant, k).ok_or("no such photo")).collect::<Result<Vec<_>, _>>()?, lib.albums_shown(false))
            };
            let measured = crate::photos_compare::measure(device, p, &keys)?;
            let sharp: HashMap<&str, &Value> = measured.as_array().into_iter().flatten().filter_map(|m| Some((m["id"].as_str()?, &m["sharp"]))).collect();
            Ok(Reply::Json(json!({ "photos": items.iter().map(|i| { let mut v = view(i, &albums); v["sharp"] = sharp.get(hex::encode(i.id).as_str()).copied().cloned().unwrap_or_default(); v }).collect::<Vec<_>>() })))
        }
        Request::PhotosPropose { keep, go } => {
            write_ok(grant)?;
            // one at a time: each is added to what waits
            let lib = p.write();
            for i in keep.iter().chain(&go) { if reached(&lib, grant, &id_of(i)?).is_none() { return Err("no such photo".into()); } }
            let n = go.len();
            wait(&lib, keep, go)?;
            Ok(Reply::Json(json!({ "proposed": n })))
        }
        _ => Err("not a Photos request".into()),
    })
}

#[cfg(all(test, unix, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::photos::{library_of, PhotosExt};
    use crate::photos_agent::PhotosAgentExt;

    struct Here { d: Device, ids: Vec<String>, _tmp: tempfile::TempDir }
    fn here(n: usize) -> Here {
        let tmp = tempfile::tempdir().unwrap();
        let (d, ids) = crate::photos_undo::tests::device(tmp.path(), n as _);
        crate::photos_albums::PhotosAlbumsExt::shared_cache_put(&d, "albums", &json!([])).unwrap();
        Here { ids: ids.iter().map(|i| i.as_str().unwrap().into()).collect(), d, _tmp: tmp }
    }
    impl Here {
        fn by(&self, who: &str, grant: &Grant, req: Request) -> Result<Value, String> { match self.d.photos_agent(req, who, grant, None, &mut |_| panic!("nothing of this is risky")) { Ok(Reply::Json(v)) => Ok(v), Ok(_) => panic!(), Err(e) => Err(e) } }
        fn propose(&self, keep: &[usize], go: &[usize]) -> Result<Value, String> { let of = |l: &[usize]| l.iter().map(|n| self.ids[*n].clone()).collect(); self.by("sorter", &Grant::all(), Request::PhotosPropose { keep: of(keep), go: of(go) }) }
        fn page(&self) -> Vec<Value> { self.d.photos(&json!({ "do": "cleanSets", "kind": "proposed" })).unwrap()["sets"].as_array().unwrap().clone() }
        fn trash(&self) -> usize { library_of(&self.d).unwrap().read().library().items.values().filter(|i| i.trashed.is_some()).count() }
    }

    #[test]
    fn a_proposal_moves_nothing_waits_for_the_person_and_marks_no_favourite() {
        let h = here(4);
        h.d.photos(&json!({ "do": "favourite", "id": h.ids[2], "on": true })).unwrap();
        assert_eq!(h.propose(&[0], &[1, 2]).unwrap()["proposed"], 2);
        assert_eq!(h.trash(), 0);
        let one = &h.page()[0];
        assert_eq!((&one["ids"], &one["go"], &one["best"], &one["sure"]), (&json!(h.ids[..3]), &json!([h.ids[1]]), &json!(h.ids[0]), &json!(false)));
        // another program's word on the same photos takes its place: approved
        // both, they would take all of them. One of other photos is beside it
        h.by("other", &Grant::all(), Request::PhotosPropose { keep: h.ids[1..2].to_vec(), go: h.ids[..1].to_vec() }).unwrap();
        assert_eq!((h.page().len(), &h.page()[0]["go"]), (1, &json!([h.ids[0]])));
        h.propose(&[2], &[3]).unwrap();
        assert_eq!(h.page().len(), 2);
        // one gone meanwhile, and the group is no longer what was proposed
        h.d.photos(&json!({ "do": "hide", "id": h.ids[3], "on": true })).unwrap();
        assert_eq!(h.page().len(), 1);
        assert!(h.propose(&[2], &[3]).is_err(), "a hidden one is no photo to a program");
        assert!(h.by("sorter", &Grant::read_only(), Request::PhotosPropose { keep: h.ids[..1].to_vec(), go: h.ids[1..2].to_vec() }).is_err());
        // the person kept both: not shown again, whoever proposes it
        h.d.photos(&json!({ "do": "cleanSeen", "groups": [h.ids[..2]] })).unwrap();
        h.propose(&[0], &[1]).unwrap();
        assert!(h.page().is_empty() && h.trash() == 0);
    }

    #[test]
    fn a_program_is_told_of_the_groups_it_reaches_and_what_is_known_of_each_photo() {
        let h = here(3);
        let p = library_of(&h.d).unwrap();
        let one = p.read().library().items[&h.ids[0]].content.clone();
        for i in &h.ids[1..] { let (one, k) = (one.clone(), i.clone()); p.write().change(&crate::photos::Store(&h.d), &id_of(i).unwrap(), 1_800_000_000, |l| { l.items.get_mut(&k).unwrap().content = one; Ok(()) }).unwrap(); }
        let ask = |grant: &Grant| h.by("sorter", grant, Request::PhotosSimilar { kind: Some("copies".into()), limit: None, skip: None }).unwrap()["groups"].clone();
        let g = ask(&Grant::all());
        assert_eq!((g.as_array().unwrap().len(), &g[0]["kind"], &g[0]["why"], g[0]["photos"].as_array().unwrap().len(), g[0]["go"].as_array().unwrap().len()), (1, &json!("copies"), &json!("the same picture more than once"), 3, 2));
        assert_eq!(h.by("sorter", &Grant::all(), Request::PhotosSimilar { kind: Some("copies".into()), limit: None, skip: Some(1) }).unwrap()["groups"], json!([]));
        // an album of two of them, and one of one
        let (two, alone) = ("a".repeat(32), "b".repeat(32));
        for (a, ids) in [(&two, &h.ids[..2]), (&alone, &h.ids[2..])] {
            h.d.photos(&json!({ "do": "albumNew", "album": a, "name": "A" })).unwrap();
            h.d.photos(&json!({ "do": "albumAdd", "album": a, "ids": ids })).unwrap();
        }
        let given = |a: &String| Grant { albums: Some(vec![a.clone()]), ..Grant::read_only() };
        let g = ask(&given(&two));
        assert!(g[0]["photos"].as_array().unwrap().len() == 2 && !g.to_string().contains(&h.ids[2]), "{g}");
        assert_eq!(ask(&given(&alone)), json!([]));
        let compare = |grant: &Grant, ids: &[String]| h.by("sorter", grant, Request::PhotosCompare { ids: ids.to_vec() });
        let c = compare(&given(&two), &h.ids[..2]).unwrap();
        assert!(c["photos"].as_array().unwrap().iter().all(|p| p["sharp"].is_number() && p["width"].is_number()), "{c}");
        assert!(compare(&given(&two), &h.ids).is_err());
        h.d.photos(&json!({ "do": "hide", "id": h.ids[2], "on": true })).unwrap();
        assert!(compare(&Grant::all(), &h.ids).is_err() && !ask(&Grant::all()).to_string().contains(&h.ids[2]));
    }
}
