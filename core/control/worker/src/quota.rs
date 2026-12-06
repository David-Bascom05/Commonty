//! Durable, one-time runner-minute holds. Lost/unverified attempts are charged
//! the full bounded grant; a box cannot refund its own work or extend its grant.
use commonty_accounts_worker::fleet::Quota;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Ledger {
    pub buckets: BTreeMap<String, Bucket>,
    pub holds: BTreeMap<String, Hold>,
    pub revision: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Bucket {
    pub hold: Option<String>,
    pub spent: u64,
    pub reserved: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hold {
    pub bucket: Option<String>,
    pub minutes: u64,
    pub started: bool,
    pub settled: bool,
    pub started_at: Option<u64>,
    pub charged_minutes: Option<u64>,
    pub final_revision: Option<u64>,
}
pub fn hold_id(job: &str, attempt: u64) -> String {
    format!("{job}/{attempt}")
}
impl Ledger {
    pub fn reserve(&mut self, id: &str, quota: &Quota, now: u64) -> Result<(), String> {
        if quota.reserved_minutes == 0 || quota.reserved_minutes > 10080 {
            return Err("invalid execution budget".into());
        }
        let key =
            (!quota.owner_only).then(|| format!("{}/{}", hex::encode(quota.bucket), quota.period));
        if let Some(old) = self.holds.get(id) {
            return if !old.settled && old.bucket == key && old.minutes == quota.reserved_minutes {
                Ok(())
            } else {
                Err("conflicting or settled quota hold".into())
            };
        }
        if self.holds.len() >= 8192 || self.buckets.len() >= 4096 {
            return Err("quota ledger capacity".into());
        }
        if let Some(key) = &key {
            let bucket = self.buckets.entry(key.clone()).or_default();
            if !commonty_control_core::quota_bucket_allowed(
                bucket.hold.is_some(),
                Some(quota.period) == commonty_accounts_core::quota::month(now),
            ) {
                return Err("quota bucket already bound or expired month".into());
            }
            bucket.reserved = commonty_control_core::reserve_minutes(
                bucket.spent,
                bucket.reserved,
                quota.reserved_minutes,
                quota.limit_minutes,
            )
            .ok_or("runner-minute quota exhausted")?;
            bucket.hold = Some(id.into());
        }
        self.holds.insert(
            id.into(),
            Hold {
                bucket: key,
                minutes: quota.reserved_minutes,
                started: false,
                settled: false,
                started_at: None,
                charged_minutes: None,
                final_revision: None,
            },
        );
        Ok(())
    }
    pub fn start(&mut self, id: &str, now: u64) -> Result<u64, String> {
        let hold = self
            .holds
            .get_mut(id)
            .ok_or("execution has no quota hold")?;
        if hold.settled {
            return Err("quota hold already used".into());
        }
        hold.started = true;
        hold.started_at.get_or_insert(now);
        Ok(hold.minutes)
    }
    /// Only independent verifier-approved usage may refund a started attempt.
    /// Abandoned/canceled started attempts pass None and pay the full bound.
    pub fn settle(&mut self, id: &str, verified_minutes: Option<u64>) -> Result<(), String> {
        let hold = self.holds.get_mut(id).ok_or("quota hold missing")?;
        if hold.settled {
            return Ok(());
        }
        let spent = if hold.started {
            verified_minutes.unwrap_or(hold.minutes)
        } else {
            0
        };
        if spent > hold.minutes {
            return Err("usage exceeds grant".into());
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("quota revision exhausted")?;
        if let Some(key) = &hold.bucket {
            let bucket = self.buckets.get_mut(key).ok_or("quota bucket missing")?;
            let reserved = bucket
                .reserved
                .checked_sub(hold.minutes)
                .ok_or("quota ledger underflow")?;
            let used = bucket
                .spent
                .checked_add(spent)
                .ok_or("quota ledger overflow")?;
            bucket.reserved = reserved;
            bucket.spent = used;
        }
        hold.settled = true;
        hold.charged_minutes = Some(spent);
        hold.final_revision = Some(revision);
        self.revision = revision;
        Ok(())
    }
}

/// Authenticated controller wall time, never host-reported runtime. Only call
/// after owner-verifier acceptance; loss and ambiguous outcomes settle full.
pub fn terminal_minutes(hold: &Hold, now: u64) -> Result<u64, String> {
    let start = hold
        .started_at
        .ok_or("attempt has no accepted execution start")?;
    commonty_control_core::wall_minutes(start, now, hold.minutes)
        .ok_or_else(|| "invalid reservation or controller clock moved backwards".into())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finalized {
    pub fleet: String,
    pub hold: String,
    pub subject: String,
    pub bucket: String,
    pub period: u64,
    pub reserved_minutes: u64,
    pub charged_minutes: u64,
    pub revision: u64,
    pub signature: String,
}
impl Finalized {
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        let mut record = self.clone();
        record.signature.clear();
        let mut bytes = b"commonty controller finalized quota hold v1\0".to_vec();
        bytes.extend(serde_json::to_vec(&record).map_err(|e| e.to_string())?);
        Ok(bytes)
    }
}
impl Ledger {
    pub fn finalized(
        &self,
        fleet: &str,
        id: &str,
        subject: &str,
        signer: &ed25519_dalek::SigningKey,
    ) -> Result<Finalized, String> {
        use ed25519_dalek::Signer;
        let hold = self.holds.get(id).ok_or("quota hold absent")?;
        if !hold.settled {
            return Err("quota hold is not final".into());
        }
        let (bucket, period) = hold
            .bucket
            .as_ref()
            .ok_or("own-hardware quota does not mint refunds")?
            .split_once('/')
            .ok_or("quota bucket encoding")?;
        let mut record = Finalized {
            fleet: fleet.into(),
            hold: id.into(),
            subject: subject.into(),
            bucket: bucket.into(),
            period: period.parse().map_err(|_| "quota period")?,
            reserved_minutes: hold.minutes,
            charged_minutes: hold.charged_minutes.ok_or("quota settlement absent")?,
            revision: hold.final_revision.ok_or("quota revision absent")?,
            signature: String::new(),
        };
        record.signature = hex::encode(signer.sign(&record.bytes()?).to_bytes());
        Ok(record)
    }
}

impl Ledger {
    /// Foreign credits expire at the UTC month boundary. Keep live and still
    /// referenced attempts; old finalized tombstones can disappear only after
    /// every old-period receipt has expired and new admission rejects that period.
    pub fn prune(&mut self, now: u64, referenced: &std::collections::BTreeSet<String>) {
        let Some(period) = commonty_accounts_core::quota::month(now.saturating_sub(31)) else {
            return;
        };
        let old: Vec<_> = self
            .holds
            .iter()
            .filter(|(id, h)| {
                h.settled
                    && !referenced.contains(*id)
                    && h.bucket
                        .as_ref()
                        .and_then(|s| s.split_once('/'))
                        .and_then(|(_, p)| p.parse::<u64>().ok())
                        .is_some_and(|p| p < period)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in old {
            if let Some(h) = self.holds.remove(&id) {
                if let Some(bucket) = h.bucket {
                    self.buckets.remove(&bucket);
                }
            }
        }
    }
}
