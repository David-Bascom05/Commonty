//! Scheduling (docs/design/projects.md, Scheduling): OpenProject's rules,
//! computed on the device and never stored. An automatic issue starts on
//! the latest of its "not before" and each issue it follows' finish plus
//! that relation's lag, moved to the next working day, and lasts its
//! duration in working days; a manual one keeps its own dates and is warned
//! when it starts too early; a parent spans its children. A pure function
//! of the stored fields, so two devices holding the same changes show the
//! same dates. Loops that arrive by merging: the relation with the highest
//! id in each loop is set aside, again and again until none is left, the
//! same on every device. The model of this pass is proofs/model/Projects
use crate::date::{Calendar, Date};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Automatic,
    Manual,
}

impl Mode {
    pub fn parse(s: &str) -> Mode {
        if s == "manual" {
            Mode::Manual
        } else {
            Mode::Automatic
        }
    }
}

/// An issue's stored schedule fields
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Task {
    pub id: String,
    pub mode: Mode,
    pub start: Option<Date>,
    pub finish: Option<Date>,
    /// working days, the start day counted; 0 is a milestone
    pub duration: Option<u32>,
    pub not_before: Option<Date>,
}

/// `from` follows `to`: it starts after `to` finishes, `lag` working days on
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Follow {
    pub id: String,
    pub from: String,
    pub to: String,
    pub lag: i32,
}

/// What decided where a bar starts
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "by", content = "relation")]
pub enum Driver {
    /// its own dates (manual), or its children's (a parent)
    Own,
    NotBefore,
    /// the issue a relation says it follows
    Follows(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub start: Date,
    pub finish: Date,
    pub driver: Driver,
    /// spans its children
    pub parent: bool,
    /// the earliest start what it follows allows
    pub earliest: Option<Date>,
}

/// A manual issue that starts before what it follows lets it
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Warning {
    pub issue: String,
    pub relation: String,
    /// working days too early
    pub days: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub dates: BTreeMap<String, Span>,
    /// relations ignored because they make a loop
    pub set_aside: BTreeSet<String>,
    pub warnings: Vec<Warning>,
}

pub const MAX_DURATION: u32 = 2000;
pub const MAX_LAG: i32 = 365;

// the graph: issues by index; span edges child -> parent; relation edges
// pred -> follower and each of its descendants, tagged with the relation
struct Graph {
    ids: Vec<String>,
    at: HashMap<String, usize>,
    parent: Vec<Option<usize>>,
    children: Vec<Vec<usize>>,
    // per relation (sorted by id): the edges it makes
    rels: Vec<Rel>,
}

// a relation's id, the edges it makes (from, to) and its lag
type Rel = (String, Vec<(usize, usize)>, i32);

impl Graph {
    fn new(tasks: &[Task], follows: &[Follow], parents: &HashMap<String, String>) -> Graph {
        let mut ids: Vec<String> = tasks.iter().map(|t| t.id.clone()).collect();
        ids.sort();
        ids.dedup();
        let at: HashMap<String, usize> = ids.iter().enumerate().map(|(i, s)| (s.clone(), i)).collect();
        let n = ids.len();
        let mut parent = vec![None; n];
        let mut children = vec![vec![]; n];
        for (c, p) in parents {
            if let (Some(&ci), Some(&pi)) = (at.get(c), at.get(p)) {
                if ci != pi {
                    parent[ci] = Some(pi);
                    children[pi].push(ci);
                }
            }
        }
        // the tree has no loop (the store's rule); guard anyway
        for i in 0..n {
            let mut x = parent[i];
            let mut steps = 0;
            while let Some(p) = x {
                if p == i || steps > n {
                    if let Some(p0) = parent[i].take() {
                        children[p0].retain(|&c| c != i);
                    }
                    break;
                }
                x = parent[p];
                steps += 1;
            }
        }
        let mut fs: Vec<&Follow> = follows.iter().filter(|f| at.contains_key(&f.from) && at.contains_key(&f.to) && f.from != f.to).collect();
        fs.sort_by(|a, b| a.id.cmp(&b.id));
        fs.dedup_by(|a, b| a.id == b.id);
        let mut g = Graph { ids, at, parent, children, rels: vec![] };
        let rels = fs
            .iter()
            .map(|f| {
                let (to, from) = (g.at[&f.to], g.at[&f.from]);
                let edges = g.below(from).into_iter().map(|d| (to, d)).collect();
                (f.id.clone(), edges, f.lag.clamp(-MAX_LAG, MAX_LAG))
            })
            .collect();
        g.rels = rels;
        g
    }

    // a node and everything under it
    fn below(&self, x: usize) -> Vec<usize> {
        let mut out = vec![x];
        let mut i = 0;
        while i < out.len() {
            out.extend(self.children[out[i]].iter().copied());
            i += 1;
        }
        out
    }

    fn adjacency(&self, active: &[bool]) -> Vec<Vec<usize>> {
        let mut adj = vec![vec![]; self.ids.len()];
        for (c, p) in self.parent.iter().enumerate() {
            if let Some(p) = p {
                adj[c].push(*p);
            }
        }
        for (r, (_, edges, _)) in self.rels.iter().enumerate() {
            if active[r] {
                for &(a, b) in edges {
                    adj[a].push(b);
                }
            }
        }
        adj
    }
}

/// Strongly connected components (Tarjan's, without recursion): each
/// node's component number
fn components(adj: &[Vec<usize>]) -> Vec<usize> {
    let n = adj.len();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0; n];
    let mut on = vec![false; n];
    let mut comp = vec![usize::MAX; n];
    let mut stack = vec![];
    let mut next = 0;
    let mut ncomp = 0;
    for s in 0..n {
        if index[s] != usize::MAX {
            continue;
        }
        let mut work: Vec<(usize, usize)> = vec![(s, 0)];
        while let Some(&mut (v, ref mut i)) = work.last_mut() {
            if *i == 0 && index[v] == usize::MAX {
                index[v] = next;
                low[v] = next;
                next += 1;
                stack.push(v);
                on[v] = true;
            }
            if *i < adj[v].len() {
                let w = adj[v][*i];
                *i += 1;
                if index[w] == usize::MAX {
                    work.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some(&(u, _)) = work.last() {
                low[u] = low[u].min(low[v]);
            }
            if low[v] == index[v] {
                while let Some(w) = stack.pop() {
                    on[w] = false;
                    comp[w] = ncomp;
                    if w == v {
                        break;
                    }
                }
                ncomp += 1;
            }
        }
    }
    comp
}

/// The loop rule: while any relation lies in a loop, the one with the
/// highest id in each loop (each strongly connected part) is set aside
fn set_aside(g: &Graph) -> Vec<bool> {
    let mut active = vec![true; g.rels.len()];
    // each round sets aside at least one relation, so this ends
    loop {
        let comp = components(&g.adjacency(&active));
        let mut worst: HashMap<usize, usize> = HashMap::new();
        for (r, (_, edges, _)) in g.rels.iter().enumerate() {
            if !active[r] {
                continue;
            }
            for &(a, b) in edges {
                if comp[a] == comp[b] {
                    // relations are sorted by id: a later one has a higher id
                    worst.insert(comp[a], r.max(worst.get(&comp[a]).copied().unwrap_or(0)));
                }
            }
        }
        if worst.is_empty() {
            return active;
        }
        for r in worst.into_values() {
            active[r] = false;
        }
    }
}

/// The day a follower may start: the working day after `finish`, `lag`
/// working days on
pub fn after(cal: &Calendar, finish: Date, lag: i32) -> Date {
    cal.next_working(cal.add_working(finish, 1 + lag))
}

/// The last day of `duration` working days from `start`
pub fn finish_of(cal: &Calendar, start: Date, duration: u32) -> Date {
    if duration <= 1 {
        start
    } else {
        cal.add_working(start, duration.min(MAX_DURATION) as i32 - 1)
    }
}

/// How many working days `start` is before `earliest` (0 when not)
pub fn late_by(cal: &Calendar, start: Date, earliest: Date) -> i32 {
    if start >= earliest {
        0
    } else {
        cal.working_between(start, earliest.add_days(-1)).max(1)
    }
}

/// Every issue's dates, computed: a topological pass over the follows graph
pub fn plan(tasks: &[Task], follows: &[Follow], parents: &HashMap<String, String>, cal: &Calendar) -> Plan {
    let g = Graph::new(tasks, follows, parents);
    let n = g.ids.len();
    let active = set_aside(&g);
    let task: Vec<&Task> = {
        let mut by: HashMap<&str, &Task> = HashMap::new();
        for t in tasks {
            by.entry(t.id.as_str()).or_insert(t);
        }
        g.ids.iter().map(|id| by[id.as_str()]).collect()
    };
    // incoming relation edges per node: (pred, lag, relation)
    let mut preds: Vec<Vec<(usize, i32, usize)>> = vec![vec![]; n];
    for (r, (_, edges, lag)) in g.rels.iter().enumerate() {
        if active[r] {
            for &(a, b) in edges {
                preds[b].push((a, *lag, r));
            }
        }
    }
    let adj = g.adjacency(&active);
    let mut indeg = vec![0usize; n];
    for outs in &adj {
        for &b in outs {
            indeg[b] += 1;
        }
    }
    let mut queue: Vec<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    let mut span: Vec<Option<Span>> = vec![None; n];
    let mut out = Plan::default();
    let mut qi = 0;
    while qi < queue.len() {
        let x = queue[qi];
        qi += 1;
        // the earliest start what it follows allows, and which relation
        let mut earliest: Option<(Date, usize)> = None;
        for &(p, lag, r) in &preds[x] {
            if let Some(ps) = &span[p] {
                let d = after(cal, ps.finish, lag);
                if earliest.is_none_or(|(e, er)| d > e || (d == e && r < er)) {
                    earliest = Some((d, r));
                }
            }
        }
        let kids: Vec<&Span> = g.children[x].iter().filter_map(|&c| span[c].as_ref()).collect();
        let t = task[x];
        span[x] = if !kids.is_empty() {
            let start = kids.iter().map(|s| s.start).min().unwrap_or(Date(0));
            let finish = kids.iter().map(|s| s.finish).max().unwrap_or(start);
            Some(Span { start, finish, driver: Driver::Own, parent: true, earliest: earliest.map(|e| e.0) })
        } else if t.mode == Mode::Manual {
            match (t.start, t.finish) {
                (Some(s), f) => {
                    let finish = f.filter(|f| *f >= s).unwrap_or_else(|| finish_of(cal, s, t.duration.unwrap_or(1)));
                    if let Some((e, r)) = earliest {
                        let days = late_by(cal, s, e);
                        if days > 0 {
                            out.warnings.push(Warning { issue: g.ids[x].clone(), relation: g.rels[r].0.clone(), days });
                        }
                    }
                    Some(Span { start: s, finish, driver: Driver::Own, parent: false, earliest: earliest.map(|e| e.0) })
                }
                _ => None,
            }
        } else {
            let nb = t.not_before.map(|d| cal.next_working(d));
            let pick = match (nb, earliest) {
                (Some(a), Some((e, r))) if e > a => Some((e, Driver::Follows(g.rels[r].0.clone()))),
                (Some(a), _) => Some((a, Driver::NotBefore)),
                (None, Some((e, r))) => Some((e, Driver::Follows(g.rels[r].0.clone()))),
                (None, None) => None,
            };
            pick.map(|(start, driver)| Span { start, finish: finish_of(cal, start, t.duration.unwrap_or(1)), driver, parent: false, earliest: earliest.map(|e| e.0) })
        };
        for &b in &adj[x] {
            indeg[b] -= 1;
            if indeg[b] == 0 {
                queue.push(b);
            }
        }
    }
    for (i, s) in span.into_iter().enumerate() {
        if let Some(s) = s {
            out.dates.insert(g.ids[i].clone(), s);
        }
    }
    for (r, on) in active.iter().enumerate() {
        if !on {
            out.set_aside.insert(g.rels[r].0.clone());
        }
    }
    out.warnings.sort_by(|a, b| a.issue.cmp(&b.issue).then(a.relation.cmp(&b.relation)));
    out
}

/// Whether adding `new` closes a loop among the relations that count now
/// (a device refuses such a relation)
pub fn closes_loop(tasks: &[Task], follows: &[Follow], parents: &HashMap<String, String>, new: &Follow) -> bool {
    if new.from == new.to {
        return true;
    }
    let before = Graph::new(tasks, follows, parents);
    let aside = set_aside(&before);
    let mut kept: Vec<Follow> = follows.iter().filter(|f| !before.rels.iter().zip(&aside).any(|((id, _, _), on)| !on && id == &f.id)).cloned().collect();
    // the new one under an id that sorts first, so it is never the one set aside
    let probe = Follow { id: String::new(), ..new.clone() };
    kept.push(probe);
    let g = Graph::new(tasks, &kept, parents);
    let comp = components(&g.adjacency(&vec![true; g.rels.len()]));
    g.rels.iter().filter(|r| r.0.is_empty()).any(|(_, edges, _)| edges.iter().any(|&(a, b)| comp[a] == comp[b]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    fn auto(id: &str, dur: u32, nb: Option<&str>) -> Task {
        Task { id: id.into(), duration: Some(dur), not_before: nb.map(d), ..Task::default() }
    }

    fn fol(id: &str, from: &str, to: &str, lag: i32) -> Follow {
        Follow { id: id.into(), from: from.into(), to: to.into(), lag }
    }

    fn show(p: &Plan, id: &str) -> (String, String) {
        let s = &p.dates[id];
        (s.start.to_string(), s.finish.to_string())
    }

    // OpenProject's documentation, "Automatic and manual scheduling modes"
    // and "Set relations", worked by hand on a Monday to Friday week
    #[test]
    fn openproject_examples() {
        let cal = Calendar::default();
        let none = HashMap::new();
        // a predecessor of three days from Monday 2026-01-05 ends Wednesday;
        // its follower of two days takes Thursday and Friday
        let p = plan(&[auto("a", 3, Some("2026-01-05")), auto("b", 2, None)], &[fol("r1", "b", "a", 0)], &none, &cal);
        assert_eq!(show(&p, "a"), ("2026-01-05".into(), "2026-01-07".into()));
        assert_eq!(show(&p, "b"), ("2026-01-08".into(), "2026-01-09".into()));
        assert_eq!(p.dates["b"].driver, Driver::Follows("r1".into()));
        // a lag of two working days leaves Thursday and Friday free and
        // skips the weekend: Monday and Tuesday
        let p = plan(&[auto("a", 3, Some("2026-01-05")), auto("b", 2, None)], &[fol("r1", "b", "a", 2)], &none, &cal);
        assert_eq!(show(&p, "b"), ("2026-01-12".into(), "2026-01-13".into()));
        // a duration over a weekend: four days from Thursday end Tuesday
        let p = plan(&[auto("a", 4, Some("2026-01-08"))], &[], &none, &cal);
        assert_eq!(show(&p, "a"), ("2026-01-08".into(), "2026-01-13".into()));
        // a start on a Saturday moves to Monday; a holiday is skipped
        let mut hol = cal.clone();
        hol.holidays.insert(d("2026-01-12"));
        let p = plan(&[auto("a", 2, Some("2026-01-10"))], &[], &none, &hol);
        assert_eq!(show(&p, "a"), ("2026-01-13".into(), "2026-01-14".into()));
        // "not before" later than the predecessor wins; earlier, the predecessor wins
        let tasks = [auto("a", 1, Some("2026-01-05")), auto("b", 1, Some("2026-01-20"))];
        let p = plan(&tasks, &[fol("r", "b", "a", 0)], &none, &cal);
        assert_eq!((show(&p, "b").0, p.dates["b"].driver.clone()), ("2026-01-20".into(), Driver::NotBefore));
        let tasks = [auto("a", 5, Some("2026-01-05")), auto("b", 1, Some("2026-01-06"))];
        let p = plan(&tasks, &[fol("r", "b", "a", 0)], &none, &cal);
        assert_eq!(show(&p, "b").0, "2026-01-12");
        // the latest of two predecessors decides
        let tasks = [auto("a", 2, Some("2026-01-05")), auto("c", 4, Some("2026-01-05")), auto("b", 1, None)];
        let p = plan(&tasks, &[fol("r1", "b", "a", 0), fol("r2", "b", "c", 0)], &none, &cal);
        assert_eq!((show(&p, "b").0, p.dates["b"].driver.clone()), ("2026-01-09".into(), Driver::Follows("r2".into())));
        // a manual follower keeps its dates and is warned
        let m = Task { id: "m".into(), mode: Mode::Manual, start: Some(d("2026-01-06")), finish: Some(d("2026-01-07")), ..Task::default() };
        let p = plan(&[auto("a", 3, Some("2026-01-05")), m], &[fol("r", "m", "a", 0)], &none, &cal);
        assert_eq!(show(&p, "m"), ("2026-01-06".into(), "2026-01-07".into()));
        assert_eq!(p.warnings, vec![Warning { issue: "m".into(), relation: "r".into(), days: 2 }]);
        // a parent spans its children, and its follower follows the span
        let parents: HashMap<String, String> = [("k1".into(), "p".into()), ("k2".into(), "p".into())].into();
        let tasks = [auto("p", 1, Some("2027-01-01")), auto("k1", 2, Some("2026-01-05")), auto("k2", 3, Some("2026-01-07")), auto("f", 1, None)];
        let p = plan(&tasks, &[fol("r", "f", "p", 0)], &parents, &cal);
        assert_eq!(show(&p, "p"), ("2026-01-05".into(), "2026-01-09".into()));
        assert!(p.dates["p"].parent);
        assert_eq!(show(&p, "f").0, "2026-01-12");
        // a parent that follows moves its children
        let tasks = [auto("a", 3, Some("2026-01-05")), auto("p", 1, None), auto("k1", 1, None), auto("k2", 2, Some("2026-01-01"))];
        let p = plan(&tasks, &[fol("r", "p", "a", 0)], &parents, &cal);
        assert_eq!(show(&p, "k1").0, "2026-01-08");
        assert_eq!(show(&p, "k2"), ("2026-01-08".into(), "2026-01-09".into()));
        assert_eq!(show(&p, "p"), ("2026-01-08".into(), "2026-01-09".into()));
        // a milestone (no duration) is one day; nothing to follow, no bar
        let p = plan(&[auto("ms", 0, Some("2026-01-05")), auto("x", 3, None)], &[], &none, &cal);
        assert_eq!(show(&p, "ms"), ("2026-01-05".into(), "2026-01-05".into()));
        assert!(!p.dates.contains_key("x"));
    }

    #[test]
    fn loops_set_aside_by_id() {
        let cal = Calendar::default();
        let none = HashMap::new();
        let tasks = [auto("a", 1, Some("2026-01-05")), auto("b", 1, Some("2026-01-05")), auto("c", 1, Some("2026-01-05")), auto("x", 1, Some("2026-01-05")), auto("y", 1, None)];
        // two loops sharing nothing, and one relation leaving a loop
        let rels = [fol("r1", "b", "a", 0), fol("r5", "a", "b", 0), fol("r2", "c", "b", 0), fol("r9", "y", "x", 0), fol("r3", "x", "y", 0)];
        let p = plan(&tasks, &rels, &none, &cal);
        assert_eq!(p.set_aside, ["r5".to_string(), "r9".to_string()].into());
        assert_eq!(show(&p, "c").0, "2026-01-07");
        // a child following its own parent is a loop
        let parents: HashMap<String, String> = [("a".into(), "b".into())].into();
        let p = plan(&tasks, &[fol("r", "a", "b", 0)], &parents, &cal);
        assert!(p.set_aside.contains("r"));
        assert!(closes_loop(&tasks, &[fol("r1", "b", "a", 0)], &none, &fol("z", "a", "b", 0)));
        assert!(!closes_loop(&tasks, &[fol("r1", "b", "a", 0)], &none, &fol("z", "c", "b", 0)));
        assert!(closes_loop(&tasks, &[], &none, &fol("z", "a", "a", 0)));
    }

    #[test]
    fn five_thousand_in_time() {
        let cal = Calendar::default();
        let tasks: Vec<Task> = (0..5000).map(|i| auto(&format!("t{i:05}"), 1 + i % 4, (i % 50 == 0).then_some("2026-01-05"))).collect();
        let rels: Vec<Follow> = (1..5000).map(|i| fol(&format!("r{i:05}"), &format!("t{i:05}"), &format!("t{:05}", (i * 7919) % i), i % 3)).collect();
        let t = std::time::Instant::now();
        let p = plan(&tasks, &rels, &HashMap::new(), &cal);
        assert_eq!(p.dates.len(), 5000);
        assert!(t.elapsed() < std::time::Duration::from_millis(500), "{:?}", t.elapsed());
    }
}
