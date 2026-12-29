use crate::wire::{hex, unhex32, Key};
use commonty_storage::Error;
use commonty_storage_core::place::Place;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

// What a box needs to know to serve and repair: written by its NixOS module.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoxConfig {
    pub listen: String,
    // the piece store: a directory on the box's encrypted data dataset
    pub data: PathBuf,
    #[serde(default)]
    pub state_dir: Option<PathBuf>,
    #[serde(default)]
    pub retention_socket: Option<PathBuf>,
    #[serde(default)]
    pub retention_custodian_socket: Option<PathBuf>,
    #[serde(default)]
    pub retention_disk: u64,
    #[serde(default = "default_retention_reserve")]
    pub retention_reserve_bytes: u64,
    #[serde(default)]
    pub retention_time_policy: Option<commonty_storage::time_evidence::Policy>,
    // the box's other data disks' piece stores, disk 1 first (disk 0 is
    // data): one a disk, kept in its place in the list when it fails or is
    // gone, so every disk keeps its number (commonty_storage_core::disks)
    #[serde(default)]
    pub disks: Vec<PathBuf>,
    // where each of those disks' health is read, in the same order: its
    // pool's state (disks.rs, healthy); none, a disk that is up while it opens
    #[serde(default)]
    pub disk_states: Vec<PathBuf>,
    // the box's own signing key, made on first start
    pub key_file: PathBuf,
    // Owners this box serves besides the users log's members (hex root
    // keys), or the file they are in, separated by white space: a box's
    // secret, so nothing public says whose files it keeps. A box reading the
    // users log needs none (docs/design/storage.md, Placement); the box
    // itself needs no owner to check what an owner signed.
    #[serde(default)]
    pub owners: Vec<String>,
    #[serde(default)]
    pub owners_file: Option<PathBuf>,
    // the same, as boxes that kept one owner were set up
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub owner_file: Option<PathBuf>,
    // offline and tests only: with a Worker, where it sees the boxes counts
    // (service.rs, Repairer::relocate), never these
    #[serde(default = "unknown")]
    pub region: String,
    #[serde(default = "unknown")]
    pub home: String,
    pub name: String,
    #[serde(default)]
    pub peers: Vec<Peer>,
    // keys allowed to spot-check (the storage Worker's)
    #[serde(default)]
    pub checkers: Vec<String>,
    // the relay this box dials out to, so boxes elsewhere can reach it
    #[serde(default)]
    pub relay: Option<String>,
    // the storage Worker: repair leases and reports
    #[serde(default)]
    pub worker: Option<String>,
    // the Worker's public key: the receipts it signs are what repair trusts
    #[serde(default)]
    pub worker_key: Option<String>,
    #[serde(default = "default_repair_every")]
    pub repair_every: u64,
    // repair's share of the home connection, bytes a second (0: no limit)
    #[serde(default)]
    pub repair_rate: u64,
    // pieces other boxes send before their stripe record, at most this many bytes
    #[serde(default = "default_staged_limit")]
    pub staged_limit: u64,
    // tests only: silence counts this many times faster
    #[serde(default = "one")]
    pub time_scale: u64,
    // tests only: seconds between the retention authority's cleanup rounds
    #[serde(default = "default_retention_poll")]
    pub retention_poll_every: u64,
    // The users service (fleet.json's usersUrl), the fleet's key there
    // (usersOwner) and the admin keys that sign its first invite
    // (adminKeys): the box reads the names log, checked whole, for members
    // an admin removed (removed.rs). Without them it learns of none.
    #[serde(default)]
    pub users: Option<String>,
    #[serde(default)]
    pub users_owner: Option<String>,
    #[serde(default)]
    pub users_names_key: Option<String>,
    #[serde(default)]
    pub admin_keys: Vec<String>,
    // the fleet's public files as the release names them (public_fetch.rs):
    // the signed index's address, how often it is looked at, and the bytes
    // a second a box fetching them may take (0: no limit)
    #[serde(default)]
    pub public_index: Option<String>,
    #[serde(default = "default_public_every")]
    pub public_every: u64,
    #[serde(default = "default_public_rate")]
    pub public_rate: u64,
    // seconds a removed member's pieces stay before they are erased
    #[serde(default = "default_removed_grace")]
    pub removed_grace: u64,
    // the signed-time operators a closed account's erasure goes by
    // (closed.rs); none: the pinned public ones. Tests set stand-ins
    #[serde(default)]
    pub time_policy: Option<commonty_storage::time_evidence::Policy>,
    // seconds between reads of the users log (docs/internal/cloudflare-budget.md):
    // a ban or a new root reaches this box at most this much later
    #[serde(default = "default_users_every")]
    pub users_every: u64,
    // the transport (docs/design/transport.md): off, the box answers on
    // Noise and the relay only
    #[serde(default = "yes")]
    pub transport: bool,
    // relays on our boxes, https URLs, for the transport
    #[serde(default)]
    pub via: Vec<String>,
    // the converter service's socket (os/services/movies): with one, the box
    // converts videos for owners' devices on the transport (convert.rs)
    #[serde(default)]
    pub convert_socket: Option<PathBuf>,
    // The private networks (network.rs): the controller's key that signs
    // placements (fleet.json's controlKey), and the attach socket the
    // compute service asks for a VM's link on, with its group. With the
    // users settings and users_names_key, the box keeps the networks'
    // records and runs their router.
    #[serde(default)]
    pub control_key: Option<String>,
    #[serde(default)]
    pub network_attach: Option<PathBuf>,
    #[serde(default)]
    pub network_attach_group: Option<String>,
    // the compute service's now.sock (commonty-compute-box): with it and
    // the router, the owner's devices hear what their computers on this
    // box are doing (compute_now.rs)
    #[serde(default)]
    pub compute_now: Option<PathBuf>,
    // the compute service's wake.sock and game.sock (commonty-compute-box
    // games.rs): with them and the router, a packet for an asleep game
    // server here wakes it, and the app reaches a server's runner (game.rs)
    #[serde(default)]
    pub compute_wake: Option<PathBuf>,
    #[serde(default)]
    pub compute_game: Option<PathBuf>,
    // the home program's socket and the file the control agent names this
    // box's owner in: with both and the router, the owner's devices reach
    // what they switched on in this box's home (home.rs)
    #[serde(default)]
    pub home_devices: Option<PathBuf>,
    #[serde(default)]
    pub home_owner: Option<PathBuf>,
    // the way-out program's socket: with it and `home_owner`, the owner's
    // devices use this box's internet once they allowed it (way_out.rs)
    #[serde(default)]
    pub way_out: Option<PathBuf>,
    // the box's AI service (os/services/ai): with it, the devices of the
    // box's owner, and no one else's, are answered by its model (ai.rs)
    #[serde(default)]
    pub ai: Option<crate::ai::Paths>,
    // copies across homes (copies.rs): the fleet services this box can run,
    // its room, its front door. None: it places and holds no copies
    #[serde(default)]
    pub copies: Option<crate::copies::CopiesConfig>,
    // this box's own relay: where it listens (behind its tunnel) and the
    // https URL nodes reach it at; none without both
    #[serde(default)]
    pub relay_listen: Option<String>,
    #[serde(default)]
    pub relay_url: Option<String>,
    // each client's most bytes a second through it
    #[serde(default = "default_relay_rate")]
    pub relay_rate: u32,
    // a relay of its own on the internet when it can be reached there
    // (relay_check): its router asked to map the relay's ports, offered once
    // mapped, a relay once a box of another home reaches it
    #[serde(default)]
    pub relay_public: bool,
    // the public IP its owner forwarded the relay's ports at, when the
    // router maps nothing
    #[serde(default)]
    pub relay_address: Option<std::net::IpAddr>,
    // how often the boxes list is read and other homes' relays checked
    #[serde(default = "default_relay_check")]
    pub relay_check_every: u64,
    // tests only: a relay over plain http, a stand-in for Cloudflare's, counts
    // against the box's budget as the real one does (relay_budget.rs)
    #[serde(default)]
    pub relay_counted: bool,
}

fn default_relay_check() -> u64 {
    3600
}

fn default_retention_reserve() -> u64 { 64 * 1024 * 1024 }
fn default_retention_poll() -> u64 { 60 }

fn default_relay_rate() -> u32 {
    8 << 20
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Peer {
    pub key: String,
    // offline and tests only, as BoxConfig's
    #[serde(default = "unknown")]
    pub region: String,
    #[serde(default = "unknown")]
    pub home: String,
    pub name: String,
    // addresses on a shared network, tried before the relay
    #[serde(default)]
    pub addrs: Vec<String>,
}

fn unknown() -> String {
    commonty_storage::locate::UNKNOWN.to_string()
}

fn default_public_every() -> u64 {
    6 * 3600
}

fn default_public_rate() -> u64 {
    10_000_000
}

fn default_repair_every() -> u64 {
    300
}

fn default_staged_limit() -> u64 {
    4 << 30
}

fn one() -> u64 {
    1
}

fn default_users_every() -> u64 {
    crate::removed::LOG_EVERY
}

fn default_removed_grace() -> u64 {
    crate::removed::GRACE
}

impl BoxConfig {
    pub fn state(&self) -> &Path { self.state_dir.as_deref().unwrap_or(&self.data) }
    pub fn store(&self, read_only: bool) -> io::Result<commonty_storage::boxes::DirStore> {
        use commonty_storage::boxes::DirStore;
        if let Some(socket) = &self.retention_socket {
            return Ok(if read_only { DirStore::remote_readonly(self.state(), socket, self.retention_disk) }
                else { DirStore::remote(self.state(), socket, self.retention_disk) });
        }
        if read_only { DirStore::reading(&self.data) } else { DirStore::create(&self.data) }
    }
    pub fn load(path: &Path) -> Result<BoxConfig, Error> {
        let text = fs::read_to_string(path)?;
        serde_json::from_str(&text).map_err(|e| Error::Refused(format!("{}: {e}", path.display())))
    }

    // The owners the box's settings list; none is a mistake only for a box
    // with no users service, which would serve no one
    pub fn owner_keys(&self) -> Result<Vec<Key>, Error> {
        let mut text = self.owners.join(" ");
        text.push(' ');
        text.push_str(&self.owner);
        for file in [&self.owners_file, &self.owner_file].into_iter().flatten() {
            let t = fs::read_to_string(file).map_err(|e| {
                Error::Refused(format!("the owner's keys, {}: {e}", file.display()))
            })?;
            text.push(' ');
            text.push_str(&t);
        }
        let mut keys = text
            .split_whitespace()
            .map(|k| unhex32(k).ok_or_else(|| Error::Refused(format!("not an owner key: {k}"))))
            .collect::<Result<Vec<Key>, Error>>()?;
        keys.sort();
        keys.dedup();
        if keys.is_empty() && self.users.is_none() {
            return Err(Error::Refused(
                "the owner's keys: none given, and no users service to learn the members from".into(),
            ));
        }
        Ok(keys)
    }

    pub fn worker_key(&self) -> Result<Option<Key>, Error> {
        match (&self.worker, &self.worker_key) {
            (_, Some(k)) => unhex32(k)
                .map(Some)
                .ok_or_else(|| Error::Refused("worker_key is not a hex key".into())),
            (Some(_), None) => Err(Error::Refused(
                "a box with a Worker needs worker_key, to trust its receipts".into(),
            )),
            (None, None) => Ok(None),
        }
    }

    // the names log, when the box is told where it is and whose it is
    pub fn time_policy(&self) -> commonty_storage::time_evidence::Policy {
        self.time_policy.clone().unwrap_or_else(commonty_storage::time_evidence::Policy::public_default)
    }

    pub fn users_log(&self) -> Result<Option<crate::removed::UsersLog>, Error> {
        match (&self.users, &self.users_owner) {
            (None, None) => Ok(None),
            (Some(url), Some(owner)) => {
                let owner = unhex32(owner)
                    .ok_or_else(|| Error::Refused("users_owner is not a hex key".into()))?;
                if self.admin_keys.is_empty() {
                    return Err(Error::Refused(
                        "a box reading the users service needs admin_keys, to check its log".into(),
                    ));
                }
                Ok(Some(crate::removed::UsersLog::new(url, owner, self.admin_keys.clone()).every(self.users_every).clock_kept_in(self.state().join("clock-seen"))))
            }
            _ => Err(Error::Refused(
                "users and users_owner come together: the service and the fleet's key there".into(),
            )),
        }
    }

    pub fn shared_gate(&self, me: Key) -> Result<Option<crate::shared::SharedGate>, Error> {
        let Some(names) = &self.users_names_key else { return Ok(None) };
        let names = unhex32(names).ok_or_else(|| Error::Refused("users_names_key is not a hex key".into()))?;
        let owner = self.users_owner.as_deref().and_then(unhex32)
            .ok_or_else(|| Error::Refused("shared content needs users_owner".into()))?;
        let url = self.users.as_deref().ok_or_else(|| Error::Refused("shared content needs users".into()))?;
        Ok(Some(crate::shared::SharedGate::new(me, owner, names,
            std::sync::Arc::new(commonty_accounts::transport::Http::new(url)))))
    }

    /// TVs let in by the owners this box serves (tv.rs).
    pub fn tv_gate(&self) -> Result<Option<crate::tv::TvGate>, Error> {
        let Some(names) = &self.users_names_key else { return Ok(None) };
        let names = unhex32(names).ok_or_else(|| Error::Refused("users_names_key is not a hex key".into()))?;
        let owner = self.users_owner.as_deref().and_then(unhex32)
            .ok_or_else(|| Error::Refused("TVs need users_owner".into()))?;
        let url = self.users.as_deref().ok_or_else(|| Error::Refused("TVs need users".into()))?;
        let users = commonty_accounts::Users::new(Box::new(commonty_accounts::transport::Http::new(url)), owner, self.admin_keys.clone());
        users.set_names_key(Some(names));
        Ok(Some(crate::tv::TvGate::new(std::sync::Arc::new(users))))
    }

    pub fn place(&self, key: &Key) -> Place {
        place_for(key, &self.region, &self.home, &self.name)
    }

    // this box's settings for one of its disks: its own store and records
    pub fn on_disk(&self, disk: u64) -> BoxConfig {
        let mut c = self.clone();
        c.retention_disk = disk;
        if disk > 0 {
            c.state_dir = self.state_dir.as_ref().map(|p| p.join(format!("disk-{disk}")));
            c.data = self.disks[disk as usize - 1].clone();
            c.disks = vec![];
            c.disk_states = vec![];
        }
        c
    }
}

impl Peer {
    pub fn key(&self) -> Result<Key, Error> {
        unhex32(&self.key)
            .ok_or_else(|| Error::Refused(format!("peer {} has no usable key", self.name)))
    }
}

// the same numbers the owner's devices give a box (client.rs, places)
pub fn hash64(s: &str) -> u64 {
    let h = blake3::hash(s.as_bytes());
    let mut b = [0u8; 8];
    b.copy_from_slice(&h.as_bytes()[..8]);
    u64::from_le_bytes(b)
}

// a box on the network is one place, named by its key
pub fn place_id(key: &Key) -> u64 {
    hash64(&format!("commonty box {}", hex(key)))
}

pub fn place_for(key: &Key, region: &str, home: &str, name: &str) -> Place {
    Place {
        id: place_id(key),
        region: hash64(region),
        home: hash64(&format!("{region}\n{home}")),
        box_id: hash64(&format!("{region}\n{home}\n{name}")),
        free: 0,
        up: false,
    }
}

// the key in a file, or a new one written there (readable by the box alone)
pub fn load_or_make_key(path: &Path) -> Result<SigningKey, Error> {
    match fs::read(path) {
        Ok(bytes) => {
            let seed: [u8; 32] = bytes
                .get(..32)
                .and_then(|b| b.try_into().ok())
                .ok_or(Error::Corrupt("key file"))?;
            Ok(SigningKey::from_bytes(&seed))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut seed = [0u8; 32];
            getrandom::getrandom(&mut seed).map_err(|_| Error::Crypto)?;
            let dir = path.parent().unwrap_or(Path::new("."));
            fs::create_dir_all(dir)?;
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .ok_or(Error::Corrupt("key path"))?;
            commonty_storage::boxes::atomic_write(dir, &name, &seed, None)?;
            Ok(SigningKey::from_bytes(&seed))
        }
        Err(e) => Err(e.into()),
    }
}

// the owner's signing key, as the store derives it from the master key
pub fn owner_signer(keys: &commonty_storage::keys::Keys) -> SigningKey {
    SigningKey::from_bytes(&blake3::derive_key(
        "commonty storage 2026-12 stripe signing",
        keys.master(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    // the storage Worker and the VM test (tests/storage) count places the same way
    #[test]
    fn places_are_what_the_worker_computes() {
        let key = SigningKey::from_bytes(&[0x11; 32])
            .verifying_key()
            .to_bytes();
        assert_eq!(place_id(&key), 9275540960465460904);
    }

    #[test]
    fn the_owner_is_read_from_its_file_where_one_is_named() {
        let key = "ab".repeat(32);
        let dir = std::env::temp_dir().join(format!("commonty-owner-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("owner");
        fs::write(&file, format!("{key}\n")).unwrap();
        let text = |extra: &str| {
            format!(
                r#"{{"listen":"x","data":"d","key_file":"k","region":"r","home":"h","name":"n"{extra}}}"#
            )
        };
        let from_file: BoxConfig =
            serde_json::from_str(&text(&format!(r#","owner_file":"{}""#, file.display()))).unwrap();
        assert_eq!(from_file.owner_keys().unwrap(), vec![[0xab; 32]]);
        let inline: BoxConfig =
            serde_json::from_str(&text(&format!(r#","owner":"{key}""#))).unwrap();
        assert_eq!(inline.owner_keys().unwrap(), vec![[0xab; 32]]);
        // several owners, one per line, beside one in the settings
        let two = dir.join("owners");
        fs::write(&two, format!("{key}\n{}\n", "cd".repeat(32))).unwrap();
        let many: BoxConfig = serde_json::from_str(&text(&format!(
            r#","owners_file":"{}","owners":["{}"]"#,
            two.display(),
            "01".repeat(32)
        )))
        .unwrap();
        assert_eq!(
            many.owner_keys().unwrap(),
            vec![[0x01; 32], [0xab; 32], [0xcd; 32]]
        );
        let missing: BoxConfig =
            serde_json::from_str(&text(r#","owners_file":"/nonexistent/owner""#)).unwrap();
        assert!(missing.owner_keys().is_err());
        let none: BoxConfig = serde_json::from_str(&text("")).unwrap();
        assert!(none.owner_keys().is_err());
        // a box reading the users log needs no list, and reads one it is given
        let members: BoxConfig = serde_json::from_str(&text(&format!(
            r#","users":"http://u","users_owner":"{}""#,
            "05".repeat(32)
        )))
        .unwrap();
        assert_eq!(members.owner_keys().unwrap(), Vec::<Key>::new());
        let both: BoxConfig = serde_json::from_str(&text(&format!(
            r#","users":"http://u","users_owner":"{}","owners_file":"{}""#,
            "05".repeat(32),
            file.display()
        )))
        .unwrap();
        assert_eq!(both.owner_keys().unwrap(), vec![[0xab; 32]]);
    }

    #[test]
    fn the_owner_signer_is_the_stores_own_key() {
        let keys = commonty_storage::keys::Keys::generate().unwrap();
        assert_eq!(owner_signer(&keys).verifying_key().to_bytes(), keys.owner());
    }
}
