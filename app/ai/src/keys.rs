//! Provider keys, never kept readable (docs/design/ai.md, Providers). What
//! `ai/keys` holds is sealed under a key made from two things: the account's
//! own secret, which is in no file, and a salt of the key's own, in
//! `ai/salts/<id>`. Removing a key takes its salt from storage with every
//! version of it: the sealed key in older versions of `ai/keys` opens with
//! nothing from then on.
use crate::{names, purge, AiDevice, APP};
use commonty_ai::provider::Key;
use commonty_app_device::device::Device;
use commonty_storage::crypto;
use zeroize::Zeroizing;

pub const SALTS: &str = "ai/salts/";
const CONTEXT: &str = "commonty ai provider keys v1";

pub(crate) type Sealing = Zeroizing<[u8; 32]>;

fn sealing(d: &Device, salt: &[u8]) -> Result<Sealing, String> {
    d.with_client(|c| {
        let gen0 = c.ring().gen(0).map_err(|e| e.to_string())?;
        let both = Zeroizing::new([gen0.data.as_slice(), salt].concat());
        Ok(Zeroizing::new(blake3::derive_key(CONTEXT, &both)))
    })
}

/// Where it may be sent is sealed with it: another address in the file opens nothing
fn about(k: &Key) -> Vec<u8> {
    serde_json::json!([k.id, k.provider, k.base]).to_string().into_bytes()
}

/// `k` as it is kept, its salt saved first
pub fn seal(d: &Device, k: &Key) -> Result<Key, String> {
    let salt: [u8; 32] = commonty_storage::crypto::random_bytes().map_err(|e| e.to_string())?;
    d.ai_write(&format!("{SALTS}{}", k.id), &salt)?;
    seal_with(&sealing(d, &salt)?, k)
}

/// What `k`, kept already, was sealed with: another secret of it is sealed the same
pub(crate) fn sealing_of(d: &Device, k: &Key) -> Result<Sealing, String> {
    let salt = d.saves(APP).read(&format!("{SALTS}{}", k.id))?.ok_or("its salt is not on this device")?.bytes;
    sealing(d, &salt)
}

pub(crate) fn seal_with(sealing: &Sealing, k: &Key) -> Result<Key, String> {
    let sealed = crypto::seal(&**sealing, &about(k), k.secret.as_bytes()).map_err(|e| e.to_string())?;
    Ok(Key { secret: hex::encode(sealed), ..k.clone() })
}

/// A kept key, to use. None: removed, or its salt is not on this device yet
pub fn open(d: &Device, k: &Key) -> Option<Key> {
    let salt = d.saves(APP).read(&format!("{SALTS}{}", k.id)).ok()??.bytes;
    let plain = Zeroizing::new(crypto::open(&*sealing(d, &salt).ok()?, &about(k), &hex::decode(&k.secret).ok()?).ok()?);
    Some(Key { secret: std::str::from_utf8(&plain).ok()?.into(), ..k.clone() })
}

/// The salts of the keys removed, here or on another device, taken from
/// storage with their history
pub fn clear(d: &Device) -> Result<(), String> {
    let removed: Vec<String> = d.ai_load_keys().for_view(vec![]).into_iter().filter(|k| k.removed.is_some()).map(|k| format!("{SALTS}{}", k.id)).collect();
    if removed.is_empty() {
        return Ok(());
    }
    let there: Vec<String> = names(d, SALTS)?.into_iter().filter(|n| removed.contains(n)).collect();
    if there.is_empty() { Ok(()) } else { purge(d, &there) }
}
