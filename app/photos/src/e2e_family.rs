//! A family of two for the tests of shared albums: a users service, two boxes
//! of Ann's and one of Ravi's, their devices, and an album with a photo of hers.
use crate::prelude::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::{Answer, Http, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::*;
use commonty_app_keystore::FileStore;
use commonty_app_org::prelude::*;
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use zeroize::Zeroizing;

// the users service, out of reach while `away`
struct Line { http: Http, away: Arc<AtomicBool> }
impl Transport for Line {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        if self.away.load(SeqCst) { return Err("no connection".into()); }
        self.http.call(method, path, body)
    }
}


pub(crate) struct Family {
    // what runs the boxes and the service
    _rt: Box<dyn std::any::Any>,
    tmp: tempfile::TempDir,
    url: String,
    owner_key: [u8; 32],
    names_key: [u8; 32],
    admin_public: String,
    _svc: Box<dyn std::any::Any>,
    /// Ann's first device reaches nothing while it is set
    pub away: Arc<AtomicBool>,
    pub boxes: Vec<BoxRec>,
    pub recovery: String,
    /// the organisation, the album in it and Ann's photo there
    pub family: String,
    pub album: String,
    pub photo: String,
    /// Ravi's account
    pub ravis: String,
}

// the first boxes of the world are hers
const ANNS: usize = 2;

pub(crate) fn jpeg(n: u8) -> Vec<u8> {
    let mut photo = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut photo).encode_image(&image::RgbImage::from_pixel(64, 48, image::Rgb([n, 99, 3]))).unwrap();
    photo
}

impl Family {
    /// Ann and Ravi in one family, its album with one photo of hers; Ravi has
    /// read it
    pub fn new() -> (Family, Device, Device) {
        crate::register();
        let rt = runtime();
        let tmp = tempfile::tempdir().unwrap();
        let owner_key = [5; 32];
        let (admin, admin_public) = ssh_key(tmp.path());
        let names = SigningKey::from_bytes(&[77; 32]);
        let names_key = Speaker::public(&names);
        let mut service = Service::new(owner_key, vec![admin_public.clone()]);
        service.set_names_key(names);
        let (addr, svc) = serve(service).unwrap();
        let url = format!("http://{addr}");
        let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
        let first = invite_key(&new_secret().unwrap());
        first_invite(&users, &admin, Speaker::public(&first));
        users.hold(&first, "david").unwrap();
        let laptop = SigningKey::from_bytes(&[6; 32]);
        let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
        let none = String::new;
        let mut w = Family { _rt: Box::new(()), tmp, url, owner_key, names_key, admin_public, _svc: Box::new(svc), away: Default::default(), boxes: vec![],
            recovery: none(), family: none(), album: none(), photo: none(), ravis: none() };
        let signed_up = |w: &Family, name: &str| {
            let d = w.device(name);
            let secret = new_secret().unwrap();
            users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
            d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
            let recovery = d.test_sign_up(pin()).unwrap().recovery.unwrap();
            (d, recovery)
        };
        let (ann, recovery) = signed_up(&w, "ann");
        let (ravi, _) = signed_up(&w, "ravi");
        // the third is Ravi's own: a device keeps its keys there before it writes
        w.boxes = (1..=3u8).map(|n| {
            let key = SigningKey::from_bytes(&[20 + n; 32]);
            let public = key.verifying_key().to_bytes();
            let gate = box_gate(public, owner_key, names_key, &w.url);
            let path = serve_box(&rt, &w.tmp.path().join(format!("box{n}")), Kind::Plain, if n < 3 { &ann } else { &ravi }.test_storage_root(), gate, key);
            BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
        }).collect();
        w._rt = Box::new(rt);
        w.recovery = recovery;
        // a box takes nothing signed in the second it started
        std::thread::sleep(std::time::Duration::from_millis(1100));
        w.meet(&ann, ANNS);
        w.meet(&ravi, 3);
        w.photo = ann.photos_add(vec![("lake.jpg".into(), jpeg(9), 1_700_000_000)]).unwrap()[0]["id"].as_str().unwrap().to_string();
        let org = |v: Value| ann.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap();
        w.family = org(json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
        w.album = ann.photos(&json!({ "do": "sharedNew", "org": w.family, "name": "Lake" })).unwrap()["album"].as_str().unwrap().to_string();
        let people = org(json!({ "do": "add", "id": w.family, "username": "ravi", "role": "member", "pin": PIN }));
        w.ravis = people["people"].as_array().unwrap().iter().find(|p| p["username"] == "ravi").unwrap()["key"].as_str().unwrap().to_string();
        // ravi's first look: from it on he can be given the album's keys
        assert!(ravi.photos(&json!({ "do": "sharedSync", "album": w.album })).is_err());
        ann.photos(&json!({ "do": "sharedAdd", "album": w.album, "ids": [w.photo] })).unwrap();
        w.sync(&ravi);
        (w, ann, ravi)
    }

    /// The device that keeps its things under `name`; the same name again is
    /// the same device, started again
    pub fn device(&self, name: &str) -> Device {
        let dir = self.tmp.path().join(name);
        Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Line { http: Http::new(&self.url), away: if name == "ann" { self.away.clone() } else { Default::default() } }),
            owner: Some(self.owner_key), admins: vec![self.admin_public.clone()], boxes: self.boxes.clone(), mail_url: None, mail_keys: vec![],
            names_key: Some(self.names_key), users_url: None, storage_url: None, storage_key: None, transport_relays: Vec::new(), domain: "commonty.org".into(),
        }, None, None)
    }

    // its account's boxes: one it may not ask would never be heard
    fn meet(&self, d: &Device, boxes: usize) {
        d.with_client_mut(|c| {
            for b in &self.boxes[..boxes] { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            d.net.connect(c);
            Ok(())
        }).unwrap();
    }

    /// A second device of Ann's
    pub fn tablet(&self) -> Device {
        let tablet = self.device("tablet");
        tablet.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(self.recovery.clone()), pin: pin() }).unwrap();
        self.meet(&tablet, ANNS);
        tablet
    }

    pub fn sync(&self, d: &Device) -> Value { d.photos(&json!({ "do": "sharedSync", "album": self.album })).unwrap() }

    /// Ann takes Ravi out of the family
    pub fn take_out(&self, ann: &Device) {
        ann.org(&serde_json::from_value::<Org>(json!({ "do": "remove", "id": self.family, "person": self.ravis, "pin": PIN })).unwrap()).unwrap();
    }
}
