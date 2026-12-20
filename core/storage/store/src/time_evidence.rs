//! Independent signed-time evidence, using RFC 10049 version 1 (and the
//! pinned draft 19 operator): what a box goes by when time must not be its
//! own clock's word (docs/design/storage.md, Verifiable retention time; a
//! closed account's erasure, docs/design/accounts.md). No local clock is
//! consulted for expiry. Each retirement freezes its trust policy; changing
//! configured authorities cannot shorten old obligations.
use crate::boxes::atomic_write;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::path::Path;
use std::time::Duration;

const MAX_PACKET: usize = 65_536;
const MAGIC: &[u8] = b"ROUGHTIM";
const DELEGATION: &[u8] = b"Roughtime v1 delegation signature\0";
const RESPONSE: &[u8] = b"Roughtime v1 response signature\0";

fn bad(message: &str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, message) }
fn hash(bytes: &[u8]) -> [u8; 32] { Sha512::digest(bytes)[..32].try_into().unwrap() }
fn u32_at(bytes: &[u8]) -> io::Result<u32> {
    Ok(u32::from_le_bytes(bytes.try_into().map_err(|_| bad("expected uint32"))?))
}
fn u64_at(bytes: &[u8]) -> io::Result<u64> {
    Ok(u64::from_le_bytes(bytes.try_into().map_err(|_| bad("expected uint64"))?))
}
fn tag(name: &[u8; 4]) -> u32 { u32::from_le_bytes(*name) }
fn encode(fields: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    let fields: BTreeMap<_, _> = fields.into_iter().map(|(k,v)| (tag(&k),v)).collect();
    let mut out = (fields.len() as u32).to_le_bytes().to_vec();
    let mut offset = 0u32;
    for (i, value) in fields.values().enumerate() {
        if i > 0 { out.extend(offset.to_le_bytes()); }
        offset += value.len() as u32;
    }
    for key in fields.keys() { out.extend(key.to_le_bytes()); }
    for value in fields.values() { out.extend(value); }
    out
}
fn decode(bytes: &[u8]) -> io::Result<BTreeMap<u32, &[u8]>> {
    if bytes.len() < 4 || bytes.len() > MAX_PACKET || bytes.len() % 4 != 0 { return Err(bad("invalid message length")); }
    let count = u32_at(&bytes[..4])? as usize;
    if count == 0 || count > 64 || count * 8 > bytes.len() { return Err(bad("invalid tag count")); }
    let data = &bytes[count*8..];
    let mut out = BTreeMap::new();
    let mut start = 0;
    let mut previous = None;
    for i in 0..count {
        let end = if i+1 == count { data.len() } else { u32_at(&bytes[4+i*4..8+i*4])? as usize };
        let key = u32_at(&bytes[count*4+i*4..count*4+i*4+4])?;
        if end < start || end > data.len() || end % 4 != 0 || previous.is_some_and(|p| key <= p) {
            return Err(bad("invalid offsets or tag ordering"));
        }
        out.insert(key, &data[start..end]);
        start = end;
        previous = Some(key);
    }
    Ok(out)
}
fn field<'a>(fields: &BTreeMap<u32, &'a [u8]>, key: &[u8;4]) -> io::Result<&'a [u8]> {
    fields.get(&tag(key)).copied().ok_or_else(|| bad("missing required Roughtime tag"))
}
fn frame(body: Vec<u8>) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}
fn unframe(packet: &[u8]) -> io::Result<&[u8]> {
    if packet.len() < 12 || packet.len() > MAX_PACKET || &packet[..8] != MAGIC
        || u32_at(&packet[8..12])? as usize != packet.len()-12 {
        return Err(bad("invalid Roughtime packet"));
    }
    Ok(&packet[12..])
}
fn signature(key: &[u8], context: &[u8], value: &[u8], sig: &[u8]) -> io::Result<()> {
    let key: [u8;32] = key.try_into().map_err(|_| bad("invalid time public key"))?;
    let key = VerifyingKey::from_bytes(&key).map_err(|_| bad("invalid time public key"))?;
    let mut message = context.to_vec(); message.extend(value);
    key.verify_strict(&message, &Signature::from_slice(sig).map_err(|_| bad("invalid time signature"))?)
        .map_err(|_| bad("time signature verification failed"))
}

/// Exact pinned wire protocol; never negotiated or downgraded by a server.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Protocol { #[default] Rfc10049, Draft19 }
impl Protocol {
    fn version(self) -> u32 { match self { Self::Rfc10049 => 1, Self::Draft19 => 0x8000000c } }
    fn delegation(self) -> &'static [u8] { match self { Self::Rfc10049 => DELEGATION, Self::Draft19 => b"RoughTime v1 delegation signature\0" } }
    fn response(self) -> &'static [u8] { match self { Self::Rfc10049 => RESPONSE, Self::Draft19 => b"RoughTime v1 response signature\0" } }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Authority {
    #[serde(default)]
    pub protocol: Protocol,
    pub operator: String,
    pub public_key: [u8;32],
    pub address: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub authorities: Vec<Authority>,
    pub quorum: usize,
    pub max_faulty: usize,
    pub max_radius_seconds: u32,
}
impl Policy {
    /// Pinned independent operators. Sources and update rules are documented
    /// in docs/design/storage-retention-protocol.md; no runtime key discovery.
    pub fn public_default() -> Self {
        use base64::Engine;
        let entries = [
            ("Tanner Ryan", "time.txryan.com:5319", "iBVjxg/1j7y1+kQUTBYdTabxCppesU/07D4PMDJk2WA="),
            ("SIDN Labs", "rough.time.nl:5319", "v2CievhgKsxzlWPwIkYFUXeA51Akhkv5uhJCj1/kbiY="),
            ("STUPI AB", "roughtime.se:2002", "S3AzfZJ5CjSdkJ21ZJGbxqdYP/SoE8fXKY0+aicsehI="),
        ];
        Self { authorities: entries.into_iter().map(|(operator,address,key)| Authority {
            protocol: if operator == "STUPI AB" { Protocol::Draft19 } else { Protocol::Rfc10049 },
            operator:operator.into(), address:address.into(),
            public_key:base64::engine::general_purpose::STANDARD.decode(key).unwrap().try_into().unwrap(),
        }).collect(), quorum:3, max_faulty:1, max_radius_seconds:300 }
    }
    pub fn validate(&self) -> io::Result<()> {
        if self.authorities.len() > 32 || self.max_faulty == 0 || self.max_faulty > 10
            || self.quorum < self.max_faulty*2+1 || self.quorum > self.authorities.len()
            || self.max_radius_seconds == 0 || self.max_radius_seconds > 3600 {
            return Err(bad("invalid independent time quorum policy"));
        }
        let mut operators = BTreeSet::new(); let mut keys = BTreeSet::new();
        for a in &self.authorities {
            if a.operator.is_empty() || !operators.insert(&a.operator) || !keys.insert(a.public_key)
                || a.address.is_empty() || VerifyingKey::from_bytes(&a.public_key).is_err() {
                return Err(bad("time authorities must have distinct pinned keys and operators"));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Bounds { pub lower: u64, pub upper: u64 }

pub fn request(authority: &Authority, nonce: &[u8;32]) -> Vec<u8> {
    let mut server = vec![0xff]; server.extend(authority.public_key);
    let fields = vec![(*b"VER\0", authority.protocol.version().to_le_bytes().to_vec()), (*b"TYPE", 0u32.to_le_bytes().to_vec()),
        (*b"NONC", nonce.to_vec()), (*b"SRV\0", hash(&server).to_vec()), (*b"ZZZZ", vec![0; 952])];
    frame(encode(fields))
}

/// Full RFC 10049 signature/delegation/Merkle validation. Timestamps use Unix
/// seconds. The exact request packet is part of the authenticated Merkle leaf.
pub fn verify_reply(authority: &Authority, request: &[u8], response: &[u8], max_radius: u32) -> io::Result<Bounds> {
    let req = decode(unframe(request)?)?;
    if u32_at(field(&req,b"VER\0")?)? != authority.protocol.version() || u32_at(field(&req,b"TYPE")?)? != 0
        || field(&req,b"NONC")?.len() != 32 { return Err(bad("unsupported time request")); }
    let response = decode(unframe(response)?)?;
    if u32_at(field(&response,b"TYPE")?)? != 1 || field(&response,b"NONC")? != field(&req,b"NONC")? {
        return Err(bad("time nonce or response type mismatch"));
    }
    let cert = decode(field(&response,b"CERT")?)?;
    let delegation = field(&cert,b"DELE")?;
    signature(&authority.public_key, authority.protocol.delegation(), delegation, field(&cert,b"SIG\0")?)?;
    let delegation = decode(delegation)?;
    let signed = field(&response,b"SREP")?;
    signature(field(&delegation,b"PUBK")?, authority.protocol.response(), signed, field(&response,b"SIG\0")?)?;
    let signed = decode(signed)?;
    if u32_at(field(&signed,b"VER\0")?)? != authority.protocol.version() { return Err(bad("unsupported signed time version")); }
    let versions = field(&signed,b"VERS")?;
    if versions.is_empty() || versions.len() > 128 || versions.len()%4 != 0 { return Err(bad("invalid advertised versions")); }
    let versions: Vec<u32> = versions.chunks_exact(4).map(u32_at).collect::<io::Result<_>>()?;
    if !versions.contains(&authority.protocol.version()) || versions.windows(2).any(|v| v[0] >= v[1]) { return Err(bad("invalid advertised versions")); }
    let midpoint = u64_at(field(&signed,b"MIDP")?)?;
    let radius = u32_at(field(&signed,b"RADI")?)?;
    if midpoint < u64_at(field(&delegation,b"MINT")?)? || midpoint > u64_at(field(&delegation,b"MAXT")?)?
        || radius == 0 || radius > max_radius { return Err(bad("time certificate or radius out of bounds")); }
    let path = field(&response,b"PATH")?;
    if path.len()%32 != 0 || path.len() > 1024 { return Err(bad("invalid Merkle path")); }
    let mut index = u32_at(field(&response,b"INDX")?)?;
    let mut leaf = vec![0]; leaf.extend(request); let mut root = hash(&leaf);
    for sibling in path.chunks_exact(32) {
        let mut node = vec![1];
        if index & 1 == 0 { node.extend(root); node.extend(sibling); }
        else { node.extend(sibling); node.extend(root); }
        root = hash(&node); index >>= 1;
    }
    if index != 0 || field(&signed,b"ROOT")? != root { return Err(bad("time request is not in signed Merkle root")); }
    Ok(Bounds { lower: midpoint.checked_sub(radius as u64).ok_or_else(|| bad("time underflow"))?,
        upper: midpoint.checked_add(radius as u64).ok_or_else(|| bad("time overflow"))? })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply { pub operator: String, pub packet: Vec<u8> }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence { pub replies: Vec<Reply> }

/// Every accepted quorum contains an honest authority under Policy.max_faulty.
/// The enclosing union bounds are deliberately conservative: min lower and
/// max upper, not the tighter intersection. Conflicting intervals refuse cleanup.
pub fn verify(policy: &Policy, nonce: &[u8;32], evidence: &Evidence) -> io::Result<Bounds> {
    policy.validate()?;
    if evidence.replies.len() < policy.quorum || evidence.replies.len() > policy.authorities.len() {
        return Err(bad("insufficient time quorum"));
    }
    let mut seen = BTreeSet::new(); let mut lower = u64::MAX; let mut upper = 0;
    let mut intersection_lower = 0; let mut intersection_upper = u64::MAX;
    for r in &evidence.replies {
        if !seen.insert(&r.operator) { return Err(bad("duplicate time authority")); }
        let a = policy.authorities.iter().find(|a| a.operator == r.operator).ok_or_else(|| bad("unknown time authority"))?;
        let b = verify_reply(a, &request(a, nonce), &r.packet, policy.max_radius_seconds)?;
        lower = lower.min(b.lower); upper = upper.max(b.upper);
        intersection_lower = intersection_lower.max(b.lower); intersection_upper = intersection_upper.min(b.upper);
    }
    if intersection_lower > intersection_upper { return Err(bad("conflicting time evidence")); }
    Ok(Bounds { lower, upper })
}

/// One bounded network attempt. The service schedules retries with backoff;
/// network failures never become valid evidence or an unsigned-time fallback.
pub fn collect(policy: &Policy, nonce: &[u8;32]) -> io::Result<Evidence> {
    policy.validate()?;
    // DNS resolution cannot be cancelled portably. Bound caller latency and
    // cap outstanding resolver/query threads across calls instead of joining
    // a potentially stuck resolver while the service waits for expiry evidence.
    static ACTIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    struct Active;
    impl Drop for Active { fn drop(&mut self) {
        ACTIVE.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    } }
    let (tx,rx)=std::sync::mpsc::channel();
    let mut launched=0;
    for a in &policy.authorities {
        #[allow(deprecated)] // Keep the workspace MSRV; renamed on newer Rust.
        if ACTIVE.fetch_update(std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst, |n| (n<32).then_some(n+1)).is_err() { continue; }
        let a=a.clone(); let nonce=*nonce; let radius=policy.max_radius_seconds; let tx=tx.clone();
        let worker=Active;
        if std::thread::Builder::new().name("retention-time".into()).spawn(move || {
            let _active=worker;
            let result=(|| -> io::Result<Reply> {
            let req = request(&a, &nonce); let timeout = Duration::from_secs(3);
            for address in a.address.to_socket_addrs()?.take(2) {
                let udp = UdpSocket::bind(if address.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
                udp.set_read_timeout(Some(timeout))?; udp.set_write_timeout(Some(timeout))?;
                udp.connect(address)?; udp.send(&req)?;
                let mut buffer = vec![0; MAX_PACKET];
                if let Ok(n) = udp.recv(&mut buffer) {
                    buffer.truncate(n);
                    if verify_reply(&a, &req, &buffer, radius).is_ok() {
                        return Ok(Reply { operator: a.operator.clone(), packet: buffer });
                    }
                }
                if let Ok(mut tcp) = TcpStream::connect_timeout(&address, timeout) {
                    tcp.set_read_timeout(Some(timeout))?; tcp.set_write_timeout(Some(timeout))?;
                    tcp.write_all(&req)?; let mut header = [0;12]; tcp.read_exact(&mut header)?;
                    let len = u32_at(&header[8..])? as usize;
                    if &header[..8] != MAGIC || len > MAX_PACKET-12 { return Err(bad("invalid TCP time packet")); }
                    let mut packet = header.to_vec(); packet.resize(len+12,0); tcp.read_exact(&mut packet[12..])?;
                    verify_reply(&a,&req,&packet,radius)?;
                    return Ok(Reply { operator: a.operator.clone(), packet });
                }
            }
            Err::<Reply,io::Error>(bad("no verified time response"))
            })();
            let _=tx.send(result);
        }).is_ok() { launched+=1; }
    }
    drop(tx);
    let deadline=std::time::Instant::now()+Duration::from_secs(10);
    let mut replies=Vec::new();
    for _ in 0..launched {
        let Some(left)=deadline.checked_duration_since(std::time::Instant::now()) else { break; };
        match rx.recv_timeout(left) {
            Ok(Ok(reply)) => replies.push(reply),
            Ok(Err(_)) => (),
            Err(_) => break,
        }
    }
    let evidence = Evidence { replies }; verify(policy,nonce,&evidence)?; Ok(evidence)
}

/// Stand-in authorities for tests elsewhere (boxes, the app's end-to-end
/// tests): a policy of three operators whose keys come from fixed seeds, and
/// evidence they sign for any time asked. Never in a running box's settings:
/// a box takes its policy from its config, which defaults to the pinned
/// public operators.
#[doc(hidden)]
pub mod fake {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    pub fn policy(seed: u8) -> Policy {
        Policy { authorities: (0u8..3).map(|i| Authority {
            protocol: Protocol::Rfc10049,
            operator: format!("stand-in {i}"),
            public_key: SigningKey::from_bytes(&[seed.wrapping_add(i); 32]).verifying_key().to_bytes(),
            address: "127.0.0.1:1".into(),
        }).collect(), quorum: 3, max_faulty: 1, max_radius_seconds: 10 }
    }

    fn sign(key: &SigningKey, context: &[u8], value: &[u8]) -> Vec<u8> {
        let mut m = context.to_vec();
        m.extend(value);
        key.sign(&m).to_bytes().to_vec()
    }

    /// what the policy of `seed` answers to `nonce` at `time` (Unix seconds)
    pub fn evidence(seed: u8, nonce: &[u8; 32], time: u64) -> Evidence {
        let p = policy(seed);
        Evidence { replies: p.authorities.iter().enumerate().map(|(i, a)| {
            let root = SigningKey::from_bytes(&[seed.wrapping_add(i as u8); 32]);
            let online = SigningKey::from_bytes(&[seed.wrapping_add(i as u8).wrapping_add(100); 32]);
            let dele = encode(vec![(*b"PUBK", online.verifying_key().to_bytes().to_vec()),
                (*b"MINT", 0u64.to_le_bytes().to_vec()), (*b"MAXT", u64::MAX.to_le_bytes().to_vec())]);
            let cert = encode(vec![(*b"SIG\0", sign(&root, a.protocol.delegation(), &dele)), (*b"DELE", dele)]);
            let mut leaf = vec![0];
            leaf.extend(request(a, nonce));
            let signed = encode(vec![(*b"VER\0", a.protocol.version().to_le_bytes().to_vec()), (*b"VERS", a.protocol.version().to_le_bytes().to_vec()),
                (*b"MIDP", time.to_le_bytes().to_vec()), (*b"RADI", 1u32.to_le_bytes().to_vec()), (*b"ROOT", hash(&leaf).to_vec())]);
            Reply { operator: a.operator.clone(), packet: frame(encode(vec![
                (*b"TYPE", 1u32.to_le_bytes().to_vec()), (*b"NONC", nonce.to_vec()), (*b"CERT", cert),
                (*b"SIG\0", sign(&online, a.protocol.response(), &signed)), (*b"SREP", signed), (*b"PATH", vec![]), (*b"INDX", 0u32.to_le_bytes().to_vec()),
            ])) }
        }).collect() }
    }

    #[test]
    fn stand_ins_verify_only_under_their_own_policy() {
        let e = evidence(7, &[1; 32], 5000);
        assert_eq!(verify(&policy(7), &[1; 32], &e).unwrap(), Bounds { lower: 4999, upper: 5001 });
        assert!(verify(&policy(8), &[1; 32], &e).is_err());
        assert!(verify(&Policy::public_default(), &[1; 32], &e).is_err());
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Retirement {
    pub id: String,
    pub record: Vec<u8>,
    pub policy: Policy,
    pub nonce: [u8;32],
    pub start: Option<Evidence>,
}

/// Called ONLY by the isolated authority, while holding its mutation lock.
/// Persist the exact retirement transition before generating its unpredictable
/// challenge. The application cannot propose the nonce or predate acceptance.
pub fn begin(root: &Path, record: &[u8], policy: &Policy) -> io::Result<Retirement> {
    policy.validate()?;
    let id = hex::encode(crate::crypto::random_bytes::<32>().map_err(|_| bad("no retirement randomness"))?);
    let base = format!(".retained-v1/retirements/{id}");
    atomic_write(root,&format!("{base}/record"),record,None)?;
    crate::retention::sync_parents(root,&root.join(&base))?;
    let random = crate::crypto::random_bytes::<32>().map_err(|_| bad("no post-commit randomness"))?;
    let mut binding = b"commonty/retirement/v1\0".to_vec(); binding.extend(&random); binding.extend(record); binding.extend(id.as_bytes());
    let retirement = Retirement { id, record: record.to_vec(), policy: policy.clone(), nonce: hash(&binding), start: None };
    save(root,&retirement)?; Ok(retirement)
}
fn save(root: &Path, retirement: &Retirement) -> io::Result<()> {
    if retirement.id.len()!=64 || !retirement.id.bytes().all(|b|b.is_ascii_hexdigit()) { return Err(bad("invalid retirement id")); }
    let name = format!(".retained-v1/retirements/{}/state",retirement.id);
    atomic_write(root,&name,&serde_json::to_vec(retirement).map_err(bad_json)?,None)
}
fn bad_json(e: serde_json::Error) -> io::Error { bad(&e.to_string()) }
pub fn load(root: &Path, id: &str) -> io::Result<Retirement> {
    if id.len()!=64 || !id.bytes().all(|b|b.is_ascii_hexdigit()) { return Err(bad("invalid retirement id")); }
    let base=root.join(format!(".retained-v1/retirements/{id}"));
    let r: Retirement=serde_json::from_slice(&crate::nofollow::read(base.join("state"))?).map_err(bad_json)?;
    if r.id!=id || crate::nofollow::read(base.join("record"))?!=r.record { return Err(bad("retirement journal mismatch")); }
    r.policy.validate()?; Ok(r)
}
/// The first accepted upper bound is immutable. Re-observation can never
/// backdate retirement, and a new configured policy is irrelevant to this record.
pub fn anchor(root: &Path, id: &str, evidence: Evidence) -> io::Result<Retirement> {
    let mut r=load(root,id)?; verify(&r.policy,&r.nonce,&evidence)?;
    if r.start.is_none() { r.start=Some(evidence); save(root,&r)?; }
    Ok(r)
}
/// Fresh current evidence must use an authority-generated random challenge,
/// separately persisted by the caller before collection. Old responses cannot
/// be replayed against another nonce. All reference/pin checks remain required.
pub fn expired(r: &Retirement, current_nonce: &[u8;32], current: &Evidence) -> io::Result<bool> {
    if current_nonce==&r.nonce { return Err(bad("expiry must use a fresh challenge")); }
    let start=r.start.as_ref().ok_or_else(||bad("retirement lacks signed time anchor"))?;
    let before=verify(&r.policy,&r.nonce,start)?; let after=verify(&r.policy,current_nonce,current)?;
    Ok(commonty_storage_core::retention::elapsed(before.upper,after.lower))
}

pub fn new_expiry_challenge(root: &Path, id: &str) -> io::Result<[u8;32]> {
    let r=load(root,id)?;
    let nonce=crate::crypto::random_bytes::<32>().map_err(|_|bad("no expiry randomness"))?;
    if nonce==r.nonce { return Err(bad("repeated expiry randomness")); }
    atomic_write(root,&format!(".retained-v1/retirements/{id}/expiry-nonce"),&nonce,None)?;
    Ok(nonce)
}

/// Read the durable authority-owned state and persist the accepted expiry
/// evidence before allowing any caller to reclaim. The caller still checks
/// live references and pins under the same mutation lock.
pub fn authorize(root: &Path, id: &str, evidence: &Evidence) -> io::Result<bool> {
    let r=load(root,id)?;
    let nonce: [u8;32]=crate::nofollow::read(root.join(format!(".retained-v1/retirements/{id}/expiry-nonce")))?
        .try_into().map_err(|_|bad("invalid expiry nonce"))?;
    if !expired(&r,&nonce,evidence)? { return Ok(false); }
    atomic_write(root,&format!(".retained-v1/retirements/{id}/expiry-evidence"),
        &serde_json::to_vec(evidence).map_err(bad_json)?,None)?;
    Ok(true)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    pub(crate) fn policy() -> Policy {
        Policy { authorities:(1u8..=3).map(|i|Authority {
            protocol:Protocol::Rfc10049,
            operator:format!("operator-{i}"),public_key:SigningKey::from_bytes(&[i;32]).verifying_key().to_bytes(),
            address:"127.0.0.1:1".into(),
        }).collect(),quorum:3,max_faulty:1,max_radius_seconds:10 }
    }
    fn sign(key:&SigningKey,context:&[u8],value:&[u8])->Vec<u8> {
        let mut m=context.to_vec();m.extend(value);key.sign(&m).to_bytes().to_vec()
    }
    fn reply(a:&Authority,nonce:&[u8;32],mid:u64,radius:u32,seed:u8)->Reply {
        let root=SigningKey::from_bytes(&[seed;32]);let online=SigningKey::from_bytes(&[seed+20;32]);
        let dele=encode(vec![(*b"PUBK",online.verifying_key().to_bytes().to_vec()),
            (*b"MINT",0u64.to_le_bytes().to_vec()),(*b"MAXT",u64::MAX.to_le_bytes().to_vec())]);
        let cert=encode(vec![(*b"SIG\0",sign(&root,a.protocol.delegation(),&dele)),(*b"DELE",dele)]);
        let mut leaf=vec![0];leaf.extend(request(a,nonce));
        let signed=encode(vec![(*b"VER\0",a.protocol.version().to_le_bytes().to_vec()),(*b"VERS",a.protocol.version().to_le_bytes().to_vec()),
            (*b"MIDP",mid.to_le_bytes().to_vec()),(*b"RADI",radius.to_le_bytes().to_vec()),(*b"ROOT",hash(&leaf).to_vec())]);
        Reply { operator:a.operator.clone(),packet:frame(encode(vec![
            (*b"TYPE",1u32.to_le_bytes().to_vec()),(*b"NONC",nonce.to_vec()),(*b"CERT",cert),
            (*b"SIG\0",sign(&online,a.protocol.response(),&signed)),(*b"SREP",signed),(*b"PATH",vec![]),(*b"INDX",0u32.to_le_bytes().to_vec()),
        ])) }
    }
    pub(crate) fn evidence(p:&Policy,nonce:&[u8;32],mid:u64)->Evidence {
        Evidence {replies:p.authorities.iter().enumerate().map(|(i,a)|reply(a,nonce,mid,1,i as u8+1)).collect()}
    }
    #[test]
    fn published_appendix_vectors_with_draft_signature_context_are_rejected() {
        use base64::Engine;
        let json:serde_json::Value=serde_json::from_str(include_str!("../tests/fixtures/roughtime-rfc10049.json")).unwrap();
        for r in json["responses"].as_array().unwrap() {
            let decode=|name:&str|base64::engine::general_purpose::STANDARD.decode(r[name].as_str().unwrap()).unwrap();
            let a=Authority {protocol:Protocol::Rfc10049,operator:"RFC vector".into(),public_key:decode("publicKey").try_into().unwrap(),address:"unused".into()};
            let request=decode("request");let response=decode("response");
            // Appendix B uses draft "RoughTime" signature contexts despite
            // the normative RFC requiring "Roughtime". Do not silently accept
            // the draft context for version 1. Independently establish the
            // discrepancy with the published root key and exact signed bytes.
            let fields=super::decode(unframe(&response).unwrap()).unwrap();
            let cert=super::decode(field(&fields,b"CERT").unwrap()).unwrap();
            signature(&a.public_key,b"RoughTime v1 delegation signature\0",
                field(&cert,b"DELE").unwrap(),field(&cert,b"SIG\0").unwrap()).unwrap();
            assert!(verify_reply(&a,&request,&response,u32::MAX).is_err());
            let mut changed=request.clone();let last=changed.len()-1;changed[last]^=1;
            assert!(verify_reply(&a,&changed,&response,u32::MAX).is_err());
        }
    }
    #[test]
    fn signatures_quorum_nonce_and_conflicting_time_are_mandatory() {
        let p=policy();let nonce=[9;32];let valid=evidence(&p,&nonce,1000);
        assert_eq!(verify(&p,&nonce,&valid).unwrap(),Bounds {lower:999,upper:1001});
        assert!(verify(&p,&[8;32],&valid).is_err());
        let mut short=valid.clone();short.replies.pop();assert!(verify(&p,&nonce,&short).is_err());
        let mut duplicate=valid.clone();duplicate.replies[2]=duplicate.replies[0].clone();assert!(verify(&p,&nonce,&duplicate).is_err());
        let mut forged=valid.clone();forged.replies[0].packet[100]^=1;assert!(verify(&p,&nonce,&forged).is_err());
        let mut conflict=valid.clone();conflict.replies[2]=reply(&p.authorities[2],&nonce,999999,1,3);
        assert!(verify(&p,&nonce,&conflict).is_err());
    }
    #[test]
    fn restart_delayed_anchor_and_policy_changes_cannot_shorten_retention() {
        let d=tempfile::tempdir().unwrap();let p=policy();
        let r=begin(d.path(),b"committed exact retirement",&p).unwrap();
        let late=evidence(&p,&r.nonce,1000);
        let r=anchor(d.path(),&r.id,late).unwrap();
        let earlier=evidence(&p,&r.nonce,100);
        let r=anchor(d.path(),&r.id,earlier).unwrap();
        assert_eq!(verify(&r.policy,&r.nonce,r.start.as_ref().unwrap()).unwrap().upper,1001);
        let nonce=new_expiry_challenge(d.path(),&r.id).unwrap();
        let day90=1001+commonty_storage_core::retention::MINIMUM_SECONDS;
        assert!(!authorize(d.path(),&r.id,&evidence(&p,&nonce,day90)).unwrap());
        assert!(authorize(d.path(),&r.id,&evidence(&p,&nonce,day90+1)).unwrap());
        let next=new_expiry_challenge(d.path(),&r.id).unwrap();
        assert_ne!(nonce,next);
        assert!(authorize(d.path(),&r.id,&evidence(&p,&nonce,day90+1)).is_err());
        let mut changed=p.clone();changed.authorities[0].public_key=SigningKey::from_bytes(&[99;32]).verifying_key().to_bytes();
        assert!(verify(&changed,&r.nonce,r.start.as_ref().unwrap()).is_err());
        assert_eq!(load(d.path(),&r.id).unwrap().policy,p);
    }
    #[test]
    fn pinned_draft19_cannot_negotiate_or_impersonate_rfc1() {
        let mut p=policy(); p.authorities[2].protocol=Protocol::Draft19;
        let nonce=[7;32]; let e=evidence(&p,&nonce,1000);
        assert!(verify(&p,&nonce,&e).is_ok());
        p.authorities[2].protocol=Protocol::Rfc10049;
        assert!(verify(&p,&nonce,&e).is_err());
    }
    #[test]
    fn malformed_packets_do_not_panic_or_authorize() {
        let p=policy();let req=request(&p.authorities[0],&[9;32]);
        for len in 0..128 { assert!(verify_reply(&p.authorities[0],&req,&vec![255;len],10).is_err()); }
        let mut p=p;p.authorities[1].operator=p.authorities[0].operator.clone();assert!(p.validate().is_err());
        Policy::public_default().validate().unwrap();
    }
}
