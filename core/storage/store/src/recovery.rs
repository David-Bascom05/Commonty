//! Immutable recovery metadata referencing the ordinary encoded pieces.
//! Recovery never opens a writable client or contacts an account service.
use crate::{account::Account, boxes::DirStore, catalog::Catalog, codec::{Reader, Writer},
    crypto, erasure, keys::{self, DeviceKey, Keys, Ring}, piece, shared, stripe::{piece_name, Stripe}, Error};
use commonty_storage_core::index::{Version, VersionId};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet, HashSet}, fs::{self, OpenOptions}, io::Write, path::{Component, Path, PathBuf}};

/// Obtain an authority's real namespace grant before adding charged bytes.
/// Unsupported stores remain best effort; capable authorities must not silently
/// fall back when their reservation ledger is full or unavailable.
pub fn reserve_write(store:&dyn crate::boxes::PieceStore,name:&str,bytes:&[u8])->Result<(),Error> {
    if !store.retention_capability().unwrap_or(false) {return Ok(());}
    if store.get(name).ok().as_deref()==Some(bytes){return Ok(());}
    let desired=store.charged_usage("")?.checked_add(bytes.len() as u64)
        .ok_or(Error::Refused("protected storage accounting overflow".into()))?;
    let granted=store.reserve_capacity("",desired)?;
    if granted<desired {return Err(Error::Refused("protected storage capacity exhausted".into()));}
    Ok(())
}

/// Send a commit with its pins. A pin list past the inline limit goes as
/// chunks stored first under `recovery/metadata/` (charged like any write),
/// then a request carrying only their index, so a commit of any size fits a
/// frame. Its packing is the receipt's, so the same chunk objects serve both.
pub fn send_commit(store:&dyn crate::boxes::PieceStore,name:&str,bytes:&[u8],pins:&[(String,[u8;32])])->Result<(),Error> {
    send_commit_knowing(store,name,bytes,pins,&mut HashSet::new())
}
/// The same, not asking for or sending the chunks `known` names, which the box
/// has answered for; those stored now are added.
pub fn send_commit_knowing(store:&dyn crate::boxes::PieceStore,name:&str,bytes:&[u8],pins:&[(String,[u8;32])],known:&mut HashSet<[u8;32]>)->Result<(),Error> {
    // sorted by reference: the list itself is never copied
    let mut sorted:Vec<&(String,[u8;32])>=pins.iter().collect();sorted.sort();sorted.dedup();
    if crate::recovery_list::fits_inline(&sorted) {return Ok(store.commit_recovery(name,bytes,&sorted.into_iter().cloned().collect::<Vec<_>>())?);}
    let prefix=name.split_once(PREFIX).map(|(p,_)|p).ok_or(Error::Corrupt("recovery commit name"))?;
    if sorted.iter().any(|(n,_)|!n.starts_with(prefix)) {return Err(Error::Corrupt("recovery pin outside its namespace"));}
    // listed names are relative to the commit's namespace, as the receipt's are
    let relative=sorted.iter().map(|(n,d)|(&n[prefix.len()..],d));
    let list=crate::recovery_list::split_iter(relative,&mut |chunk_name,chunk|{
        let digest=*blake3::hash(chunk).as_bytes();
        if !known.insert(digest){return Ok(());}
        let at=format!("{prefix}{chunk_name}");
        if store.get_range(&at,0,chunk.len() as u64+1).ok().as_deref()==Some(chunk){return Ok(());}
        reserve_write(store,&at,chunk)?;Ok(store.put(&at,chunk)?)
    })?;
    Ok(store.commit_recovery_listed(name,bytes,&list)?)
}

pub const PREFIX: &str = "recovery/commits/";
const DOMAIN: &[u8] = b"commonty immutable recovery commit v1\0";
pub const MAX_ENVELOPE: usize = 8 << 20;
/// Bound the decoded catalog operation independently from each wire object.
pub const MAX_METADATA: usize = 512 << 20;
/// Versions an emergency restore lists: some GB of memory at most.
const MOST_VERSIONS: usize = 1 << 23;
pub const METADATA_CHUNK: usize = 256 << 10;
pub const METADATA_PREFIX: &str = "recovery/metadata/";
const METADATA_DOMAIN: &[u8] = b"commonty recovery metadata chunk v2\0";
/// A snapshot longer than this is cut into chunks by its content, so that a
/// commit writes the few that changed
const METADATA_INLINE: usize = 4 << 10;
const CUT: (u32,u32,u32) = (4<<10,16<<10,64<<10);
// larger chunks for a snapshot whose index would grow too long
const LONG_SNAPSHOT: usize = 32 << 20;
const MOST_METADATA_CHUNKS: usize = 1 << 16;
mod hex_digest {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(digest: &[u8; 32], s: S) -> Result<S::Ok, S::Error> { s.serialize_str(&hex::encode(digest)) }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 32], D::Error> {
        let mut digest = [0; 32];
        hex::decode_to_slice(String::deserialize(d)?, &mut digest).map_err(D::Error::custom)?;
        Ok(digest)
    }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct MetadataChunk {#[serde(with="hex_digest")] pub digest:[u8;32],pub len:u32}
impl MetadataChunk {pub fn name(&self)->String {format!("{METADATA_PREFIX}{}",hex::encode(self.digest))}}


pub(crate) fn read_envelope(path:&Path)->Result<Vec<u8>,Error> {
    use std::io::Read;
    let mut bytes=Vec::new();
    fs::File::open(path)?.take((MAX_ENVELOPE+1) as u64).read_to_end(&mut bytes)?;
    if bytes.len()>MAX_ENVELOPE{return Err(Error::Refused("recovery envelope exceeds read budget".into()));}
    Ok(bytes)
}

pub(crate) fn bounded_json<T:Serialize>(value:&T,limit:usize)->Result<Vec<u8>,Error> {
    struct Buffer {bytes:Vec<u8>,limit:usize}
    impl Write for Buffer {
        fn write(&mut self,bytes:&[u8])->std::io::Result<usize> {
            if bytes.len()>self.limit.saturating_sub(self.bytes.len()) {return Err(std::io::Error::other("recovery serialization budget exceeded"));}
            self.bytes.extend_from_slice(bytes);Ok(bytes.len())
        }
        fn flush(&mut self)->std::io::Result<()> {Ok(())}
    }
    let mut out=Buffer{bytes:Vec::new(),limit};
    serde_json::to_writer(&mut out,value).map_err(|_|Error::Refused("recovery serialization budget exceeded".into()))?;
    Ok(out.bytes)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub schema: u32,
    pub protected: bool,
    pub account: String,
    pub signer: String,
    pub recovery: String,
    pub device: String,
    pub generation: u64,
    pub shared: String,
    pub covers: Vec<String>,
    pub predecessors: Vec<String>,
    pub sequence: u64,
    pub requirements: Vec<crate::recovery_certificate::RequiredGroup>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub bootstrap_anchors:Vec<crate::recovery_certificate::Binding>,
    /// the set's number, and the sets it may replace (`Anchors`)
    #[serde(default,skip_serializing_if="zero")]
    pub bootstrap_generation:u64,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub bootstrap_before:Vec<(u64,Vec<crate::recovery_certificate::Binding>)>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub protection_witnesses:Vec<crate::recovery_certificate::ProtectionLatchReceipt>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub retained_envelopes:Vec<Vec<u8>>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub metadata_chunks:Vec<MetadataChunk>,
    /// Requirements too long to stay inline: plaintext chunks pinned like metadata.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub requirement_list:Option<crate::recovery_list::ListRef>,
    pub signature: String,
}

fn zero(n:&u64)->bool {*n==0}

pub struct Snapshot {
    pub catalog: Catalog,
    pub ring: Ring,
    pub account: Account,
    pub auxiliary:BTreeMap<String,Vec<u8>>,
}

fn unhex(s: &str) -> Result<Vec<u8>, Error> {
    hex::decode(s).map_err(|_| Error::Corrupt("recovery hex"))
}

impl Envelope {
    fn signed(&self) -> Result<Vec<u8>, Error> {
        // The same JSON as the envelope with its signature cleared, written
        // from borrowed fields: cloning first copied every sealed catalog.
        #[derive(Serialize)]
        struct Unsigned<'a> {
            schema: u32, protected: bool, account: &'a str, signer: &'a str, recovery: &'a str, device: &'a str,
            generation: u64, shared: &'a str, covers: &'a [String], predecessors: &'a [String], sequence: u64,
            requirements: &'a [crate::recovery_certificate::RequiredGroup],
            #[serde(skip_serializing_if="<[_]>::is_empty")] bootstrap_anchors: &'a [crate::recovery_certificate::Binding],
            #[serde(skip_serializing_if="zero")] bootstrap_generation: u64,
            #[serde(skip_serializing_if="<[_]>::is_empty")] bootstrap_before: &'a [(u64,Vec<crate::recovery_certificate::Binding>)],
            #[serde(skip_serializing_if="<[_]>::is_empty")] protection_witnesses: &'a [crate::recovery_certificate::ProtectionLatchReceipt],
            #[serde(skip_serializing_if="<[_]>::is_empty")] retained_envelopes: &'a [Vec<u8>],
            #[serde(skip_serializing_if="<[_]>::is_empty")] metadata_chunks: &'a [MetadataChunk],
            #[serde(skip_serializing_if="Option::is_none")] requirement_list: Option<&'a crate::recovery_list::ListRef>,
            signature: &'a str,
        }
        let unsigned = Unsigned { schema: self.schema, protected: self.protected, account: &self.account, signer: &self.signer,
            recovery: &self.recovery, device: &self.device, generation: self.generation, shared: &self.shared, covers: &self.covers,
            predecessors: &self.predecessors, sequence: self.sequence, requirements: &self.requirements, bootstrap_anchors: &self.bootstrap_anchors,
            bootstrap_generation: self.bootstrap_generation, bootstrap_before: &self.bootstrap_before,
            protection_witnesses: &self.protection_witnesses, retained_envelopes: &self.retained_envelopes, metadata_chunks: &self.metadata_chunks,
            requirement_list: self.requirement_list.as_ref(), signature: "" };
        let mut out = DOMAIN.to_vec();
        out.extend(bounded_json(&unsigned,MAX_ENVELOPE)?);
        Ok(out)
    }

    pub fn create(catalog: &Catalog, ring: &Ring, account: &Account, device: &dyn DeviceKey,
        protected: bool) -> Result<Vec<u8>, Error> {
        Self::create_covering(catalog, ring, account, device, protected, Vec::new(),Vec::new(),catalog.seq.max(1),Vec::new())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_covering(catalog: &Catalog, ring: &Ring, account: &Account, device: &dyn DeviceKey,
        protected: bool, covers: Vec<String>, predecessors:Vec<String>,sequence:u64,
        requirements:Vec<crate::recovery_certificate::RequiredGroup>) -> Result<Vec<u8>, Error> {
        Self::create_complete(catalog,ring,account,device,protected,covers,predecessors,sequence,requirements,&BTreeMap::new())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_complete(catalog:&Catalog,ring:&Ring,account:&Account,device:&dyn DeviceKey,protected:bool,
        covers:Vec<String>,predecessors:Vec<String>,sequence:u64,requirements:Vec<crate::recovery_certificate::RequiredGroup>,
        auxiliary:&BTreeMap<String,Vec<u8>>)->Result<Vec<u8>,Error> {
        Self::create_anchored(catalog,ring,account,device,protected,covers,predecessors,sequence,requirements,auxiliary,&[],&[])
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_anchored(catalog:&Catalog,ring:&Ring,account:&Account,device:&dyn DeviceKey,protected:bool,
        covers:Vec<String>,predecessors:Vec<String>,sequence:u64,requirements:Vec<crate::recovery_certificate::RequiredGroup>,
        auxiliary:&BTreeMap<String,Vec<u8>>,bootstrap_anchors:&[crate::recovery_certificate::Binding],
        protection_witnesses:&[crate::recovery_certificate::ProtectionLatchReceipt])->Result<Vec<u8>,Error> {
        Self::create_retaining(catalog,ring,account,device,protected,covers,predecessors,sequence,requirements,auxiliary,bootstrap_anchors,protection_witnesses,vec![])
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_retaining(catalog:&Catalog,ring:&Ring,account:&Account,device:&dyn DeviceKey,protected:bool,
        covers:Vec<String>,predecessors:Vec<String>,sequence:u64,requirements:Vec<crate::recovery_certificate::RequiredGroup>,
        auxiliary:&BTreeMap<String,Vec<u8>>,bootstrap_anchors:&[crate::recovery_certificate::Binding],
        protection_witnesses:&[crate::recovery_certificate::ProtectionLatchReceipt],retained_envelopes:Vec<Vec<u8>>)->Result<Vec<u8>,Error> {
        Self::create_retaining_inner(catalog,ring,account,device,protected,covers,predecessors,sequence,requirements,auxiliary,&crate::recovery_certificate::Anchors::first(bootstrap_anchors),protection_witnesses,retained_envelopes,None)
    }

    #[cfg(test)]
    fn signed_by_clone(&self)->Vec<u8> {let mut u=self.clone();u.signature.clear();let mut out=DOMAIN.to_vec();out.extend(serde_json::to_vec(&u).unwrap());out}

    #[allow(clippy::too_many_arguments)]
    pub fn create_retaining_chunked(catalog:&Catalog,ring:&Ring,account:&Account,device:&dyn DeviceKey,protected:bool,
        covers:Vec<String>,predecessors:Vec<String>,sequence:u64,requirements:Vec<crate::recovery_certificate::RequiredGroup>,
        auxiliary:&BTreeMap<String,Vec<u8>>,anchors:&crate::recovery_certificate::Anchors,
        protection_witnesses:&[crate::recovery_certificate::ProtectionLatchReceipt],retained_envelopes:Vec<Vec<u8>>,
        sink:crate::recovery_list::Sink)->Result<Vec<u8>,Error> {
        Self::create_retaining_inner(catalog,ring,account,device,protected,covers,predecessors,sequence,requirements,auxiliary,anchors,protection_witnesses,retained_envelopes,Some(sink))
    }

    #[allow(clippy::too_many_arguments)]
    fn create_retaining_inner(catalog:&Catalog,ring:&Ring,account:&Account,device:&dyn DeviceKey,protected:bool,
        covers:Vec<String>,predecessors:Vec<String>,sequence:u64,requirements:Vec<crate::recovery_certificate::RequiredGroup>,
        auxiliary:&BTreeMap<String,Vec<u8>>,anchors:&crate::recovery_certificate::Anchors,
        protection_witnesses:&[crate::recovery_certificate::ProtectionLatchReceipt],retained_envelopes:Vec<Vec<u8>>,
        sink:Option<crate::recovery_list::Sink>)->Result<Vec<u8>,Error> {
        let last = account.links.last().ok_or(Error::Corrupt("recovery account has no keys"))?;
        if !account.valid() || !account.signers().accepts(&device.public()) {
            return Err(Error::Refused("recovery commit requires an authorized device".into()));
        }
        // Refuse before sealing three copies or hex/JSON expansion. The
        // transport uses the same serialized envelope ceiling. Bounded writers
        // never reserve the entire rejected input.
        let limit=if sink.is_some(){MAX_METADATA}else{MAX_ENVELOPE/8};
        let mut plain = Writer::bounded(limit);
        plain.raw(b"CTYREC01");
        plain.bytes(&catalog.encode_bounded(false,limit)?);
        plain.bytes(&ring.encode());
        plain.bytes(&bounded_json(auxiliary,limit)?);
        let mut plain=plain.finish()?;
        let mut metadata_chunks=Vec::new();
        let mut sink=sink;
        if plain.len()>METADATA_INLINE && sink.is_some() || plain.len()>MAX_ENVELOPE/8 {
            let sink=sink.as_mut().ok_or(Error::Refused("large metadata needs chunk storage".into()))?;
            // the key follows the account's newest keys: a removed device
            // opens nothing sealed after it. Which chunk stands where is
            // signed in the envelope's list, so a chunk does not carry it
            let key=blake3::derive_key("commonty recovery metadata key v1",&ring.current().1.index);
            let wide=if plain.len()>LONG_SNAPSHOT {4} else {1};
            // the longest chunk, sealed, is METADATA_CHUNK and a seal's bytes
            for cut in fastcdc::v2020::FastCDC::new(&plain,CUT.0*wide,CUT.1*wide,CUT.2*wide) {
                let sealed=crypto::seal_same(&key,METADATA_DOMAIN,&plain[cut.offset..cut.offset+cut.length])?;
                let part=MetadataChunk{digest:*blake3::hash(&sealed).as_bytes(),len:sealed.len() as u32};
                sink(&part.name(),&sealed)?;metadata_chunks.push(part);
            }
            let mut reference=b"CTYREF01".to_vec();reference.extend_from_slice(&key);plain=reference;
        }
        let mut requirements=requirements;let mut requirement_list=None;
        if !crate::recovery_list::fits_inline(&requirements) {
            let sink=sink.as_mut().ok_or(Error::Refused("large requirements need chunk storage".into()))?;
            requirement_list=Some(crate::recovery_list::split(&requirements,sink)?);requirements=Vec::new();
        }
        let embedded_bytes=retained_envelopes.iter().try_fold(0usize,|n,b|n.checked_add(b.len().saturating_mul(4))).unwrap_or(usize::MAX);
        if embedded_bytes>MAX_ENVELOPE.saturating_sub(plain.len().saturating_mul(6)).saturating_sub(4096) {
            return Err(Error::Refused("embedded recovery metadata exceeds envelope budget".into()));
        }
        let mut envelope = Self { schema: if metadata_chunks.is_empty(){1}else{2}, protected, account: hex::encode(account.encode()),
            signer: hex::encode(device.public()), recovery: hex::encode(keys::seal_to(&last.recovery, &plain)?),
            device: hex::encode(keys::seal_to(&device.seal_public(), &plain)?),
            generation: ring.current().0,
            shared: hex::encode(crypto::seal(&ring.current().1.index, DOMAIN, &plain)?), covers,predecessors,sequence,requirements,bootstrap_anchors:anchors.set.clone(),bootstrap_generation:anchors.generation,bootstrap_before:anchors.before.clone(),protection_witnesses:protection_witnesses.to_vec(),retained_envelopes,metadata_chunks,requirement_list,signature: String::new() };
        envelope.signature = hex::encode(device.sign(&envelope.signed()?));
        let bytes = bounded_json(&envelope,MAX_ENVELOPE)?;
        if bytes.len() > MAX_ENVELOPE { return Err(Error::Refused("recovery metadata too large".into())); }
        Ok(bytes)
    }

    pub fn anchors(&self)->crate::recovery_certificate::Anchors {
        crate::recovery_certificate::Anchors{generation:self.bootstrap_generation,set:self.bootstrap_anchors.clone(),before:self.bootstrap_before.clone()}
    }

    pub fn parse(bytes: &[u8]) -> Result<(Self, Account), Error> {
        if bytes.len() > MAX_ENVELOPE { return Err(Error::Corrupt("recovery envelope too large")); }
        let e: Self = serde_json::from_slice(bytes).map_err(|_| Error::Corrupt("recovery envelope"))?;
        let account = Account::decode(&unhex(&e.account)?)?;
        let signer: [u8;32] = unhex(&e.signer)?.try_into().map_err(|_| Error::Corrupt("recovery signer"))?;
        let sig: [u8;64] = unhex(&e.signature)?.try_into().map_err(|_| Error::Corrupt("recovery signature"))?;
        if !matches!(e.schema,1|2) || (e.schema==1)!=e.metadata_chunks.is_empty() || e.metadata_chunks.len()>MOST_METADATA_CHUNKS
            || e.metadata_chunks.iter().any(|c|c.len as usize>METADATA_CHUNK+crypto::OVERHEAD || c.len as usize<=crypto::OVERHEAD ) || e.sequence==0 || !account.valid() || !account.signers().accepts(&signer)
            || !keys::verify(&signer, &e.signed()?, &sig) {
            return Err(Error::Tampered("recovery commit signature"));
        }
        if e.requirement_list.as_ref().is_some_and(|list|!e.requirements.is_empty() || list.chunks.is_empty() || list.chunks.len()>crate::recovery_list::MOST_CHUNKS
            || list.chunks.iter().any(|c|c.len as usize>METADATA_CHUNK || c.len<2)) {
            return Err(Error::Tampered("recovery requirement list"));
        }
        if !e.anchors().sound()
            || e.protection_witnesses.iter().map(|w|w.authority).collect::<BTreeSet<_>>().len()!=e.protection_witnesses.len() {
            return Err(Error::Tampered("bootstrap authority identities"));
        }
        let namespace=format!("o/{}",hex::encode(account.owner));
        for witness in &e.protection_witnesses {witness.verify(&namespace)?;}
        Ok((e, account))
    }

    fn snapshot(account: Account, plain: &[u8]) -> Result<Snapshot, Error> {
        let mut r = Reader::new(plain);
        if r.raw(8)? != b"CTYREC01" { return Err(Error::Corrupt("recovery snapshot")); }
        let catalog = Catalog::decode(r.bytes()?)?;
        let ring = Ring::decode(r.bytes()?)?;
        let auxiliary=if r.done(){BTreeMap::new()}else{serde_json::from_slice(r.bytes()?).map_err(|_|Error::Corrupt("auxiliary recovery data"))?};
        if !r.done() || ring.gens.is_empty() { return Err(Error::Corrupt("recovery keys")); }
        Ok(Snapshot { catalog, ring, account,auxiliary })
    }

    /// This envelope's requirements, inline or read chunk by chunk.
    pub fn requirement_items<'a>(&'a self,fetch:crate::recovery_list::Fetch<'a>)->Result<crate::recovery_list::Items<'a,crate::recovery_certificate::RequiredGroup>,Error> {
        crate::recovery_list::Items::of(&self.requirements,self.requirement_list.as_ref(),fetch)
    }
    pub fn all_metadata_chunks(&self)->Vec<MetadataChunk> {
        let mut chunks:BTreeMap<_,_>=self.metadata_chunks.iter().chain(self.requirement_list.iter().flat_map(|l|&l.chunks)).map(|c|(c.digest,c.clone())).collect();
        let mut pending:Vec<_>=self.retained_envelopes.iter().map(Vec::as_slice).collect();
        // Each nested envelope is contained in the bounded signed root body.
        while let Some(bytes)=pending.pop() {
            if let Ok((child,_))=Self::parse(bytes) {
                for part in child.all_metadata_chunks(){chunks.insert(part.digest,part);}
            }
        }
        chunks.into_values().collect()
    }
    pub fn metadata_dependencies(&self)->Vec<(String,[u8;32])> {
        self.all_metadata_chunks().into_iter().map(|c|(c.name(),c.digest)).collect()
    }
    fn resolve_snapshot(&self,account:Account,plain:Vec<u8>,fetch:&dyn Fn(&MetadataChunk)->Result<Vec<u8>,Error>)->Result<Snapshot,Error> {
        if self.schema==1{return Self::snapshot(account,&plain);}
        if plain.len()!=40 || &plain[..8]!=b"CTYREF01"{return Err(Error::Corrupt("chunked recovery key"));}
        let key:[u8;32]=plain[8..].try_into().unwrap();
        let mut decoded=Vec::new();
        for part in &self.metadata_chunks {
            let sealed=fetch(part)?;
            if sealed.len()!=part.len as usize || blake3::hash(&sealed).as_bytes()!=&part.digest{return Err(Error::Tampered("recovery metadata chunk"));}
            let chunk=crypto::open(&key,METADATA_DOMAIN,&sealed)?;
            if decoded.len().saturating_add(chunk.len())>MAX_METADATA{return Err(Error::Refused("decoded metadata exceeds operation budget".into()));}
            decoded.extend_from_slice(&chunk);
        }
        Self::snapshot(account,&decoded)
    }
    pub fn open_recovery_with(bytes:&[u8],keys:&Keys,fetch:&dyn Fn(&MetadataChunk)->Result<Vec<u8>,Error>)->Result<Snapshot,Error> {
        let (e,account)=Self::parse(bytes)?;
        if account.links.last().ok_or(Error::Corrupt("recovery account"))?.recovery!=keys.recovery_public(){return Err(Error::BadRecoveryKey);}
        let plain=keys.unseal(&unhex(&e.recovery)?)?;e.resolve_snapshot(account,plain,fetch)
    }
    pub fn open_device_with(bytes:&[u8],key:&dyn DeviceKey,fetch:&dyn Fn(&MetadataChunk)->Result<Vec<u8>,Error>)->Result<Snapshot,Error> {
        let (e,account)=Self::parse(bytes)?;let plain=key.unseal(&unhex(&e.device)?)?;e.resolve_snapshot(account,plain,fetch)
    }
    pub fn open_member_with(bytes:&[u8],ring:&Ring,fetch:&dyn Fn(&MetadataChunk)->Result<Vec<u8>,Error>)->Result<Snapshot,Error> {
        let (e,account)=Self::parse(bytes)?;let plain=crypto::open(&ring.gen(e.generation)?.index,DOMAIN,&unhex(&e.shared)?)?;e.resolve_snapshot(account,plain,fetch)
    }
    pub fn open_recovery(bytes:&[u8],keys:&Keys)->Result<Snapshot,Error> {Self::open_recovery_with(bytes,keys,&|_|Err(Error::NotFound("metadata chunk resolver required".into())))}
    pub fn open_device(bytes:&[u8],key:&dyn DeviceKey)->Result<Snapshot,Error> {Self::open_device_with(bytes,key,&|_|Err(Error::NotFound("metadata chunk resolver required".into())))}
    pub fn open_member(bytes:&[u8],ring:&Ring)->Result<Snapshot,Error> {Self::open_member_with(bytes,ring,&|_|Err(Error::NotFound("metadata chunk resolver required".into())))}

}

pub fn name(bytes: &[u8]) -> String { format!("{PREFIX}{}", blake3::hash(bytes).to_hex()) }

/// Verify one piece against the immutable catalog, including every block.
pub fn verified_piece<'a>(stripe: &Stripe, index: usize, bytes: &'a [u8]) -> Result<&'a [u8], Error> {
    shared::check_stripe(stripe)?;
    let fingerprint = stripe.fingerprints.get(index).ok_or(Error::Corrupt("recovery piece number"))?;
    let (head, data) = piece::verify(bytes, fingerprint)?;
    if head.bundle != stripe.bundle || head.index as usize != index || head.k != stripe.k
        || head.m != stripe.m || head.len != stripe.piece_len {
        return Err(Error::Tampered("recovery piece identity"));
    }
    Ok(data)
}

pub fn rebuild(stripe: &Stripe, read: &dyn Fn(&str) -> Vec<Vec<u8>>) -> Result<Vec<u8>, Error> {
    shared::check_stripe(stripe)?;
    let mut pieces = vec![None; stripe.n() as usize];
    let mut good = 0;
    for (i, slot) in pieces.iter_mut().enumerate() {
        let name = piece_name(&stripe.bundle, stripe.k, stripe.m, i as u32);
        for bytes in read(&name) {
            // what a piece holds is the end of its file: kept in place
            let Ok(head) = verified_piece(stripe, i, &bytes).map(|data| bytes.len() - data.len()) else { continue };
            let mut data = bytes;
            data.drain(..head);
            *slot = Some(data);
            good += 1;
            break;
        }
        if good >= stripe.k { break; }
    }
    erasure::into_bundle(pieces, stripe.k as usize, stripe.m as usize, stripe.piece_len as usize, stripe.len as usize)
}

impl Snapshot {
    pub fn piece_stripe(&self,name:&str)->Option<(&Stripe,usize)> {
        let tail=name.rsplit('/').next()?;let mut fields=tail.split('.');
        let id:[u8;32]=hex::decode(fields.next()?).ok()?.try_into().ok()?;
        let _encoding=fields.next()?;let index:usize=fields.next()?.parse().ok()?;
        if fields.next().is_some(){return None;}
        let stripe=self.catalog.bundles.get(&id)?.stripe.as_ref()?;
        if index>=stripe.n() as usize || name!=piece_name(&id,stripe.k,stripe.m,index as u32){return None;}
        Some((stripe,index))
    }
    pub fn covers(&self, old: &Snapshot) -> bool {
        if old.auxiliary.iter().any(|(name,bytes)|self.auxiliary.get(name)!=Some(bytes)){return false;}
        self.account.owner == old.account.owner && old.catalog.index.versions.iter().all(|v| {
            self.catalog.index.versions.iter().any(|new| new == v)
                && (v.deleted || self.catalog.manifests.get(&v.content) == old.catalog.manifests.get(&v.content))
        })
    }
    /// Restore to the caller's sink, using no plaintext cache and no writes to sources.
    pub fn restore(&self, version: &Version, read: &dyn Fn(&str) -> Vec<Vec<u8>>,
        output: &mut dyn Write) -> Result<(), Error> {
        self.restore_cached(version,read,output,&mut None)
    }
    pub(crate) fn restore_cached(&self,version:&Version,read:&dyn Fn(&str)->Vec<Vec<u8>>,
        output:&mut dyn Write,cached:&mut Option<([u8;32],Vec<u8>)>)->Result<(),Error> {
        self.restore_chunks(version,read,output,cached,0,usize::MAX)
    }
    pub(crate) fn restore_chunks(&self,version:&Version,read:&dyn Fn(&str)->Vec<Vec<u8>>,output:&mut dyn Write,
        cached:&mut Option<([u8;32],Vec<u8>)>,start:usize,count:usize)->Result<(),Error> {
        let refs = self.catalog.manifests.get(&version.content).ok_or(Error::Corrupt("recovery manifest"))?;
        if refs.iter().try_fold(0u64, |n, c| n.checked_add(c.len)) != Some(version.size) {
            return Err(Error::Corrupt("recovery file length"));
        }
        for chunk in refs.iter().skip(start).take(count) {
            let loc = self.catalog.chunks.get(&chunk.id).ok_or(Error::Corrupt("recovery chunk"))?;
            if chunk.len > crate::pipeline::MAX_CHUNK as u64 { return Err(Error::Corrupt("recovery chunk size")); }
            let bundle = self.catalog.bundles.get(&loc.bundle).ok_or(Error::Corrupt("recovery bundle"))?;
            if cached.as_ref().is_none_or(|(id, _)| *id != loc.bundle) {
                *cached = None;
                *cached = Some((loc.bundle, rebuild(bundle.stripe.as_ref().ok_or(Error::Corrupt("recovery stripe"))?, read)?));
            }
            output.write_all(&self.open_from(&cached.as_ref().unwrap().1,&chunk.id,chunk.len)?)?;
        }
        Ok(())
    }
    /// A chunk of `len` bytes out of its whole bundle, opened and checked
    /// against its name.
    pub(crate) fn open_from(&self,bundle:&[u8],id:&[u8;32],len:u64)->Result<Vec<u8>,Error> {
        let loc = self.catalog.chunks.get(id).ok_or(Error::Corrupt("recovery chunk"))?;
        if len > crate::pipeline::MAX_CHUNK as u64 { return Err(Error::Corrupt("recovery chunk size")); }
        let end = loc.offset.checked_add(loc.sealed as u64).ok_or(Error::Corrupt("recovery chunk range"))?;
        let mut sealed = bundle.get(loc.offset as usize..usize::try_from(end).map_err(|_| Error::Corrupt("recovery offset"))?)
            .ok_or(Error::Corrupt("recovery chunk range"))?.to_vec();
        let mut plain = vec![0u8; len as usize];
        let gen = self.catalog.bundles.get(&loc.bundle).ok_or(Error::Corrupt("recovery bundle"))?.gen;
        let key = match &loc.key { Some(k) => k, None => &self.ring.gen(gen)?.data };
        crypto::open_chunk(key, self.ring.naming(), id, &mut sealed, &mut plain)?;
        Ok(plain)
    }
}

// Recovery scratch contains only authenticated encrypted envelopes and is
// private, outside source disks, and removed even if a candidate fails.
/// Private temporary storage for encrypted recovery metadata; removed on drop.
pub struct Scratch {path:PathBuf,used:std::sync::Mutex<u64>,limit:u64}
static SCRATCH_BYTES:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);
const SCRATCH_LIMIT:u64=4<<30;
impl Scratch {
    pub fn new()->Result<Self,Error> {Self::with_budget(SCRATCH_LIMIT)}
    pub fn with_budget(limit:u64)->Result<Self,Error> {
        let path=std::env::temp_dir().join(format!("commonty-recovery-{}",hex::encode(crypto::random_bytes::<16>()?)));
        let mut builder=fs::DirBuilder::new();
        #[cfg(unix)] {use std::os::unix::fs::DirBuilderExt;builder.mode(0o700);}
        builder.create(&path)?;Ok(Self{path,used:std::sync::Mutex::new(0),limit:limit.min(SCRATCH_LIMIT)})
    }
    #[allow(deprecated)] // fetch_update supports the repository's Rust 1.85 MSRV.
    pub fn put(&self,bytes:&[u8])->Result<PathBuf,Error> {
        use std::sync::atomic::Ordering;
        let path=self.path.join(blake3::hash(bytes).to_hex().as_str());
        let mut used=self.used.lock().unwrap();
        if path.exists(){return Ok(path);}
        let size=bytes.len() as u64;
        let (free,_)=crate::boxes::disk_space(&self.path)?;
        if size>self.limit.saturating_sub(*used) || free.saturating_sub(size)<256<<20 {
            return Err(Error::Refused("recovery scratch budget exhausted; preserve 256 MiB free space".into()));
        }
        SCRATCH_BYTES.fetch_update(Ordering::AcqRel,Ordering::Acquire,|old|old.checked_add(size).filter(|new|*new<=SCRATCH_LIMIT))
            .map_err(|_|Error::Refused("aggregate recovery scratch budget exhausted".into()))?;
        if let Err(error)=fs::write(&path,bytes) {
            let _=fs::remove_file(&path);SCRATCH_BYTES.fetch_sub(size,Ordering::AcqRel);return Err(error.into());
        }
        *used+=size;Ok(path)
    }
}
impl Drop for Scratch {fn drop(&mut self){let _=fs::remove_dir_all(&self.path);SCRATCH_BYTES.fetch_sub(*self.used.get_mut().unwrap(),std::sync::atomic::Ordering::AcqRel);}}

/// All candidate values of a name from read-only disk copies, including retired names.
pub struct Disks {
    stores: Vec<DirStore>,
}

impl Disks {
    pub fn open(paths: &[PathBuf]) -> Result<Self, Error> {
        let mut stores = Vec::new();
        for path in paths {stores.push(DirStore::reading(path)?);}
        Ok(Self { stores })
    }

    pub fn validate_destination(&self,destination:&Path)->Result<(),Error> {
        if destination.exists(){return Err(Error::Refused("recovery destination already exists".into()));}
        let parent=fs::canonicalize(destination.parent().unwrap_or(Path::new(".")))?;
        for store in &self.stores {if parent.starts_with(fs::canonicalize(store.root())?){return Err(Error::Refused("recovery destination must be outside source disks".into()));}}
        Ok(())
    }

    pub fn retirement_proofs(&self,name:&str)->Vec<Vec<u8>> {
        use crate::boxes::PieceStore;
        self.stores.iter().filter_map(|s|s.retirement_proof(name).ok()).collect()
    }
    pub fn protected_namespace(&self,namespace:&str)->bool {
        use crate::boxes::PieceStore;
        self.stores.iter().any(|s|s.retention_protected(namespace).unwrap_or(false))
    }

    pub fn names(&self,prefix:&str)->Vec<String> {
        self.names_matching(&|name|name.starts_with(prefix),usize::MAX).unwrap_or_default()
    }

    pub fn names_bounded(&self,prefix:&str,bytes:usize)->Result<Vec<String>,Error> {
        self.names_matching(&|name|name.starts_with(prefix),bytes)
    }

    fn names_matching(&self,include:&dyn Fn(&str)->bool,budget:usize)->Result<Vec<String>,Error> {
        use crate::boxes::PieceStore;
        let mut found=BTreeSet::new();let mut used=0usize;
        let mut add=|name:String|->std::io::Result<()> {
            if include(&name) && !found.contains(&name) {
                used=used.saturating_add(name.len().saturating_add(96));
                if used>budget {return Err(std::io::Error::other("offline name inventory exceeds work budget"));}
                found.insert(name);
            }
            Ok(())
        };
        for store in &self.stores {
            let mut after=String::new();
            loop {
                let page=store.list_page("",&after,256)?;
                if page.is_empty(){break;}
                after=page.last().unwrap().clone();
                for name in page {add(name)?;}
            }
            store.visit_retained_versions(&mut |v|add(v.name))?;
        }
        Ok(found.into_iter().collect())
    }

    /// Test each physical candidate individually; no simultaneous full-copy
    /// allocation and a good immutable replica stops disk reads immediately.
    pub fn first_valid(&self,name:&str,valid:&dyn Fn(&[u8])->bool)->Option<Vec<u8>> {
        use crate::boxes::PieceStore;
        for store in &self.stores {
            if let Ok(bytes)=store.get(name) {if valid(&bytes){return Some(bytes);}}
            for v in store.retained_versions_for_name(name).unwrap_or_default() {
                if let Ok(bytes)=store.read_retained(name,&v.digest) {if valid(&bytes){return Some(bytes);}}
            }
        }
        None
    }

    pub fn read(&self, name: &str) -> Vec<Vec<u8>> {
        use crate::boxes::PieceStore;
        let mut out=Vec::new();let mut seen=BTreeSet::new();
        for store in &self.stores {
            if let Ok(bytes)=store.get(name) {if seen.insert(blake3::hash(&bytes).to_hex().to_string()){out.push(bytes);}}
            for v in store.retained_versions_for_name(name).unwrap_or_default() {
                if seen.contains(&v.digest){continue;}
                if let Ok(bytes)=store.read_retained(name,&v.digest) {if seen.insert(blake3::hash(&bytes).to_hex().to_string()){out.push(bytes);}}
            }
        }
        out
    }

    pub fn snapshots(&self,keys:&Keys)->Result<Vec<(String,Snapshot)>,Error> {
        self.snapshots_with_policy(keys,&crate::time_evidence::Policy::public_default())
    }

    /// Compatibility collector with an explicit aggregate bound. Production
    /// export uses the streaming visitor below and never collects catalogs.
    pub fn snapshots_with_policy(&self,keys:&Keys,policy:&crate::time_evidence::Policy)->Result<Vec<(String,Snapshot)>,Error> {
        let mut snapshots=Vec::new();let mut size=0usize;
        self.visit_snapshots_with_policy(keys,policy,&mut |prefix,snapshot| {
            size=size.saturating_add(snapshot.catalog.encode_bounded(false,16<<20)?.len());
            size=size.saturating_add(snapshot.auxiliary.values().map(Vec::len).sum::<usize>());
            if size>16<<20{return Err(Error::Refused("snapshot collector exceeds 16 MiB; use streaming recovery".into()));}
            snapshots.push((prefix,snapshot));Ok(())
        })?;
        Ok(snapshots)
    }

    pub fn visit_snapshots_with_policy(&self,keys:&Keys,policy:&crate::time_evidence::Policy,
        visit:&mut dyn FnMut(String,Snapshot)->Result<(),Error>)->Result<(),Error> {
        use crate::boxes::PieceStore;
        policy.validate()?;
        let scratch=Scratch::new()?;
        let mut envelopes=BTreeMap::<String,(String,PathBuf,[u8;32])>::new();
        let mut pending=Vec::new();
        for full_name in self.names_matching(&|name|name.contains(PREFIX),16<<20)? {
            let Some((prefix,digest))=full_name.rsplit_once(PREFIX)else{continue};
            for bytes in self.read(&full_name) {
                if blake3::hash(&bytes).to_hex().as_str()!=digest{continue;}
                let Ok((_,account))=Envelope::parse(&bytes)else{continue};
                if !prefix.is_empty() && prefix!=format!("o/{}/",hex::encode(account.owner)){continue;}
                if !envelopes.contains_key(&full_name) {
                    envelopes.insert(full_name.clone(),(prefix.to_string(),scratch.put(&bytes)?,account.owner));
                    pending.push(full_name.clone());
                }
            }
        }
        while let Some(full_name)=pending.pop() {
            let (prefix,path,owner)=envelopes[&full_name].clone();
            let (envelope,_)=Envelope::parse(&read_envelope(&path)?)?;
            for retained in envelope.retained_envelopes {
                let Ok((_,account))=Envelope::parse(&retained)else{continue};
                if account.owner!=owner{continue;}
                let child=format!("{prefix}{}",name(&retained));
                if envelopes.contains_key(&child){continue;}
                if envelopes.len()>=65536{return Err(Error::Refused("offline envelope index exceeds 65536 entries".into()));}
                envelopes.insert(child.clone(),(prefix.clone(),scratch.put(&retained)?,owner));
                pending.push(child);
            }
        }
        let mut recovered_keys=BTreeMap::<[u8;32],Ring>::new();
        let mut readable=BTreeSet::new();
        let mut expired=BTreeSet::new();
        // First pass discovers the current recovery key's generation rings;
        // the second streams old envelopes opened by those rings.
        for (name,(prefix,path,owner)) in &envelopes {
            let proofs=self.stores.iter().filter_map(|s|s.retirement_proof(name).ok()).collect();
            if expired_commit_mode(name,*owner,proofs,policy,!self.protected_namespace(prefix),&|reference| {
                let mut values=self.read(reference);
                if let Some((_,path,_))=envelopes.get(reference){if let Ok(raw)=fs::read(path){values.push(raw);}}
                values
            }){expired.insert(name.clone());continue;}
            let bytes=read_envelope(path)?;
            if Envelope::parse(&bytes)?.1.links.last().is_some_and(|link|link.recovery==keys.recovery_public()) {
                let snapshot=Envelope::open_recovery_with(&bytes,keys,&|part|self.first_valid(&format!("{prefix}{}",part.name()),&|raw|raw.len()==part.len as usize && blake3::hash(raw).as_bytes()==&part.digest).ok_or(Error::NotFound("missing recovery metadata chunk".into())))?;
                recovered_keys.entry(snapshot.account.owner).or_default().gens.extend(snapshot.ring.gens.clone());
                readable.insert(name.clone());visit(prefix.clone(),snapshot)?;
            }
        }
        for (name,(prefix,path,owner)) in &envelopes {
            if readable.contains(name) || expired.contains(name){continue;}
            if let Some(ring)=recovered_keys.get(owner) {
                let raw=read_envelope(path)?;
                if ring.gen(Envelope::parse(&raw)?.0.generation).is_ok() {
                    let snapshot=Envelope::open_member_with(&raw,ring,&|part|self.first_valid(&format!("{prefix}{}",part.name()),&|raw|raw.len()==part.len as usize && blake3::hash(raw).as_bytes()==&part.digest).ok_or(Error::NotFound("missing recovery metadata chunk".into())))?;
                    readable.insert(name.clone());visit(prefix.clone(),snapshot)?;
                }
            }
        }
        if readable.is_empty(){return Err(Error::NotFound("no readable immutable recovery commitments".into()));}
        Ok(())
    }
}

/// Export every unique retained version. The destination must be new and outside
/// all sources, so recovery cannot accidentally mutate the surviving disks.
pub fn export(paths:&[PathBuf],keys:&Keys,destination:&Path)->Result<usize,Error> {
    export_with_policy(paths,keys,destination,&crate::time_evidence::Policy::public_default())
}

pub fn export_with_policy(paths: &[PathBuf], keys: &Keys, destination: &Path,policy:&crate::time_evidence::Policy) -> Result<usize, Error> {
    policy.validate()?;
    if destination.exists() { return Err(Error::Refused("recovery destination already exists".into())); }
    let parent = fs::canonicalize(destination.parent().unwrap_or(Path::new(".")))?;
    for source in paths {
        if parent.starts_with(fs::canonicalize(source)?) {
            return Err(Error::Refused("recovery destination must be outside source disks".into()));
        }
    }
    let disks = Disks::open(paths)?;
    fs::create_dir(destination)?;
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(destination,fs::Permissions::from_mode(0o700))?; }
    // Identity hashes detect conflicting histories without retaining catalogs
    // or filenames. Failed placements can be retried in later snapshots.
    let mut versions=BTreeMap::<VersionId,([u8;32],bool)>::new();
    let mut restored=0;
    disks.visit_snapshots_with_policy(keys,policy,&mut |prefix,snapshot| {
        for version in snapshot.catalog.index.versions.iter().filter(|v|!v.deleted) {
            let digest=*blake3::hash(format!("{version:?}").as_bytes()).as_bytes();
            if let Some((old,done))=versions.get(&version.id) {
                if *old!=digest{return Err(Error::Tampered("conflicting recovery version identity"));}
                if *done{continue;}
            }
            if versions.len()>=MOST_VERSIONS && !versions.contains_key(&version.id) {return Err(Error::Refused("offline version index exceeds its entries".into()));}
            let path=std::str::from_utf8(&version.path).map_err(|_|Error::Corrupt("recovery filename"))?;
            let relative=Path::new(path);
            if relative.as_os_str().is_empty() || relative.components().any(|c|!matches!(c,Component::Normal(_))) {return Err(Error::Corrupt("unsafe recovery filename"));}
            let target=destination.join(format!("{:016x}-{:016x}",version.id.device,version.id.seq)).join(relative);
            // a folder's own entry: it has no bytes to bring back
            if crate::client::is_folder_entry(&version.path) {
                fs::create_dir_all(&target)?;restored+=1;versions.insert(version.id,(digest,true));continue;
            }
            fs::create_dir_all(target.parent().unwrap())?;
            let mut options=OpenOptions::new();options.write(true).create_new(true);
            #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
            let mut file=options.open(&target)?;
            let done=snapshot.restore(version,&|name|snapshot.piece_stripe(name).and_then(|(stripe,index)|disks.first_valid(&format!("{prefix}{name}"),&|b|verified_piece(stripe,index,b).is_ok())).into_iter().collect(),&mut file).is_ok();
            if done {file.sync_all()?;restored+=1;}else{drop(file);fs::remove_file(&target)?;}
            versions.insert(version.id,(digest,done));
        }
        Ok(())
    })?;
    if versions.is_empty() && !crate::protection::ON {
        return Err(Error::Refused("these disks hold no recovery commits, and this release makes none: set up a device with the recovery key while the boxes run".into()));
    }
    if versions.values().any(|(_,done)|!*done){return Err(Error::Refused("no surviving placement restored every retained version".into()));}
    Ok(restored)
}

/// Expiry is a quorum of independently pinned home authorities, backed by
/// trusted time evidence and the exact signed successor graph. No clock or
/// statement supplied by a lone disk can discard a recovery obligation.
pub fn expired_commit(name:&str,owner:[u8;32],proofs:Vec<Vec<u8>>,policy:&crate::time_evidence::Policy,
    read:&dyn Fn(&str)->Vec<Vec<u8>>)->bool {
    expired_commit_mode(name,owner,proofs,policy,false,read)
}

pub fn expired_commit_mode(name:&str,owner:[u8;32],proofs:Vec<Vec<u8>>,policy:&crate::time_evidence::Policy,
    allow_bootstrap:bool,read:&dyn Fn(&str)->Vec<Vec<u8>>)->bool {
    use crate::{retention_lifecycle::ExpiryProof,recovery_certificate::Certificate};
    let prefix=format!("o/{}/",hex::encode(owner));
    let relative=|value:&str|->Option<String>{
        if value.starts_with("o/"){value.strip_prefix(&prefix).map(str::to_owned)}else{Some(value.to_owned())}
    };
    let Some(expected)=relative(name) else{return false};
    let old_bootstrap=allow_bootstrap && read(name).iter().any(|b|Envelope::parse(b).is_ok_and(|(e,a)|a.owner==owner && !e.protected));
    let mut votes=BTreeMap::<(String,String,bool),BTreeSet<u64>>::new();
    for data in proofs {
        let Ok(proof)=serde_json::from_slice::<ExpiryProof>(&data) else{continue};
        if proof.verify(policy).is_err() || relative(&proof.predecessor).as_deref()!=Some(expected.as_str()){continue;}
        let (Some(successor),Some(certificate))=(relative(&proof.successor),relative(&proof.certificate))else{continue};
        let mut certs=read(&proof.certificate);certs.extend(read(&certificate));
        for bytes in certs {
            let Ok(cert)=serde_json::from_slice::<Certificate>(&bytes)else{continue};
            if cert.owner!=owner || cert.name().ok().as_deref()!=Some(certificate.as_str()) || cert.verify().is_err(){continue;}
            let Some(binding)=cert.assignment.bindings.iter().find(|b|b.authority==proof.authority)else{continue};
            if !cert.receipts.iter().any(|r|r.authority==proof.authority){continue;}
            let mut commits=read(&proof.successor);commits.extend(read(&successor));
            if commits.iter().any(|bytes|cert.verify_for_envelope(bytes).is_ok() &&
                Envelope::parse(bytes).is_ok_and(|(envelope,_)|envelope.predecessors.contains(&expected))) {
                votes.entry((successor.clone(),certificate.clone(),old_bootstrap && !cert.protected)).or_default().insert(binding.home);
            }
        }
    }
    votes.iter().any(|((_,_,bootstrap),homes)|homes.len()>=if *bootstrap {1}else{2})
}

#[cfg(test)]
mod expiry_tests {
    use super::*;
    use crate::{Client,keys::KeySigner,recovery_certificate::{Assignment,Binding,Certificate,Receipt},retention_lifecycle::ExpiryProof,time_evidence::{self as time,tests::{policy,evidence}}};
    use ed25519_dalek::SigningKey;

    #[test]
    fn expiry_requires_two_pinned_homes_exact_graph_trusted_time_and_full_interval() {
        let dir=tempfile::tempdir().unwrap();let (client,_)=Client::init(dir.path(),"owner").unwrap();
        let owner=client.account().owner;let signer=client.device_key();
        let predecessor=format!("{PREFIX}{}",hex::encode([9u8;32]));
        let envelope=Envelope::create_covering(&client.cat,client.ring(),client.account(),signer.as_ref(),true,vec![],vec![predecessor.clone()],2,vec![]).unwrap();
        let successor=name(&envelope);let commit=*blake3::hash(&envelope).as_bytes();
        let keys=[SigningKey::from_bytes(&[21;32]),SigningKey::from_bytes(&[22;32]),SigningKey::from_bytes(&[23;32])];
        let bindings=keys.iter().enumerate().map(|(i,key)|Binding{authority:key.public(),place:i as u64+1,home:(i/2) as u64+1,region:1}).collect();
        let assignment=Assignment::issue(1,client.account(),bindings,signer.as_ref()).unwrap();
        let receipts=keys.iter().map(|key|Receipt::issue(owner,commit,1,vec![],key).unwrap()).collect();
        let cert=Certificate::issue(owner,commit,assignment,vec![],vec![],receipts,signer.as_ref()).unwrap();
        let certificate=cert.name().unwrap();let certbytes=serde_json::to_vec(&cert).unwrap();
        let trusted=policy();let nonce=[31;32];let expiry_nonce=[32;32];
        let make=|key:&SigningKey,mid:u64|{
            let retirement=time::Retirement{id:"test".into(),record:serde_json::to_vec(&serde_json::json!({"Commit":{
                "predecessor":predecessor,"successor":successor,"certificate":certificate,"pins_digest":"holder-specific"
            }})).unwrap(),policy:trusted.clone(),nonce,start:Some(evidence(&trusted,&nonce,1000))};
            let mut proof=ExpiryProof{authority:key.public(),predecessor:predecessor.clone(),successor:successor.clone(),certificate:certificate.clone(),retirement,
                expiry_nonce,expiry:evidence(&trusted,&expiry_nonce,mid),signature:vec![]};
            let mut message=b"commonty durable retirement expiry v1\0".to_vec();message.extend(serde_json::to_vec(&proof).unwrap());
            proof.signature=key.sign(&message).to_vec();serde_json::to_vec(&proof).unwrap()
        };
        let read=|name:&str|if name==certificate {vec![certbytes.clone()]}else if name==successor {vec![envelope.clone()]}else{vec![]};
        let day90=1002+commonty_storage_core::retention::MINIMUM_SECONDS;
        let one=make(&keys[0],day90);let two=make(&keys[2],day90);
        assert!(!expired_commit(&predecessor,owner,vec![one.clone()],&trusted,&read));
        assert!(!expired_commit(&predecessor,owner,vec![one.clone(),one.clone()],&trusted,&read));
        assert!(!expired_commit(&predecessor,owner,vec![one.clone(),make(&keys[1],day90)],&trusted,&read));
        assert!(expired_commit(&predecessor,owner,vec![one.clone(),two.clone()],&trusted,&read));
        assert!(!expired_commit(&predecessor,owner,vec![one.clone(),make(&keys[2],day90-2)],&trusted,&read));
        assert!(!expired_commit(&predecessor,owner,vec![one.clone(),two.clone()],&time::Policy::public_default(),&read));
        assert!(!expired_commit("recovery/commits/another",owner,vec![one.clone(),two.clone()],&trusted,&read));
        assert!(!expired_commit(&predecessor,owner,vec![one,two],&trusted,&|_|vec![]));
    }
}

#[cfg(test)]
mod scratch_resource_tests {
    use super::*;
    #[test]
    fn scratch_refuses_before_writing_over_budget_and_deduplicates() {
        let scratch=Scratch::with_budget(3).unwrap();
        let first=scratch.put(b"one").unwrap();assert_eq!(scratch.put(b"one").unwrap(),first);
        assert!(scratch.put(b"two").is_err());assert_eq!(fs::read_dir(&scratch.path).unwrap().count(),1);
        let path=scratch.path.clone();drop(scratch);assert!(!path.exists());
    }
    // Signing from borrowed fields must sign exactly what the old clone signed.
    #[test]
    fn borrowed_signing_bytes_equal_the_cleared_clone() {
        let dir=tempfile::tempdir().unwrap();let (mut client,_)=crate::Client::init(dir.path(),"sign").unwrap();
        client.cat.device_name="m".repeat(2<<20);
        let requirements:Vec<_>=(0..3000u32).map(|i|crate::recovery_certificate::RequiredGroup{bundle:*blake3::hash(&i.to_le_bytes()).as_bytes(),k:2,m:1,digests:vec![[1;32];3]}).collect();
        let inline=Envelope::create(&client.cat.clone(),client.ring(),client.account(),client.device_key().as_ref(),false);
        assert!(inline.is_err(),"a 2 MiB catalog needs chunks");
        for requirements in [vec![],requirements] {
            let bytes=Envelope::create_retaining_chunked(&client.cat,client.ring(),client.account(),client.device_key().as_ref(),true,vec!["c".into()],vec!["p".into()],7,
                requirements,&BTreeMap::new(),&crate::recovery_certificate::Anchors::default(),&[],vec![],&mut |_,_|Ok(())).unwrap();
            let (e,_)=Envelope::parse(&bytes).unwrap();
            assert_eq!(e.signed().unwrap(),e.signed_by_clone());
        }
    }
}
