//! Protected client blind-token wallet. Persist every prepared batch before
//! minting and every reservation together with the reduced wallet before use.
//! Named monthly minting is independent of anonymous job submission.
use crate::{Users, Speaker};
use commonty_accounts_core::{log::Key, quota as rules};
use commonty_accounts_worker::{quota as q, fleet, service::check_log};
use rand_core::{RngCore, OsRng};
use serde::{Serialize, Deserialize};
use zeroize::{Zeroize, Zeroizing};

#[derive(Serialize, Deserialize)]
struct Opening { serial: Key, randomizer: Key, message: Vec<u8>, secret: Vec<u8> }
impl Drop for Opening { fn drop(&mut self) { self.serial.zeroize();self.randomizer.zeroize();self.message.zeroize();self.secret.zeroize(); } }
#[derive(Serialize, Deserialize)]
pub struct PreparedMint { period:u64, public:String, sequence:u64, openings:Vec<Opening> }
#[derive(Serialize, Deserialize)]
pub struct Wallet { pub period:u64, public:String, tokens:Vec<q::Token>, #[serde(default)] seen:Vec<Key> }
#[derive(Clone, Serialize, Deserialize)]
pub struct Reservation { pub bucket:Key, pub period:u64, pub minutes:u64, pub tokens:Vec<q::Token> }
#[derive(Deserialize)]
struct Keys { schedules:Vec<q::Schedule>, names_count:u64, period:u64, next_sequence:std::collections::BTreeMap<String,u64> }
impl PreparedMint {
    pub fn protected_bytes(&self)->Result<Zeroizing<Vec<u8>>,String> { serde_json::to_vec(self).map(Zeroizing::new).map_err(|e|e.to_string()) }
    pub fn from_protected(bytes:&[u8])->Result<Self,String> { serde_json::from_slice(bytes).map_err(|_|"invalid protected mint batch".into()) }
}
impl Wallet {
    pub fn protected_bytes(&self)->Result<Zeroizing<Vec<u8>>,String> { serde_json::to_vec(self).map(Zeroizing::new).map_err(|e|e.to_string()) }
    pub fn from_protected(bytes:&[u8])->Result<Self,String> { serde_json::from_slice(bytes).map_err(|_|"invalid protected quota wallet".into()) }
    pub fn available(&self)->usize {self.tokens.len()}
    pub fn reserve(&mut self, minutes:u64)->Result<Reservation,String> {
        let count=usize::try_from(minutes).map_err(|_|"quota count")?;
        if count==0 || count>self.tokens.len() || count>1000 {return Err("not enough prefetched runner-minute tokens".into());}
        let mut bucket=[0;32];OsRng.fill_bytes(&mut bucket);
        let mut tokens=self.tokens.drain(..count).collect::<Vec<_>>();tokens.sort_by_key(|t|t.serial);
        Ok(Reservation {bucket,period:self.period,minutes,tokens})
    }
    /// Retrying a completed batch is harmless: exact serials are deduplicated.
    pub fn finish(&mut self, fleet:&Key, prepared:&PreparedMint, answer:&q::MintReply)->Result<(),String> {
        if self.period!=prepared.period || self.public!=prepared.public || answer.signatures.len()!=prepared.openings.len() {return Err("mint response differs from saved batch".into());}
        let public=q::public_key(&self.public)?;let mut accepted=Vec::new();
        for (o,encoded) in prepared.openings.iter().zip(&answer.signatures) {
            if encoded.len()!=768 {return Err("blind signature length".into());}
            let blind=q::BlindingResult {blind_message:q::BlindMessage(o.message.clone()),secret:q::BlindSecret(o.secret.clone()),msg_randomizer:Some(blind_rsa_randomizer(o.randomizer))};
            let sig=public.finalize(&q::BlindSignature(hex::decode(encoded).map_err(|_|"blind signature encoding")?),&blind,q::token_bytes(fleet,self.period,&o.serial)).map_err(|_|"issuer returned an invalid blind signature")?;
            accepted.push(q::Token {serial:o.serial,randomizer:o.randomizer,signature:hex::encode(sig.0)});
        }
        for token in accepted {if !self.seen.contains(&token.serial) {self.seen.push(token.serial);self.tokens.push(token);}}
        Ok(())
    }
}
// Construct through the protocol module so this client and the Worker share
// exactly the pinned RFC9474 implementation, without a second crypto version.
fn blind_rsa_randomizer(bytes:Key)->q::Randomizer {q::Randomizer(bytes)}
impl Users {
    fn quota_keys(&self)->Result<Keys,String> {
        self.state()?;
        let keys:Keys=serde_json::from_value(self.raw("POST","/v1/fleet/quota/keys",b"{}")?).map_err(|_|"invalid quota schedule")?;
        let clock=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_|"quota clock invalid")?.as_secs();
        if rules::month(clock)!=Some(keys.period) {return Err("quota issuer month differs from the local UTC calendar".into());}
        let records=self.records();
        if keys.names_count!=records.len() as u64 {return Err("accounts changed; refresh quota schedule".into());}
        let mut periods=std::collections::BTreeSet::new();let mut public=std::collections::BTreeSet::new();
        for schedule in &keys.schedules {
            let count=usize::try_from(schedule.command.names_count).map_err(|_|"quota schedule log position")?;
            if count>records.len() {return Err("quota schedule is ahead of checked history".into());}
            let state=check_log(self.owner(),self.admins(),&records[..count]).map_err(|e|e.message())?;
            fleet::verify_admin(&state,&schedule.command,&self.owner(),count as u64,&q::schedule_scope(&self.owner(),&schedule.keys),schedule.command.issued_at,0)?;
            if schedule.keys.is_empty() || schedule.keys.len()>12 {return Err("invalid common quota schedule size".into());}
            for key in &schedule.keys {q::public_key(&key.public)?;if !periods.insert(key.period) || !public.insert(key.public.clone()) {return Err("quota keys are duplicated or reused across months".into());}}
        }
        Ok(keys)
    }
    pub fn quota_wallet(&self)->Result<Wallet,String> {
        let keys=self.quota_keys()?;
        let public=keys.schedules.iter().flat_map(|s|&s.keys).find(|k|k.period==keys.period).ok_or("monthly quota key unavailable; own-hardware jobs remain available")?.public.clone();
        Ok(Wallet {period:keys.period,public,tokens:vec![],seen:vec![]})
    }
    pub fn prepare_quota_mint(&self, account:&Key, by:&dyn Speaker, wallet:&Wallet, count:u64)->Result<PreparedMint,String> {
        if count==0 || count>32 {return Err("mint batches contain one to thirty-two minute tokens".into());}
        let keys=self.quota_keys()?;
        if keys.period!=wallet.period || !keys.schedules.iter().flat_map(|s|&s.keys).any(|k|k.period==wallet.period && k.public==wallet.public) {return Err("wallet key does not match current common signed key".into());}
        let now=self.info()?["now"].as_u64().ok_or("quota clock unavailable")?;
        let mut request=q::MintRequest {account:*account,by:by.public(),period:wallet.period,sequence:0,blinded:vec![],issued_at:now,expires_at:now.checked_add(30).ok_or("clock overflow")?,signature:String::new()};
        request.signature=hex::encode(by.sign(&q::mint_bytes(&self.owner(),&request)));
        let status=self.raw("POST","/v1/fleet/quota/status",&serde_json::to_vec(&request).map_err(|e|e.to_string())?)?;
        let sequence=status["sequence"].as_u64().and_then(|s|s.checked_add(1)).ok_or("quota sequence unavailable")?;
        let issued=status["issued"].as_u64().ok_or("quota issued count unavailable")?;
        if issued.checked_add(count).is_none_or(|n|n>rules::MONTHLY_MINUTES) {return Err("monthly runner-minute allowance exhausted".into());}
        let public=q::public_key(&wallet.public)?;let mut openings=Vec::new();
        for _ in 0..count {
            let mut serial=[0;32];OsRng.fill_bytes(&mut serial);
            let blind=public.blind(&mut q::DefaultRng,q::token_bytes(&self.owner(),wallet.period,&serial)).map_err(|_|"cannot blind quota token")?;
            openings.push(Opening {serial,randomizer:blind.msg_randomizer.ok_or("quota randomizer absent")?.0,message:blind.blind_message.0,secret:blind.secret.0});
        }
        Ok(PreparedMint {period:wallet.period,public:wallet.public.clone(),sequence,openings})
    }
    pub fn mint_quota(&self,account:&Key,by:&dyn Speaker,prepared:&PreparedMint)->Result<q::MintReply,String> {
        let now=self.info()?["now"].as_u64().ok_or("quota clock unavailable")?;
        let mut request=q::MintRequest {account:*account,by:by.public(),period:prepared.period,sequence:prepared.sequence,blinded:prepared.openings.iter().map(|o|hex::encode(&o.message)).collect(),issued_at:now,expires_at:now.checked_add(30).ok_or("clock overflow")?,signature:String::new()};
        request.signature=hex::encode(by.sign(&q::mint_bytes(&self.owner(),&request)));
        serde_json::from_value(self.raw("POST","/v1/fleet/quota/mint",&serde_json::to_vec(&request).map_err(|e|e.to_string())?)?).map_err(|_|"invalid mint reply".into())
    }
}
/// Private issuer keys are uploaded only to the dedicated CF quota issuer.
/// These keys authorize runner minutes; they cannot decrypt owners or files.
#[derive(Serialize,Deserialize)]
pub struct PreparedSchedule { install:q::Install }
impl Drop for PreparedSchedule {fn drop(&mut self) {for secret in &mut self.install.private {secret.zeroize();}}}
impl PreparedSchedule {
    pub fn protected_bytes(&self)->Result<Zeroizing<Vec<u8>>,String> {serde_json::to_vec(self).map(Zeroizing::new).map_err(|e|e.to_string())}
    pub fn from_protected(bytes:&[u8])->Result<Self,String> {serde_json::from_slice(bytes).map_err(|_|"invalid protected quota schedule".into())}
}
impl Users {
    /// Normal installed-admin use replenishes a twelve-month common-key window.
    /// Save this result before calling install_quota_schedule, so a lost reply
    /// cannot force regeneration of an already authorized period key.
    pub fn prepare_quota_schedule(&self,account:&Key,by:&dyn Speaker)->Result<Option<PreparedSchedule>,String> {
        let old=self.quota_keys()?;let mut keys=Vec::new();let mut private=Vec::new();
        for period in old.period..old.period.checked_add(12).ok_or("quota month overflow")? {
            if old.schedules.iter().flat_map(|s|&s.keys).any(|k|k.period==period) {continue;}
            let pair=q::Pair::generate(&mut q::DefaultRng,3072).map_err(|_|"quota key generation failed")?;
            keys.push(q::PeriodKey {period,public:hex::encode(pair.pk.to_der().map_err(|_|"quota public key encoding")?)});
            private.push(hex::encode(pair.sk.to_der().map_err(|_|"quota private key encoding")?));
        }
        if keys.is_empty() {return Ok(None);}
        self.state()?;let now=self.info()?["now"].as_u64().ok_or("quota clock unavailable")?;
        let sequence=old.next_sequence.get(&hex::encode(account)).copied().unwrap_or(0).checked_add(1).ok_or("quota admin sequence exhausted")?;
        let command=crate::fleet::command(self.owner(),*account,by,self.records().len() as u64,sequence,q::schedule_scope(&self.owner(),&keys),now)?;
        Ok(Some(PreparedSchedule {install:q::Install {schedule:q::Schedule {keys,command},private}}))
    }
    pub fn install_quota_schedule(&self,prepared:&PreparedSchedule)->Result<(),String> {
        let current=self.quota_keys()?;
        if prepared.install.schedule.keys.iter().all(|key|current.schedules.iter().flat_map(|s|&s.keys).any(|k|k.period==key.period && k.public==key.public)) {return Ok(());}
        let bytes=Zeroizing::new(serde_json::to_vec(&prepared.install).map_err(|e|e.to_string())?);
        self.raw("POST","/v1/fleet/quota/install",&bytes)?;Ok(())
    }
}
#[derive(Serialize,Deserialize)]
pub struct PreparedRefund { pub checkpoint:q::Finalized, pub mint:PreparedMint }
impl PreparedRefund {
    /// The controller checkpoint is verified again by the authority using its
    /// configured controller pin. The caller also verifies it before UI use.
    pub fn prepare(fleet:&Key,wallet:&Wallet,checkpoint:q::Finalized,sequence:u64,count:u64)->Result<Self,String> {
        if checkpoint.fleet!=hex::encode(fleet) || checkpoint.period!=wallet.period || count==0 || count>32 || count>rules::refund(checkpoint.reserved_minutes,checkpoint.charged_minutes,false).map_err(|_|"invalid refundable charge")? {
            return Err("refund batch differs from wallet or checkpoint".into());
        }
        let public=q::public_key(&wallet.public)?;let mut openings=Vec::new();
        for _ in 0..count {
            let mut serial=[0;32];OsRng.fill_bytes(&mut serial);
            let blind=public.blind(&mut q::DefaultRng,q::token_bytes(fleet,wallet.period,&serial)).map_err(|_|"cannot blind refunded token")?;
            openings.push(Opening {serial,randomizer:blind.msg_randomizer.ok_or("refund randomizer absent")?.0,message:blind.blind_message.0,secret:blind.secret.0});
        }
        Ok(Self {checkpoint,mint:PreparedMint {period:wallet.period,public:wallet.public.clone(),sequence,openings}})
    }
    pub fn protected_bytes(&self)->Result<Zeroizing<Vec<u8>>,String> {serde_json::to_vec(self).map(Zeroizing::new).map_err(|e|e.to_string())}
    pub fn from_protected(bytes:&[u8])->Result<Self,String> {serde_json::from_slice(bytes).map_err(|_|"invalid protected refund batch".into())}
    pub(crate) fn request(&self,fleet:&Key,by:&dyn Speaker,now:u64)->Result<q::Refund,String> {
        if hex::encode(by.public())!=self.checkpoint.subject {return Err("refund subject key differs".into());}
        let mut r=q::Refund {checkpoint:self.checkpoint.clone(),sequence:self.mint.sequence,blinded:self.mint.openings.iter().map(|o|hex::encode(&o.message)).collect(),issued_at:now,expires_at:now.checked_add(30).ok_or("clock overflow")?,signature:String::new()};
        r.signature=hex::encode(by.sign(&q::refund_bytes(fleet,&r)));Ok(r)
    }
}
