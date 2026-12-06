//! Durable, one-time runner-minute holds. Lost/unverified attempts are charged
//! the full bounded grant; a box cannot refund its own work or extend its grant.
use commonty_accounts_worker::fleet::Quota;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Ledger {
    pub buckets: BTreeMap<String, Bucket>,
    pub holds: BTreeMap<String, Hold>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Bucket {
    pub spent: u64,
    pub reserved: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hold {
    pub bucket: Option<String>,
    pub minutes: u64,
    pub started: bool,
    pub settled: bool,
}
pub fn hold_id(job: &str, attempt: u64) -> String {
    format!("{job}/{attempt}")
}
impl Ledger {
    pub fn reserve(&mut self, id: &str, quota: &Quota) -> Result<(), String> {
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
            bucket.reserved = commonty_control_core::reserve_minutes(
                bucket.spent,
                bucket.reserved,
                quota.reserved_minutes,
                quota.limit_minutes,
            )
            .ok_or("runner-minute quota exhausted")?;
        }
        self.holds.insert(
            id.into(),
            Hold {
                bucket: key,
                minutes: quota.reserved_minutes,
                started: false,
                settled: false,
            },
        );
        Ok(())
    }
    pub fn start(&mut self, id: &str) -> Result<u64, String> {
        let hold = self
            .holds
            .get_mut(id)
            .ok_or("execution has no quota hold")?;
        if hold.settled || hold.started {
            return Err("quota hold already used".into());
        }
        hold.started = true;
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
        Ok(())
    }
}
