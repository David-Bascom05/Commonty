// Retention (device-backups.md, Retention and deleting): every number the
// member's, per device and kind. Never thinned whatever the settings: the
// newest backup, the newest one that passed a full check, and any pinned.
// A mass change holds thinning until the member has seen it. Thinning only
// names records to remove; storage's cleanup frees chunks later.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Policy {
    pub keep_all: bool,
    pub newest: u32,
    pub weekly: u32,
    pub monthly: u32,
    // backups taken on demand are kept until deleted by hand
    pub keep_on_demand: bool,
}

impl Default for Policy {
    // offered at first: the newest four and one a month for twelve months
    fn default() -> Self {
        Policy { keep_all: false, newest: 4, weekly: 0, monthly: 12, keep_on_demand: true }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Item {
    pub id: String,
    // seconds since 1970, UTC
    pub time: u64,
    pub on_demand: bool,
    pub pinned: bool,
    pub fully_checked: bool,
    // over a third of files changed since the backup before it
    pub mass_change: bool,
    // the member has seen the mass change on the Backups screen
    pub mass_change_seen: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    Thin(Vec<String>),
    Held { reason: String, would_thin: Vec<String> },
}

// a third or more of the files changed: shown before thinning removes anything older
pub fn is_mass_change(files_before: u64, changed: u64) -> bool {
    files_before > 0 && changed * 3 > files_before
}

fn civil_month(secs: u64) -> (i64, u32) {
    // days to a calendar date (Howard Hinnant's algorithm)
    let z = (secs / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + (m <= 2) as i64;
    (y, m)
}

fn week(secs: u64) -> u64 {
    // weeks starting on Monday (1970-01-01 was a Thursday)
    (secs / 86400 + 3) / 7
}

pub fn plan(policy: &Policy, items: &[Item]) -> Outcome {
    if policy.keep_all || items.is_empty() {
        return Outcome::Thin(vec![]);
    }
    let mut order: Vec<&Item> = items.iter().collect();
    order.sort_by(|a, b| b.time.cmp(&a.time).then(b.id.cmp(&a.id)));
    let mut keep = vec![false; order.len()];
    keep[0] = true;
    if let Some(i) = order.iter().position(|x| x.fully_checked) {
        keep[i] = true;
    }
    for (i, x) in order.iter().enumerate() {
        if x.pinned || (x.on_demand && policy.keep_on_demand) {
            keep[i] = true;
        }
    }
    // the schedule's own counts run over scheduled backups (and on-demand
    // ones when those are thinned too)
    let counted: Vec<usize> = (0..order.len()).filter(|&i| !(order[i].on_demand && policy.keep_on_demand)).collect();
    for &i in counted.iter().take(policy.newest as usize) {
        keep[i] = true;
    }
    let mut bucketed = |n: u32, key: &dyn Fn(u64) -> (i64, u32)| {
        let mut last: Option<(i64, u32)> = None;
        let mut taken = 0;
        for &i in &counted {
            if taken >= n {
                break;
            }
            let k = key(order[i].time);
            if last != Some(k) {
                keep[i] = true;
                last = Some(k);
                taken += 1;
            }
        }
    };
    bucketed(policy.weekly, &|t| (week(t) as i64, 0));
    bucketed(policy.monthly, &civil_month);
    let thin: Vec<String> = order.iter().zip(&keep).filter(|(_, k)| !**k).map(|(x, _)| x.id.clone()).collect();
    let oldest_thinned = order.iter().zip(&keep).filter(|(_, k)| !**k).map(|(x, _)| x.time).min();
    if let (Some(oldest), Some(m)) = (oldest_thinned, order.iter().find(|x| x.mass_change && !x.mass_change_seen)) {
        if m.time > oldest {
            return Outcome::Held {
                reason: format!("many files changed in the backup of {}: nothing older is removed until you have seen it", m.id),
                would_thin: thin,
            };
        }
    }
    Outcome::Thin(thin)
}

// deleted backups wait this long in "Recently deleted" before cleanup may touch them
pub const RECENTLY_DELETED_SECS: u64 = 30 * 86400;

pub fn may_purge(deleted_at: u64, now: u64) -> bool {
    now >= deleted_at.saturating_add(RECENTLY_DELETED_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const DAY: u64 = 86400;

    fn item(i: usize, t: u64) -> Item {
        Item { id: format!("b{i:03}"), time: t, on_demand: false, pinned: false, fully_checked: false, mass_change: false, mass_change_seen: false }
    }

    fn arb_items() -> impl Strategy<Value = Vec<Item>> {
        proptest::collection::vec((0u64..800, any::<[bool; 4]>()), 1..60).prop_map(|v| {
            v.into_iter()
                .enumerate()
                .map(|(i, (d, f))| {
                    let mut x = item(i, 1_700_000_000 + d * DAY + i as u64);
                    x.on_demand = f[0];
                    x.pinned = f[1] && f[2];
                    x.fully_checked = f[3];
                    x
                })
                .collect()
        })
    }

    fn arb_policy() -> impl Strategy<Value = Policy> {
        (any::<bool>(), 0u32..6, 0u32..6, 0u32..14, any::<bool>()).prop_map(|(a, n, w, m, o)| Policy { keep_all: a && n == 0, newest: n, weekly: w, monthly: m, keep_on_demand: o })
    }

    proptest! {
        #[test]
        fn thinning_keeps_newest_and_pinned(items in arb_items(), policy in arb_policy(), deletions in proptest::collection::vec(any::<prop::sample::Index>(), 0..5)) {
            // random schedules and deletions by hand, thinning after each
            let mut items = items;
            for d in deletions {
                if items.len() > 1 {
                    items.remove(d.index(items.len()));
                }
                let Outcome::Thin(thin) = plan(&policy, &items) else { unreachable!() };
                let newest = items.iter().max_by(|a, b| a.time.cmp(&b.time).then(a.id.cmp(&b.id))).unwrap();
                prop_assert!(!thin.contains(&newest.id));
                if let Some(c) = items.iter().filter(|x| x.fully_checked).max_by(|a, b| a.time.cmp(&b.time).then(a.id.cmp(&b.id))) {
                    prop_assert!(!thin.contains(&c.id));
                }
                for x in &items {
                    if x.pinned || (x.on_demand && policy.keep_on_demand) || policy.keep_all {
                        prop_assert!(!thin.contains(&x.id));
                    }
                }
                prop_assert!(thin.len() < items.len());
                items.retain(|x| !thin.contains(&x.id));
            }
        }

        #[test]
        fn mass_change_holds_thinning(items in arb_items(), seen in any::<bool>()) {
            let policy = Policy { keep_all: false, newest: 1, weekly: 0, monthly: 0, keep_on_demand: false };
            let mut items = items;
            for x in items.iter_mut() { x.pinned = false; x.fully_checked = false; }
            let newest = items.iter().enumerate().max_by_key(|(_, x)| (x.time, x.id.clone())).unwrap().0;
            items[newest].mass_change = true;
            items[newest].mass_change_seen = seen;
            match plan(&policy, &items) {
                Outcome::Held { would_thin, .. } => {
                    prop_assert!(!seen);
                    prop_assert_eq!(would_thin.len(), items.len() - 1);
                }
                Outcome::Thin(t) => {
                    prop_assert!(seen || items.len() == 1);
                    prop_assert_eq!(t.len(), items.len() - 1);
                }
            }
        }
    }

    #[test]
    fn weekly_and_monthly_buckets() {
        // one backup a day for 120 days
        let items: Vec<Item> = (0..120).map(|d| item(d, 1_735_689_600 + d as u64 * DAY)).collect();
        let p = Policy { keep_all: false, newest: 3, weekly: 4, monthly: 3, keep_on_demand: true };
        let Outcome::Thin(thin) = plan(&p, &items) else { panic!() };
        let kept: Vec<&Item> = items.iter().filter(|x| !thin.contains(&x.id)).collect();
        // 3 newest, then the newest of 4 weeks (the first week's is a newest), then 3 months (the first month's is too)
        assert!(kept.len() >= 7 && kept.len() <= 10, "{}", kept.len());
        assert_eq!(civil_month(1_735_689_600), (2025, 1));
        assert_eq!(civil_month(1_735_689_600 + 31 * DAY), (2025, 2));
        assert!(may_purge(0, RECENTLY_DELETED_SECS) && !may_purge(10, RECENTLY_DELETED_SECS));
        assert!(is_mass_change(9, 4) && !is_mass_change(9, 3));
    }
}
