//! Offline verification of durable admission receipts and home-loss placement.
//! Physical home truth is the owner's pinned assignment, never a Worker claim.
use crate::{account::Account, keys::{self, KeySigner}, stripe::piece_name, Error};
use commonty_storage_core::{durable::{Holder, survives_home_loss}, place::Place};
use ed25519_dalek::SigningKey;
use serde::{Serialize, Deserialize};
use std::collections::{BTreeMap, BTreeSet};
use crate::recovery_list::{self, Fetch, Items, ListRef};

const RECEIPT: &[u8] = b"commonty durable recovery receipt v1\0";
const ASSIGNMENT: &[u8] = b"commonty pinned recovery homes v1\0";
const CERTIFICATE: &[u8] = b"commonty recovery admission certificate v1\0";

fn message<T: Serialize>(domain: &[u8], value: &T) -> Result<Vec<u8>, Error> {
    let mut out=domain.to_vec();
    out.extend(serde_json::to_vec(value).map_err(|_|Error::Corrupt("recovery certificate encoding"))?);
    Ok(out)
}
fn signature(key:&[u8;32], message:&[u8], sig:&[u8])->bool {
    let Ok(sig)=<[u8;64]>::try_from(sig) else{return false};
    keys::verify(key,message,&sig)
}

/// A pin sequence a callback replays from the start on each call.
pub type ReplayPins<'a>=&'a mut dyn FnMut(&mut dyn FnMut((String,[u8;32]))->Result<(),Error>)->Result<(),Error>;
pub fn manifest(dependencies:&[(String,[u8;32])])->[u8;32] {
    *blake3::hash(&serde_json::to_vec(dependencies).expect("strings and fixed byte arrays serialize")).as_bytes()
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub schema:u32,
    pub owner:[u8;32],
    pub commit:[u8;32],
    pub authority:[u8;32],
    pub assignment_epoch:u64,
    pub dependencies:Vec<(String,[u8;32])>,
    /// Pins too many to stay inline. `manifest` still hashes the complete
    /// sorted list; certificate verification streams and rehashes it.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub dependency_list:Option<ListRef>,
    pub manifest:[u8;32],
    pub signature:Vec<u8>,
}

impl Receipt {
    pub fn issue(owner:[u8;32],commit:[u8;32],assignment_epoch:u64,mut dependencies:Vec<(String,[u8;32])>,key:&SigningKey)->Result<Self,Error> {
        dependencies.sort(); dependencies.dedup();
        let manifest=manifest(&dependencies);
        // Deterministic chunks: the committing client recreates them from the
        // pins it sent and stores them beside the certificate.
        let dependency_list=if recovery_list::fits_inline(&dependencies){None}else{Some(recovery_list::split(&dependencies,&mut |_,_|Ok(()))?)};
        if dependency_list.is_some(){dependencies=Vec::new();}
        let mut receipt=Self{schema:1,owner,commit,authority:key.public(),assignment_epoch,manifest,dependencies,dependency_list,signature:Vec::new()};
        receipt.signature=key.sign(&message(RECEIPT,&receipt)?).to_vec();
        Ok(receipt)
    }
    /// The same receipt from a sorted, deduplicated pin sequence that `pins`
    /// replays from the start on each call (twice at most), never held whole.
    pub fn issue_streamed(owner:[u8;32],commit:[u8;32],assignment_epoch:u64,pins:ReplayPins<'_>,key:&SigningKey)->Result<Self,Error> {
        let limit=recovery_list::inline_limit();
        let mut hash=blake3::Hasher::new();hash.update(b"[");
        let (mut inline,mut bytes,mut first,mut last,mut total)=(Some(Vec::new()),1usize,true,None::<(String,[u8;32])>,0usize);
        pins(&mut |pin|{
            if last.as_ref().is_some_and(|l|*l>=pin){return Err(Error::Corrupt("receipt pins out of order"));}
            let json=serde_json::to_vec(&pin).map_err(|_|Error::Corrupt("recovery receipt pin"))?;
            if !first{hash.update(b",");}hash.update(&json);
            total=total.saturating_add(json.len());bytes=bytes.saturating_add(json.len()+usize::from(!first));first=false;
            if bytes+1>limit{inline=None;}else if let Some(v)=inline.as_mut(){v.push(pin.clone());}
            last=Some(pin);Ok(())
        })?;
        hash.update(b"]");let manifest=*hash.finalize().as_bytes();
        let (dependencies,dependency_list)=match inline {
            Some(v)=>(v,None),
            None=>{let mut sink=|_:&str,_:&[u8]|Ok(());let mut splitter=recovery_list::Splitter::new(total,&mut sink);pins(&mut |pin|splitter.push(&pin))?;(Vec::new(),Some(splitter.finish()?))},
        };
        let mut receipt=Self{schema:1,owner,commit,authority:key.public(),assignment_epoch,manifest,dependencies,dependency_list,signature:Vec::new()};
        receipt.signature=key.sign(&message(RECEIPT,&receipt)?).to_vec();
        Ok(receipt)
    }
    /// Signature and inline pins. A chunked pin list is checked against
    /// `manifest` only while a certificate streams it.
    pub fn verify(&self)->bool {
        let mut unsigned=self.clone();unsigned.signature.clear();
        let pins=match &self.dependency_list {
            Some(_)=>self.dependencies.is_empty(),
            None=>self.dependencies.windows(2).all(|p|p[0]<p[1])
                && self.dependencies.iter().map(|d|&d.0).collect::<BTreeSet<_>>().len()==self.dependencies.len()
                && self.manifest==manifest(&self.dependencies),
        };
        self.schema==1 && pins && message(RECEIPT,&unsigned).is_ok_and(|m|signature(&self.authority,&m,&self.signature))
    }
    /// The complete sorted pin list, inline or chunked.
    pub fn dependency_items<'a>(&'a self,fetch:Fetch<'a>)->Result<Items<'a,(String,[u8;32])>,Error> {
        Items::of(&self.dependencies,self.dependency_list.as_ref(),fetch)
    }
}

/// One receipt's pins, read once in name order: membership by merge, while
/// a chunked list is checked for order and rehashed against its manifest.
struct Pinned<'a> {
    items:Items<'a,(String,[u8;32])>,
    peek:Option<(String,[u8;32])>,
    hash:Option<(blake3::Hasher,bool)>,
}
impl<'a> Pinned<'a> {
    fn new(receipt:&'a Receipt,fetch:Fetch<'a>)->Result<Self,Error> {
        let hash=receipt.dependency_list.as_ref().map(|_|{let mut h=blake3::Hasher::new();h.update(b"[");(h,true)});
        let mut pinned=Self{items:receipt.dependency_items(fetch)?,peek:None,hash};pinned.advance()?;Ok(pinned)
    }
    fn advance(&mut self)->Result<(),Error> {
        let next=self.items.read()?;
        if let (Some(item),Some((hash,first)))=(&next,&mut self.hash) {
            if self.peek.as_ref().is_some_and(|old|old.0>=item.0) {return Err(Error::Tampered("unordered recovery receipt pins"));}
            if !*first {hash.update(b",");}
            hash.update(&serde_json::to_vec(item).map_err(|_|Error::Corrupt("recovery receipt pin"))?);*first=false;
        }
        self.peek=next;Ok(())
    }
    fn contains(&mut self,want:&(String,[u8;32]))->Result<bool,Error> {
        while let Some(pin)=&self.peek {
            if pin.0<want.0 {self.advance()?;} else {return Ok(pin==want);}
        }
        Ok(false)
    }
    fn finish(mut self,manifest:&[u8;32])->Result<(),Error> {
        while self.peek.is_some() {self.advance()?;}
        if let Some((mut hash,_))=self.hash {hash.update(b"]");if hash.finalize().as_bytes()!=manifest {return Err(Error::Tampered("recovery receipt pins differ from their manifest"));}}
        Ok(())
    }
}

/// Whether every group of `prior` is in `current`. Chunked lists are merged
/// in bundle order; an unordered chunked list is never a subset.
pub fn requirements_subset(prior:&crate::recovery::Envelope,current:&[RequiredGroup],current_list:Option<&ListRef>,fetch:Fetch)->Result<bool,Error> {
    if prior.requirement_list.is_none() && current_list.is_none() {return Ok(prior.requirements.iter().all(|group|current.contains(group)));}
    let mut old=prior.requirement_items(fetch)?;let mut new=Items::of(current,current_list,fetch)?;
    let (mut last_old,mut last_new):(Option<[u8;32]>,Option<[u8;32]>)=(None,None);
    let mut have=new.read()?;
    while let Some(want)=old.read()? {
        if last_old.is_some_and(|l|l>=want.bundle){return Ok(false);}last_old=Some(want.bundle);
        loop {
            let Some(group)=&have else{return Ok(false)};
            if last_new.is_some_and(|l|l>group.bundle){return Ok(false);}last_new=Some(group.bundle);
            if group.bundle<want.bundle {have=new.read()?;continue;}
            if group.bundle>want.bundle || *group!=want {return Ok(false);}
            break;
        }
    }
    Ok(true)
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub authority:[u8;32],
    pub place:u64,
    pub home:u64,
    pub region:u64,
}

impl Binding {
    /// The same authority at the same place, whatever its home is called
    pub fn same_box(&self,other:&Binding)->bool {self.authority==other.authority && self.place==other.place}
}

/// The boxes that witness an account's best-effort saves, and by it that it was
/// never protected: at most `MOST`. A save counts once a majority holds it,
/// and protection begins once a majority has witnessed it for good, so the two
/// meet in a box and a device that was away cannot go back to best effort.
/// Another set takes the next number, and until a save stood under it also
/// needs a majority of each set it may replace (`before`). So two sets made at
/// once are never both in force, and one box lost for good stops nothing.
#[derive(Clone,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
pub struct Anchors {
    pub generation:u64,
    pub set:Vec<Binding>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub before:Vec<(u64,Vec<Binding>)>,
}

fn same_boxes(a:&[Binding],b:&[Binding])->bool {
    a.len()==b.len() && a.iter().all(|x|b.iter().any(|y|x.same_box(y)))
}

impl Anchors {
    pub const MOST:usize=3;
    pub fn first(set:&[Binding])->Self {Self{generation:0,set:set.to_vec(),before:vec![]}}
    pub fn same_set(&self,other:&Self)->bool {self.generation==other.generation && same_boxes(&self.set,&other.set)}
    /// A majority of the set, and of each it may replace.
    pub fn quorum(&self,has:impl Fn(&Binding)->bool)->bool {
        let most=|set:&[Binding]|set.iter().filter(|b|has(b)).count()>set.len()/2;
        most(&self.set) && self.before.iter().all(|(_,set)|most(set))
    }
    /// The set an account's commits stand under, as far as `all` shows: the
    /// newest. Two of one number, made at once by two devices, are both
    /// replaced by the next.
    pub fn newest(all:impl Iterator<Item=Self>)->Option<Self> {
        let all:Vec<Self>=all.filter(|a|!a.set.is_empty()).collect();
        let newest=all.iter().map(|a|a.generation).max()?;
        let mut sets:Vec<Self>=Vec::new();
        for a in all.into_iter().filter(|a|a.generation==newest) {
            match sets.iter_mut().find(|s|s.same_set(&a)) {
                // named with nothing before it, it was seen to stand
                Some(s)=>if a.before.is_empty() {s.before.clear();},
                None=>sets.push(a),
            }
        }
        sets.sort_by_key(|a|a.set.iter().map(|b|b.authority).min());
        let set=sets.first()?.set.clone();
        if sets.len()==1 {sets.pop()} else {Some(Self::replacing(&sets,set))}
    }
    pub fn next(&self,set:Vec<Binding>)->Self {Self::replacing(std::slice::from_ref(self),set)}
    fn replacing(sets:&[Self],set:Vec<Binding>)->Self {
        let mut before:Vec<(u64,Vec<Binding>)>=Vec::new();
        for a in sets {
            for one in std::iter::once((a.generation,a.set.clone())).chain(a.before.iter().cloned()) {if !before.contains(&one) {before.push(one);}}
        }
        Self{generation:sets.iter().map(|a|a.generation).max().unwrap_or(0)+1,set,before}
    }
    /// Whether a box that knows `held` takes a commit under this set.
    pub fn follows(&self,held:&Self)->bool {
        if self.generation<=held.generation {return self.same_set(held);}
        self.before.iter().all(|(generation,_)|*generation>held.generation)
            || self.before.iter().any(|(generation,set)|*generation==held.generation && same_boxes(set,&held.set))
    }
    /// Whether an obligation under `old` may pass to a commit under this set.
    pub fn succeeds(&self,old:&Self)->bool {self.generation>old.generation || self.same_set(old)}
    pub fn sound(&self)->bool {
        let distinct=|set:&[Binding]|set.iter().all(|b|b.home!=0)
            && set.iter().map(|b|b.authority).collect::<BTreeSet<_>>().len()==set.len()
            && set.iter().map(|b|b.place).collect::<BTreeSet<_>>().len()==set.len();
        self.set.len()<=Self::MOST && distinct(&self.set) && self.before.len()<=16
            && self.before.iter().all(|(generation,set)|*generation<self.generation && !set.is_empty() && set.len()<=Self::MOST && distinct(set))
    }
}

/// Where an authority keeps the newest assignment it admitted
pub const ASSIGNMENT_NAME: &str = "recovery/assignment";

/// The homes `old` held together stay one home (docs/design/storage-retention-protocol.md,
/// The home assignment): `homes` are (place, home) as learned now, 0 unknown
pub fn keep_together(old:&[Binding],homes:&mut [(u64,u64)]) {
    let now:BTreeMap<u64,u64>=homes.iter().copied().filter(|h|h.1!=0).collect();
    let mut one:BTreeMap<u64,u64>=BTreeMap::new();
    fn root(one:&BTreeMap<u64,u64>,mut h:u64)->u64 {while let Some(&up)=one.get(&h){h=up;}h}
    let mut first:BTreeMap<u64,u64>=BTreeMap::new();
    for b in old {
        let Some(&home)=now.get(&b.place) else {continue};
        let mine=*first.entry(b.home).or_insert(home);
        let (a,c)=(root(&one,mine),root(&one,home));
        if a!=c {one.insert(a.max(c),a.min(c));}
    }
    for h in homes.iter_mut() {if h.1!=0 {h.1=root(&one,h.1);}}
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub epoch:u64,
    pub account:Vec<u8>,
    pub bindings:Vec<Binding>,
    pub signer:[u8;32],
    pub signature:Vec<u8>,
}

impl Assignment {
    pub fn issue(epoch:u64,account:&Account,mut bindings:Vec<Binding>,key:&dyn KeySigner)->Result<Self,Error> {
        bindings.sort_by_key(|b|b.authority);
        let mut value=Self{epoch,account:account.encode(),bindings,signer:key.public(),signature:Vec::new()};
        value.signature=key.sign(&message(ASSIGNMENT,&value)?).to_vec();
        value.verify(account.owner)?;
        Ok(value)
    }
    pub fn verify(&self,owner:[u8;32])->Result<(),Error> {
        let account=Account::decode(&self.account)?;
        let mut unsigned=self.clone();unsigned.signature.clear();
        if self.epoch==0 || account.owner!=owner || !account.valid() || !account.signers().accepts(&self.signer)
            || !signature(&self.signer,&message(ASSIGNMENT,&unsigned)?,&self.signature)
            || self.bindings.iter().any(|b|b.home==0)
            || self.bindings.iter().map(|b|b.authority).collect::<BTreeSet<_>>().len()!=self.bindings.len()
            || self.bindings.iter().map(|b|b.place).collect::<BTreeSet<_>>().len()!=self.bindings.len() {
            return Err(Error::Tampered("pinned recovery home assignment"));
        }
        Ok(())
    }
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    pub index:u64,
    pub authority:[u8;32],
    pub digest:[u8;32],
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub bundle:[u8;32],
    pub k:u32,
    pub m:u32,
    pub pieces:Vec<Piece>,
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct RequiredGroup {
    pub bundle:[u8;32],
    pub k:u32,
    pub m:u32,
    pub digests:Vec<[u8;32]>,
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Certificate {
    pub schema:u32,
    #[serde(default="protected_default")]
    pub protected:bool,
    #[serde(default,skip_serializing_if="is_false")]
    pub upgrade:bool,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub protection_witnesses:Vec<ProtectionLatchReceipt>,
    pub owner:[u8;32],
    pub commit:[u8;32],
    pub assignment:Assignment,
    pub requirements:Vec<RequiredGroup>,
    pub groups:Vec<Group>,
    pub receipts:Vec<Receipt>,
    /// The envelope's chunked requirements, when it has them.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub requirement_list:Option<ListRef>,
    /// Placement groups too many to stay inline, in strictly increasing bundle order.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub group_list:Option<ListRef>,
    pub signer:[u8;32],
    pub signature:Vec<u8>,
}

fn protected_default()->bool {true}
fn is_false(value:&bool)->bool{!*value}

impl Certificate {
    pub fn issue(owner:[u8;32],commit:[u8;32],assignment:Assignment,requirements:Vec<RequiredGroup>,groups:Vec<Group>,receipts:Vec<Receipt>,key:&dyn KeySigner)->Result<Self,Error> {
        Self::issue_mode(true,owner,commit,assignment,requirements,groups,receipts,key)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn issue_mode(protected:bool,owner:[u8;32],commit:[u8;32],assignment:Assignment,requirements:Vec<RequiredGroup>,groups:Vec<Group>,receipts:Vec<Receipt>,key:&dyn KeySigner)->Result<Self,Error> {
        Self::issue_mode_with(protected,owner,commit,assignment,requirements,groups,receipts,key,&recovery_list::no_chunks)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn issue_mode_with(protected:bool,owner:[u8;32],commit:[u8;32],assignment:Assignment,requirements:Vec<RequiredGroup>,groups:Vec<Group>,receipts:Vec<Receipt>,key:&dyn KeySigner,fetch:Fetch)->Result<Self,Error> {
        let mut value=Self{schema:1,protected,upgrade:false,protection_witnesses:vec![],owner,commit,assignment,requirements,groups,receipts,requirement_list:None,group_list:None,signer:key.public(),signature:Vec::new()};
        value.signature=key.sign(&message(CERTIFICATE,&value)?).to_vec();
        value.verify_with(fetch,&[])?;
        Ok(value)
    }
    /// Move long requirement and group lists out of the certificate. The
    /// requirements become the envelope's own chunked list.
    pub fn externalize(&mut self,envelope_list:Option<&ListRef>,sink:recovery_list::Sink)->Result<(),Error> {
        if let Some(list)=envelope_list {self.requirements=Vec::new();self.requirement_list=Some(list.clone());}
        if !recovery_list::fits_inline(&self.groups) {
            self.groups.sort_by_key(|g|g.bundle);
            self.group_list=Some(recovery_list::split(&self.groups,sink)?);self.groups=Vec::new();
        }
        Ok(())
    }

    pub fn verify(&self)->Result<(),Error> {self.verify_with(&recovery_list::no_chunks,&[])}

    /// `everywhere` names pins every receipt must hold (the envelope's metadata).
    pub fn verify_with(&self,fetch:Fetch,everywhere:&[(String,[u8;32])])->Result<(),Error> {
        self.assignment.verify(self.owner)?;
        let account=Account::decode(&self.assignment.account)?;
        let mut unsigned=self.clone();unsigned.signature.clear();
        if self.schema!=1 || !account.signers().accepts(&self.signer)
            || !signature(&self.signer,&message(CERTIFICATE,&unsigned)?,&self.signature) {
            return Err(Error::Tampered("recovery admission certificate signature"));
        }
        let bindings:BTreeMap<_,_>=self.assignment.bindings.iter().map(|b|(b.authority,b)).collect();
        let receipts:BTreeMap<_,_>=self.receipts.iter().map(|r|(r.authority,r)).collect();
        if receipts.len()!=self.receipts.len() {return Err(Error::Tampered("duplicate recovery authority receipt"));}
        let mut homes=BTreeSet::new();
        for receipt in &self.receipts {
            let binding=bindings.get(&receipt.authority).ok_or(Error::Tampered("unassigned retention authority"))?;
            if !receipt.verify() || receipt.owner!=self.owner || receipt.commit!=self.commit
                || receipt.assignment_epoch!=self.assignment.epoch {return Err(Error::Tampered("replayed or invalid recovery receipt"));}
            homes.insert(binding.home);
        }
        if homes.len()<if self.protected {2}else{1} {return Err(Error::Refused("recovery metadata cannot survive a home loss".into()));}
        let places:Vec<_>=self.assignment.bindings.iter().map(|b|Place{id:b.place,home:b.home,region:b.region,box_id:b.place,free:0,up:true}).collect();
        if self.requirement_list.is_some() || self.group_list.is_some() || self.receipts.iter().any(|r|r.dependency_list.is_some()) {
            return self.verify_streaming(fetch,everywhere,&bindings,&places);
        }
        if self.receipts.iter().any(|receipt|everywhere.iter().any(|part|!receipt.dependencies.contains(part))) {
            return Err(Error::Tampered("recovery metadata chunks not pinned by every metadata holder"));
        }
        let mut bundles=BTreeSet::new();
        let required:BTreeMap<_,_>=self.requirements.iter().map(|r|(r.bundle,r)).collect();
        if required.len()!=self.requirements.len() || self.groups.len()!=required.len() {
            return Err(Error::Tampered("missing or duplicate required recovery group"));
        }
        for group in &self.groups {
            if !bundles.insert(group.bundle) {return Err(Error::Tampered("duplicate dependency group"));}
            let requirement=required.get(&group.bundle).ok_or(Error::Tampered("unexpected recovery group"))?;
            if requirement.k!=group.k || requirement.m!=group.m
                || requirement.digests.len()!=group.k as usize+group.m as usize {
                return Err(Error::Tampered("recovery group changed encoding"));
            }
            let mut holders=Vec::new();
            for piece in &group.pieces {
                if piece.index>=group.k as u64+group.m as u64 {return Err(Error::Tampered("recovery piece index"));}
                if requirement.digests[piece.index as usize]!=piece.digest {return Err(Error::Tampered("recovery piece differs from immutable dependency manifest"));}
                let receipt=receipts.get(&piece.authority).ok_or(Error::Tampered("piece has no durable admission receipt"))?;
                let name=piece_name(&group.bundle,group.k,group.m,piece.index as u32);
                if !receipt.dependencies.contains(&(name,piece.digest)) {return Err(Error::Tampered("piece not pinned by receipt"));}
                holders.push(Holder{piece:piece.index,place:bindings[&piece.authority].place,gen:0});
            }
            if !(if self.protected {survives_home_loss(&holders,&places,group.k as u64,group.m as u64)}else{commonty_storage_core::durable::rebuildable(&holders,group.k as u64,group.m as u64,&[])}) {
                return Err(Error::Refused("recovery dependency group cannot survive a home loss".into()));
            }
        }
        Ok(())
    }

    /// One pass over groups and requirements in bundle order, each receipt's
    /// pins merged alongside: memory is one chunk per list, not the lists.
    fn verify_streaming(&self,fetch:Fetch,everywhere:&[(String,[u8;32])],bindings:&BTreeMap<[u8;32],&Binding>,places:&[Place])->Result<(),Error> {
        let mut required=Items::of(&self.requirements,self.requirement_list.as_ref(),fetch)?;
        let mut groups=Items::of(&self.groups,self.group_list.as_ref(),fetch)?;
        let mut pinned=BTreeMap::new();
        for receipt in &self.receipts {pinned.insert(receipt.authority,(Pinned::new(receipt,fetch)?,&receipt.manifest));}
        let mut last:Option<[u8;32]>=None;
        while let Some(group)=groups.read()? {
            if last.is_some_and(|l|l>=group.bundle) {return Err(Error::Tampered("duplicate or unordered dependency group"));}
            last=Some(group.bundle);
            let requirement=required.read()?.ok_or(Error::Tampered("missing or duplicate required recovery group"))?;
            if requirement.bundle!=group.bundle {return Err(Error::Tampered("missing or duplicate required recovery group"));}
            if requirement.k!=group.k || requirement.m!=group.m
                || requirement.digests.len()!=group.k as usize+group.m as usize {
                return Err(Error::Tampered("recovery group changed encoding"));
            }
            let mut wants:BTreeMap<[u8;32],Vec<(String,[u8;32])>>=BTreeMap::new();
            let mut holders=Vec::new();
            for piece in &group.pieces {
                if piece.index>=group.k as u64+group.m as u64 {return Err(Error::Tampered("recovery piece index"));}
                if requirement.digests[piece.index as usize]!=piece.digest {return Err(Error::Tampered("recovery piece differs from immutable dependency manifest"));}
                if !pinned.contains_key(&piece.authority) {return Err(Error::Tampered("piece has no durable admission receipt"));}
                wants.entry(piece.authority).or_default().push((piece_name(&group.bundle,group.k,group.m,piece.index as u32),piece.digest));
                holders.push(Holder{piece:piece.index,place:bindings[&piece.authority].place,gen:0});
            }
            for (authority,mut want) in wants {
                want.sort();
                let (pins,_)=pinned.get_mut(&authority).expect("checked above");
                for one in &want {if !pins.contains(one)? {return Err(Error::Tampered("piece not pinned by receipt"));}}
            }
            if !(if self.protected {survives_home_loss(&holders,places,group.k as u64,group.m as u64)}else{commonty_storage_core::durable::rebuildable(&holders,group.k as u64,group.m as u64,&[])}) {
                return Err(Error::Refused("recovery dependency group cannot survive a home loss".into()));
            }
        }
        if required.read()?.is_some() {return Err(Error::Tampered("missing or duplicate required recovery group"));}
        let mut everywhere=everywhere.to_vec();everywhere.sort();
        for (_,(mut pins,manifest)) in pinned {
            for one in &everywhere {if !pins.contains(one)? {return Err(Error::Tampered("recovery metadata chunks not pinned by every metadata holder"));}}
            pins.finish(manifest)?;
        }
        Ok(())
    }

    pub fn sign(&mut self,key:&dyn KeySigner)->Result<(),Error>{self.sign_with(key,&recovery_list::no_chunks)}
    pub fn sign_with(&mut self,key:&dyn KeySigner,fetch:Fetch)->Result<(),Error>{
        self.signer=key.public();self.signature.clear();
        self.signature=key.sign(&message(CERTIFICATE,self)?).to_vec();self.verify_with(fetch,&[])
    }

    pub fn verify_placement_for_envelope(&self,bytes:&[u8])->Result<(),Error> {self.verify_placement_for_envelope_with(bytes,&recovery_list::no_chunks)}
    pub fn verify_placement_for_envelope_with(&self,bytes:&[u8],fetch:Fetch)->Result<(),Error> {
        if self.upgrade && !self.protected{return Err(Error::Tampered("unprotected upgrade certificate"));}
        let (envelope,account)=crate::recovery::Envelope::parse(bytes)?;
        if self.commit!=*blake3::hash(bytes).as_bytes() || self.owner!=account.owner
            || self.requirements!=envelope.requirements || self.requirement_list!=envelope.requirement_list || self.protected!=envelope.protected {
            return Err(Error::Tampered("certificate not bound to complete immutable recovery envelope"));
        }
        self.verify_with(fetch,&envelope.metadata_dependencies())?;
        if !envelope.protected && !envelope.anchors().quorum(|anchor|
            self.assignment.bindings.iter().any(|b|b.same_box(anchor)) && self.receipts.iter().any(|r|r.authority==anchor.authority)) {
            return Err(Error::Refused("best-effort admission requires most of the pinned bootstrap authorities".into()));
        }
        Ok(())
    }

    pub fn verify_for_envelope(&self,bytes:&[u8])->Result<(),Error>{self.verify_for_envelope_with(bytes,&recovery_list::no_chunks)}
    pub fn verify_for_envelope_with(&self,bytes:&[u8],fetch:Fetch)->Result<(),Error>{
        if self.upgrade{return Err(Error::Refused("prepared recovery is not final admission".into()));}
        self.verify_placement_for_envelope_with(bytes,fetch)?;
        let (e,account)=crate::recovery::Envelope::parse(bytes)?;
        let namespace=format!("o/{}",hex::encode(account.owner));
        if e.protected && !e.bootstrap_anchors.is_empty() && !e.anchors().quorum(|anchor|e.protection_witnesses.iter().chain(&self.protection_witnesses).any(|proof|
            proof.authority==anchor.authority && proof.verify(&namespace).is_ok())) {
            return Err(Error::Refused("protection transition lacks a bootstrap authority latch witness".into()));
        }
        Ok(())
    }

    /// Verify one candidate once; upgrade inventory retains only exact ciphertext identities.
    pub fn placement_covered_digests(&self,bytes:&[u8])->Result<Vec<[u8;32]>,Error>{self.placement_covered_digests_with(bytes,&recovery_list::no_chunks)}
    pub fn placement_covered_digests_with(&self,bytes:&[u8],fetch:Fetch)->Result<Vec<[u8;32]>,Error>{
        if !self.protected{return Ok(vec![]);}self.verify_placement_for_envelope_with(bytes,fetch)?;
        let(candidate,account)=crate::recovery::Envelope::parse(bytes)?;let mut out=vec![*blake3::hash(bytes).as_bytes()];
        for old in &candidate.retained_envelopes{if self.placement_covers_parsed(&candidate,&account.owner,old,fetch){out.push(*blake3::hash(old).as_bytes());}}Ok(out)
    }
    fn placement_covers_parsed(&self,candidate:&crate::recovery::Envelope,owner:&[u8;32],old:&[u8],fetch:Fetch)->bool{
        let Ok((prior,old_account))=crate::recovery::Envelope::parse(old)else{return false};
        *owner==old_account.owner && candidate.sequence>prior.sequence
            && candidate.covers.contains(&crate::recovery::name(old))
            && candidate.anchors().succeeds(&prior.anchors())
            && requirements_subset(&prior,&self.requirements,self.requirement_list.as_ref(),fetch).unwrap_or(false)
    }
    pub fn placement_covers(&self,candidate:&[u8],old:&[u8])->bool{self.placement_covers_with(candidate,old,&recovery_list::no_chunks)}
    pub fn placement_covers_with(&self,candidate:&[u8],old:&[u8],fetch:Fetch)->bool{
        if !self.protected || self.verify_placement_for_envelope_with(candidate,fetch).is_err(){return false;}
        let Ok((candidate,account))=crate::recovery::Envelope::parse(candidate)else{return false};
        candidate.retained_envelopes.iter().any(|bytes|bytes==old) && self.placement_covers_parsed(&candidate,&account.owner,old,fetch)
    }

    pub fn name(&self)->Result<String,Error> {
        let bytes=serde_json::to_vec(self).map_err(|_|Error::Corrupt("recovery certificate encoding"))?;
        Ok(format!("recovery/certificates/{}",blake3::hash(&bytes).to_hex()))
    }
}

/// A permanent authority-owned latch, reusable after that home disappears.
/// This never certifies current bytes: each new commit still needs its own
/// independently verified placement certificate.
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct ProtectionLatchReceipt {
    pub schema:u32,pub namespace:String,pub authority:[u8;32],pub signature:Vec<u8>,
}
impl ProtectionLatchReceipt {
    const DOMAIN:&'static [u8]=b"commonty permanent protection latch v1\0";
    pub fn issue(namespace:&str,key:&SigningKey)->Result<Self,Error>{
        let mut value=Self{schema:1,namespace:namespace.trim_end_matches('/').into(),authority:key.public(),signature:vec![]};
        value.signature=key.sign(&message(Self::DOMAIN,&value)?).to_vec();Ok(value)
    }
    pub fn verify(&self,namespace:&str)->Result<(),Error>{
        let mut unsigned=self.clone();unsigned.signature.clear();
        if self.schema!=1 || self.namespace!=namespace.trim_end_matches('/')
            || !signature(&self.authority,&message(Self::DOMAIN,&unsigned)?,&self.signature){return Err(Error::Tampered("permanent protection latch receipt"));}
        Ok(())
    }
}

#[cfg(test)]
mod streamed_tests {
    use super::*;
    // a receipt signed from a replayed sequence equals one signed from the whole list
    #[test]
    fn a_streamed_receipt_matches_the_whole_list_receipt_inline_and_chunked() {
        let key = SigningKey::from_bytes(&[4; 32]);
        for n in [0u32, 3, 12_000] {
            let pins: Vec<(String, [u8; 32])> = (0..n).map(|i| (format!("pieces/{i:08x}"), *blake3::hash(&i.to_le_bytes()).as_bytes())).collect();
            let whole = Receipt::issue([1; 32], [2; 32], 7, pins.clone(), &key).unwrap();
            let streamed = Receipt::issue_streamed([1; 32], [2; 32], 7, &mut |f| { for p in &pins { f(p.clone())?; } Ok(()) }, &key).unwrap();
            assert_eq!(serde_json::to_vec(&whole).unwrap(), serde_json::to_vec(&streamed).unwrap());
            assert!(streamed.verify());
            assert_eq!(streamed.dependency_list.is_some(), n == 12_000);
        }
        let backwards = Receipt::issue_streamed([1; 32], [2; 32], 7, &mut |f| { f(("b".into(), [0; 32]))?; f(("a".into(), [0; 32])) }, &key);
        assert!(backwards.is_err(), "pins out of order are refused");
    }
}

#[cfg(test)]
mod anchors_tests {
    use super::*;

    fn b(i:usize)->Binding {Binding{authority:[i as u8+1;32],place:i as u64+1,home:1,region:1}}

    // xorshift: the same runs every time
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self,n:usize)->usize {self.0^=self.0<<13;self.0^=self.0>>7;self.0^=self.0<<17;(self.0>>20) as usize%n}
        fn some(&mut self,of:usize,percent:usize)->Vec<usize> {(0..of).filter(|_|self.roll(100)<percent).collect()}
    }

    #[derive(Clone,Default)]
    struct Box {held:Option<Anchors>,records:Vec<Anchors>,latched:bool}

    // Devices that each reach some of the boxes, save, change the set, and
    // one day protect: no save is best effort once protection stands,
    // whoever was away for how long. Returns how the run went.
    fn run(seed:u64)->(usize,bool) {
        const BOXES:usize=6;
        let mut dice=Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15)|1);
        let mut boxes=vec![Box::default();BOXES];
        let first=Anchors::first(&if dice.roll(2)==0 {vec![b(0)]} else {vec![b(0),b(1),b(2)]});
        let mut pins=vec![first;3];
        let (mut protected,mut saves)=(false,0);
        for step in 0..60 {
            let d=dice.roll(pins.len());
            let reach=dice.some(BOXES,65);
            // some save between its look and its commit, or do not list theirs
            let looked:Vec<usize>=reach.iter().copied().filter(|_|dice.roll(2)==0).collect();
            let seen=looked.iter().flat_map(|i|boxes[*i].records.iter().cloned()).collect::<Vec<_>>();
            let mut a=Anchors::newest(std::iter::once(pins[d].clone()).chain(seen)).unwrap();
            let protect=step>20 && dice.roll(6)==0;
            if !protect && dice.roll(3)==0 {
                let mut set=dice.some(BOXES,50);set.truncate(3);
                let next=a.next(set.into_iter().map(b).collect());
                if next.set.len()==3 && next.sound() {a=next;}
            }
            pins[d]=a.clone();
            // the line drops on the way to some of them
            let mut took=Vec::new();
            for i in reach {
                let x=&mut boxes[i];
                if dice.roll(10)==0 || (x.latched && !protect) || x.held.as_ref().is_some_and(|h|!a.follows(h)) {continue;}
                x.held=Some(a.clone());x.records.push(a.clone());took.push(i);
            }
            if protect {
                let latch:Vec<usize>=took.into_iter().filter(|_|dice.roll(10)>0).collect();
                for i in &latch {boxes[*i].latched=true;}
                protected|=a.quorum(|x|latch.iter().any(|i|b(*i).same_box(x)));
            } else if a.quorum(|x|took.iter().any(|i|b(*i).same_box(x))) {
                assert!(!protected,"seed {seed}, step {step}: best effort after protection, under {a:?}");
                saves+=1;
                if dice.roll(4)>0 {pins[d].before.clear();}
            }
        }
        (saves,protected)
    }

    #[test]
    fn no_save_is_best_effort_once_most_witnessed_protection() {
        let runs:Vec<_>=(1..20_000).map(run).collect();
        // the runs do get somewhere
        assert!(runs.iter().filter(|(saves,protected)|*saves>5 && *protected).count()>1_000,"{}",runs.iter().filter(|r|r.1).count());
    }

    #[test]
    fn a_box_lost_for_good_is_replaced_and_two_sets_made_at_once_become_one() {
        let old=Anchors::first(&[b(0),b(1),b(2)]);
        // box 2 gone: two are most, and the next set wins both majorities
        assert!(old.quorum(|x|x.place!=3));assert!(!old.quorum(|x|x.place==1));
        let one=old.next(vec![b(0),b(1),b(3)]);let other=old.next(vec![b(0),b(1),b(4)]);
        assert!(one.follows(&old) && one.quorum(|x|x.place!=3));
        assert!(!one.quorum(|x|x.place==1 || x.place==4),"most of the new set is not most of the old");
        // each took by one box: neither can win, the next can
        assert!(!other.follows(&one) && !one.follows(&other));
        let both=Anchors::newest([one.clone(),other.clone(),old.clone()].into_iter()).unwrap();
        assert_eq!(both.generation,2);
        assert!(both.follows(&one) && both.follows(&other) && both.sound());
        assert!(both.quorum(|x|x.place<=2));
        // one nobody told of the other is refused where the other is known
        assert!(!one.next(vec![b(0),b(1),b(5)]).follows(&other));
        assert!(!old.follows(&one),"no way back");
    }
}
