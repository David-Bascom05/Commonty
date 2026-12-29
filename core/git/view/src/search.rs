// Search, as GitHub does it, over the repositories an index was given: by
// owner, name, description and topics, and code by words in files at the
// default branch's tip. Boxes index public repositories, from public data
// only; the app indexes the owner's own, private ones included, on the
// device (git.md, Decided).

use crate::{as_text, language, Repo};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

// what is indexed of one repository (git.md, Decided)
pub const MOST_FILE: u64 = 384 * 1024;
pub const MOST_FILES: usize = 50_000;
pub const MOST_TEXT: u64 = 100 * 1000 * 1000;
pub const PAGE: usize = 20;
const MOST_TERM: usize = 64;
const MOST_LINES: usize = 5;
// files whose text is read to check a phrase, at most, per search
const MOST_CHECKED: usize = 500;

// a repository as the pages show it (the API's Repo)
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub owner: String,
    pub name: String,
    pub description: String,
    pub topics: Vec<String>,
    pub default_branch: String,
    pub public: bool,
    pub updated: i64,
    pub branches: usize,
    pub tags: usize,
    pub clone_url: String,
    pub conflicts: Vec<String>,
    // the default branch's main language, by bytes, and its commits
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub commits: usize,
    // a fork's original, "owner/repo" (git.md, Forks)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork_of: Option<String>,
    // the members who starred it (git-public.md, Stars)
    #[serde(default)]
    pub stars: usize,
    // what its owner changed and is not written yet (commonty_git's later.rs)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coming: Option<Coming>,
}

/// A new name, or going public, that waits for the repository's files; and
/// why it could not be written, where it could not
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Coming {
    pub name: Option<String>,
    pub public: bool,
    pub said: Option<String>,
    // going public waited too long to be done unasked: it is asked again, with
    // the commits added since, where they can be counted
    #[serde(default)]
    pub again: bool,
    #[serde(default)]
    pub commits: Option<u64>,
}

impl Card {
    // the same but for what the index adds (language, commits) and the stars
    pub fn same_base(&self, other: &Card) -> bool {
        let strip = |c: &Card| Card {
            language: None,
            commits: 0,
            stars: 0,
            ..c.clone()
        };
        strip(self) == strip(other)
    }
}

#[derive(Clone, Debug, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Facets {
    pub owners: BTreeMap<String, usize>,
    pub languages: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct RepoIndex {
    pub card: Card,
    // the commit the files are from
    pub commit: String,
    pub paths: Vec<String>,
    // per term, the files holding it and how often
    pub terms: BTreeMap<String, Vec<(u32, u32)>>,
    pub path_terms: BTreeMap<String, Vec<u32>>,
    // bytes per language
    #[serde(default)]
    pub languages: BTreeMap<String, u64>,
}

// Words as search sees them: letters, digits and '_' runs, lowercased, and
// their parts (snake_case and camelCase split), 2 to 64 characters.
pub fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in text.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
        if word.is_empty() || word.chars().count() > MOST_TERM {
            continue;
        }
        let low = word.to_lowercase();
        if low.chars().count() >= 2 {
            out.push(low.clone());
        }
        let mut parts = Vec::new();
        let mut cur = String::new();
        let mut prev_lower = false;
        for c in word.chars() {
            if c == '_' {
                parts.push(std::mem::take(&mut cur));
                prev_lower = false;
                continue;
            }
            if c.is_uppercase() && prev_lower {
                parts.push(std::mem::take(&mut cur));
            }
            prev_lower = c.is_lowercase() || c.is_ascii_digit();
            cur.extend(c.to_lowercase());
        }
        parts.push(cur);
        if parts.iter().filter(|p| !p.is_empty()).count() > 1 {
            for p in parts {
                if p.chars().count() >= 2 && p != low {
                    out.push(p);
                }
            }
        }
    }
    out
}

impl RepoIndex {
    // what a repository holds at a commit, within the limits above
    pub fn build(repo: &Repo, card: Card, commit: gix::ObjectId) -> Result<RepoIndex, crate::Error> {
        let mut ix = RepoIndex {
            card,
            commit: commit.to_string(),
            ..Default::default()
        };
        let mut text_total = 0u64;
        for (path, id, size) in repo.files(commit, MOST_FILES)? {
            if let Some(l) = language(&path).filter(|l| !matches!(*l, "markdown" | "text" | "json")) {
                *ix.languages.entry(l.to_string()).or_default() += size;
            }
            let n = ix.paths.len() as u32;
            for t in tokens(&path).into_iter().collect::<BTreeSet<_>>() {
                ix.path_terms.entry(t).or_default().push(n);
            }
            ix.paths.push(path);
            if size > MOST_FILE || text_total + size > MOST_TEXT {
                continue;
            }
            let Ok(bytes) = repo.object(id) else { continue };
            let Some(text) = as_text(&bytes) else { continue };
            text_total += size;
            let mut counts: BTreeMap<String, u32> = BTreeMap::new();
            for t in tokens(text) {
                *counts.entry(t).or_default() += 1;
            }
            for (t, c) in counts {
                ix.terms.entry(t).or_default().push((n, c));
            }
        }
        ix.card.language = ix
            .languages
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
            .map(|(l, _)| l.clone());
        ix.card.commits = repo.commit_count(commit)?;
        Ok(ix)
    }

    pub fn key(&self) -> (String, String) {
        // a repository's name without case: one index whatever case it shows in
        (self.card.owner.clone(), self.card.name.to_ascii_lowercase())
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Query {
    pub words: Vec<String>,
    pub phrases: Vec<String>,
    pub owner: Option<String>,
    pub repo: Option<String>,
    pub path: Option<String>,
    pub lang: Option<String>,
    pub topic: Option<String>,
}

// the filters a query collects, filled as words are read
struct Filters(Vec<(String, String)>);

fn words(text: &str, f: &mut Filters) -> Vec<String> {
    let mut out = Vec::new();
    for w in text.split_whitespace() {
        if let Some((k, v)) = w.split_once(':') {
            if matches!(k, "owner" | "user" | "repo" | "path" | "lang" | "language" | "topic") && !v.is_empty() {
                f.0.push((k.to_string(), v.to_lowercase()));
                continue;
            }
        }
        out.extend(tokens(w));
    }
    out
}

// words, "quoted phrases", and owner: repo: path: lang: topic:
pub fn parse_query(q: &str) -> Query {
    let mut filters = Filters(Vec::new());
    let mut words_out = Vec::new();
    let mut phrases = Vec::new();
    let mut rest = q;
    loop {
        match rest.find('"') {
            Some(start) => {
                words_out.extend(words(&rest[..start], &mut filters));
                let after = &rest[start + 1..];
                let end = after.find('"').unwrap_or(after.len());
                let phrase = after[..end].trim().to_lowercase();
                if !phrase.is_empty() {
                    words_out.extend(tokens(&phrase));
                    phrases.push(phrase);
                }
                rest = after.get(end + 1..).unwrap_or("");
            }
            None => {
                words_out.extend(words(rest, &mut filters));
                break;
            }
        }
    }
    words_out.sort();
    words_out.dedup();
    let mut q = Query {
        words: words_out,
        phrases,
        ..Default::default()
    };
    for (k, v) in filters.0 {
        match k.as_str() {
            "owner" | "user" => q.owner = Some(v),
            "repo" => {
                // repo:owner/name or repo:name
                match v.split_once('/') {
                    Some((o, n)) => {
                        q.owner = Some(o.to_string());
                        q.repo = Some(n.to_string());
                    }
                    None => q.repo = Some(v),
                }
            }
            "path" => q.path = Some(v),
            "lang" | "language" => q.lang = Some(v),
            _ => q.topic = Some(v),
        }
    }
    q
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RepoHit {
    #[serde(flatten)]
    pub card: Card,
    pub score: f64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RepoHits {
    pub total: usize,
    pub page: usize,
    pub hits: Vec<RepoHit>,
    pub facets: Facets,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HitLine {
    pub number: u32,
    pub text: String,
    // character offsets in the line, [start, end)
    pub ranges: Vec<[u32; 2]>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodeHit {
    pub owner: String,
    pub repo: String,
    pub path: String,
    #[serde(rename = "ref")]
    pub reference: String,
    pub score: f64,
    pub lines: Vec<HitLine>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodeHits {
    pub total: usize,
    pub page: usize,
    pub hits: Vec<CodeHit>,
    pub facets: Facets,
}

#[derive(Default)]
pub struct Index {
    pub repos: BTreeMap<(String, String), RepoIndex>,
}

fn recency(updated: i64, now: i64) -> f64 {
    let days = (now - updated).max(0) as f64 / 86_400.0;
    1.0 + 0.5 * (-days / 90.0).exp()
}

fn page_of<T>(mut all: Vec<T>, page: usize) -> (usize, Vec<T>) {
    let total = all.len();
    let start = (page.max(1) - 1) * PAGE;
    if start >= total {
        return (total, vec![]);
    }
    all.truncate((start + PAGE).min(total));
    (total, all.split_off(start))
}

fn has_lang(path: &str, lang: &str) -> bool {
    language(path).is_some_and(|l| l == lang)
}

impl Index {
    pub fn put(&mut self, ix: RepoIndex) {
        self.repos.insert(ix.key(), ix);
    }

    pub fn remove(&mut self, owner: &str, name: &str) {
        self.repos.remove(&(owner.to_string(), name.to_ascii_lowercase()));
    }

    // each repository's index as a file of its own in `dir`
    pub fn save(ix: &RepoIndex, dir: &Path) -> std::io::Result<()> {
        let name = format!("{}--{}.json", ix.card.owner, ix.card.name.to_ascii_lowercase());
        let tmp = dir.join(format!(".{name}.tmp"));
        std::fs::create_dir_all(dir)?;
        std::fs::write(&tmp, serde_json::to_vec(ix).map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, dir.join(name))
    }

    pub fn forget(owner: &str, name: &str, dir: &Path) {
        let _ = std::fs::remove_file(dir.join(format!("{owner}--{}.json", name.to_ascii_lowercase())));
    }

    pub fn load_one(dir: &Path, owner: &str, name: &str) -> Option<RepoIndex> {
        let b = std::fs::read(dir.join(format!("{owner}--{}.json", name.to_ascii_lowercase()))).ok()?;
        serde_json::from_slice(&b).ok()
    }

    pub fn load(dir: &Path) -> Index {
        let mut ix = Index::default();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "json") {
                if let Some(r) = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<RepoIndex>(&b).ok()) {
                    ix.put(r);
                }
            }
        }
        ix
    }

    // Repositories: every word in the name, topics, description or owner;
    // the name counts most, then topics, the description, the owner, and
    // recent ones a little more
    pub fn repos(&self, q: &str, page: usize, now: i64) -> RepoHits {
        self.repos_by(q, page, now, false)
    }

    // the same, those with the most stars first when `stars`
    pub fn repos_by(&self, q: &str, page: usize, now: i64, stars: bool) -> RepoHits {
        let q = parse_query(q);
        let mut hits = Vec::new();
        for r in self.repos.values() {
            let c = &r.card;
            if q.owner.as_ref().is_some_and(|o| &c.owner != o)
                || q.repo.as_ref().is_some_and(|n| !c.name.eq_ignore_ascii_case(n))
                || q.topic.as_ref().is_some_and(|t| !c.topics.contains(t))
            {
                continue;
            }
            if q.lang.as_ref().is_some_and(|l| !r.paths.iter().any(|p| has_lang(p, l))) {
                continue;
            }
            let lname = c.name.to_ascii_lowercase();
            let name_terms: BTreeSet<String> = tokens(&c.name).into_iter().collect();
            let desc_terms: BTreeSet<String> = tokens(&c.description).into_iter().collect();
            let topic_terms: BTreeSet<String> = c.topics.iter().flat_map(|t| tokens(t)).collect();
            let desc_low = c.description.to_lowercase();
            let mut score: f64 = 0.0;
            let mut all = true;
            for w in &q.words {
                let mut s: f64 = 0.0;
                if lname == *w {
                    s += 20.0;
                } else if name_terms.contains(w) {
                    s += 10.0;
                } else if lname.contains(w.as_str()) {
                    s += 6.0;
                }
                if topic_terms.contains(w) || c.topics.contains(w) {
                    s += 5.0;
                }
                if desc_terms.contains(w) {
                    s += 3.0;
                }
                if c.owner.contains(w.as_str()) {
                    s += 3.0;
                }
                if s == 0.0 {
                    all = false;
                    break;
                }
                score += s;
            }
            if !all || q.phrases.iter().any(|p| !desc_low.contains(p) && !c.name.contains(p.as_str())) {
                continue;
            }
            hits.push(RepoHit {
                card: c.clone(),
                score: (score.max(1.0) * recency(c.updated, now) * 100.0).round() / 100.0,
            });
        }
        // no words: every repository, most recently changed first
        let listing = q.words.is_empty() && q.phrases.is_empty();
        hits.sort_by(|a, b| {
            let by_score = if listing { std::cmp::Ordering::Equal } else { b.score.total_cmp(&a.score) };
            let by_stars = if stars { b.card.stars.cmp(&a.card.stars) } else { std::cmp::Ordering::Equal };
            by_stars
                .then(by_score)
                .then(b.card.updated.cmp(&a.card.updated))
                .then((&a.card.owner, &a.card.name).cmp(&(&b.card.owner, &b.card.name)))
        });
        let mut facets = Facets::default();
        for h in &hits {
            *facets.owners.entry(h.card.owner.clone()).or_default() += 1;
            if let Some(l) = &h.card.language {
                *facets.languages.entry(l.clone()).or_default() += 1;
            }
        }
        let (total, hits) = page_of(hits, page);
        RepoHits {
            total,
            page: page.max(1),
            hits,
            facets,
        }
    }

    // Code: files holding every word (and phrase), matches in paths and
    // file names first, rarer words counting more. `open` gives a
    // repository to read lines from.
    pub fn code(&self, q: &str, page: usize, open: &dyn Fn(&str, &str) -> Option<Repo>) -> CodeHits {
        let q = parse_query(q);
        let empty = CodeHits {
            total: 0,
            page: page.max(1),
            hits: vec![],
            facets: Facets::default(),
        };
        if q.words.is_empty() {
            return empty;
        }
        let files: usize = self.repos.values().map(|r| r.paths.len()).sum::<usize>().max(1);
        let mut df: BTreeMap<&str, usize> = BTreeMap::new();
        for r in self.repos.values() {
            for w in &q.words {
                let n = r.terms.get(w).map_or(0, |v| v.len()) + r.path_terms.get(w).map_or(0, |v| v.len());
                *df.entry(w.as_str()).or_default() += n;
            }
        }
        let idf = |w: &str| (1.0 + files as f64 / (1 + df.get(w).copied().unwrap_or(0)) as f64).ln();
        let mut scored: Vec<(f64, &RepoIndex, u32)> = Vec::new();
        for r in self.repos.values() {
            let c = &r.card;
            if q.owner.as_ref().is_some_and(|o| &c.owner != o)
                || q.repo.as_ref().is_some_and(|n| !c.name.eq_ignore_ascii_case(n))
                || q.topic.as_ref().is_some_and(|t| !c.topics.contains(t))
            {
                continue;
            }
            let mut per: BTreeMap<u32, (f64, usize)> = BTreeMap::new();
            for w in &q.words {
                let mut seen = BTreeSet::new();
                for &(f, n) in r.terms.get(w).into_iter().flatten() {
                    let e = per.entry(f).or_default();
                    e.0 += (1.0 + (n as f64).ln()) * idf(w);
                    seen.insert(f);
                }
                for &f in r.path_terms.get(w).into_iter().flatten() {
                    let p = &r.paths[f as usize];
                    let file = p.rsplit('/').next().unwrap_or(p);
                    let in_name = tokens(file).contains(w);
                    let e = per.entry(f).or_default();
                    e.0 += idf(w) * if in_name { 5.0 } else { 3.0 };
                    seen.insert(f);
                }
                for f in seen {
                    per.entry(f).or_default().1 += 1;
                }
            }
            for (f, (s, matched)) in per {
                let p = &r.paths[f as usize];
                if matched < q.words.len()
                    || q.path.as_ref().is_some_and(|x| !p.to_lowercase().contains(x.as_str()))
                    || q.lang.as_ref().is_some_and(|l| !has_lang(p, l))
                {
                    continue;
                }
                scored.push((s, r, f));
            }
        }
        scored.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then((&a.1.card.owner, &a.1.card.name, &a.1.paths[a.2 as usize]).cmp(&(
                    &b.1.card.owner,
                    &b.1.card.name,
                    &b.1.paths[b.2 as usize],
                )))
        });
        // phrases are checked in the text itself, for the best files only
        let mut opened: BTreeMap<(String, String), Option<Repo>> = BTreeMap::new();
        let mut text_of = |r: &RepoIndex, f: u32| -> Option<String> {
            let repo = opened
                .entry(r.key())
                .or_insert_with(|| open(&r.card.owner, &r.card.name))
                .as_ref()?;
            let commit = gix::ObjectId::from_hex(r.commit.as_bytes()).ok()?;
            let id = repo.path_id(commit, &r.paths[f as usize]).ok()??;
            let bytes = repo.object(id).ok()?;
            as_text(&bytes).map(str::to_string)
        };
        let mut kept: Vec<(f64, &RepoIndex, u32, Option<String>)> = Vec::new();
        for (s, r, f) in scored {
            if !q.phrases.is_empty() {
                if kept.len() >= MOST_CHECKED {
                    break;
                }
                let Some(t) = text_of(r, f) else { continue };
                let low = t.to_lowercase();
                if !q.phrases.iter().all(|p| low.contains(p.as_str())) {
                    continue;
                }
                kept.push((s, r, f, Some(t)));
            } else {
                kept.push((s, r, f, None));
            }
        }
        let mut facets = Facets::default();
        for (_, r, f, _) in &kept {
            *facets.owners.entry(r.card.owner.clone()).or_default() += 1;
            if let Some(l) = language(&r.paths[*f as usize]) {
                *facets.languages.entry(l.to_string()).or_default() += 1;
            }
        }
        let (total, shown) = page_of(kept, page);
        let mut hits = Vec::new();
        for (s, r, f, text) in shown {
            let text = text.or_else(|| text_of(r, f)).unwrap_or_default();
            hits.push(CodeHit {
                owner: r.card.owner.clone(),
                repo: r.card.name.clone(),
                path: r.paths[f as usize].clone(),
                reference: r.card.default_branch.clone(),
                score: (s * 100.0).round() / 100.0,
                lines: lines_matching(&text, &q),
            });
        }
        CodeHits {
            total,
            page: page.max(1),
            hits,
            facets,
        }
    }
}

// the first lines holding a word or phrase, with where in each
pub fn lines_matching(text: &str, q: &Query) -> Vec<HitLine> {
    let mut needles: Vec<&str> = q.phrases.iter().map(String::as_str).collect();
    needles.extend(q.words.iter().map(String::as_str));
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let low: Vec<char> = line.chars().flat_map(|c| c.to_lowercase()).collect();
        // offsets are of the line as it is, which lowercasing kept one to one
        // for all but a few letters; those lines show without ranges
        let same = low.len() == line.chars().count();
        let mut ranges = Vec::new();
        for n in &needles {
            let nc: Vec<char> = n.chars().collect();
            if nc.is_empty() || nc.len() > low.len() {
                continue;
            }
            let mut j = 0;
            while j + nc.len() <= low.len() {
                if low[j..j + nc.len()] == nc[..] {
                    ranges.push([j as u32, (j + nc.len()) as u32]);
                    j += nc.len();
                } else {
                    j += 1;
                }
            }
        }
        if ranges.is_empty() {
            continue;
        }
        ranges.sort();
        let mut merged: Vec<[u32; 2]> = Vec::new();
        for r in ranges {
            match merged.last_mut() {
                Some(m) if r[0] <= m[1] => m[1] = m[1].max(r[1]),
                _ => merged.push(r),
            }
        }
        out.push(HitLine {
            number: i as u32 + 1,
            text: line.chars().take(500).collect(),
            ranges: if same { merged } else { vec![] },
        });
        if out.len() == MOST_LINES {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_split_as_code_is_written() {
        let t = tokens("fn parseHTTPRequest(my_value: u32) -> PackBuilder");
        for w in ["fn", "parsehttprequest", "parse", "my_value", "my", "value", "u32", "packbuilder", "pack", "builder"] {
            assert!(t.contains(&w.to_string()), "{w}: {t:?}");
        }
        assert!(!t.contains(&"x".to_string()));
    }

    #[test]
    fn queries_have_words_phrases_and_filters() {
        let q = parse_query(r#"owner:ann lang:rust "signed tip" record repo:ann/demo"#);
        assert_eq!(q.owner.as_deref(), Some("ann"));
        assert_eq!(q.repo.as_deref(), Some("demo"));
        assert_eq!(q.lang.as_deref(), Some("rust"));
        assert_eq!(q.phrases, vec!["signed tip"]);
        assert_eq!(q.words, vec!["record", "signed", "tip"]);
    }

    #[test]
    fn lines_show_where_words_are() {
        let q = parse_query("tip");
        let l = lines_matching("a\nthe Tip of tips\nb", &q);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].number, 2);
        assert_eq!(l[0].ranges, vec![[4, 7], [11, 14]]);
    }

    fn card(owner: &str, name: &str, desc: &str, topics: &[&str], updated: i64) -> Card {
        Card {
            owner: owner.into(),
            name: name.into(),
            description: desc.into(),
            topics: topics.iter().map(|s| s.to_string()).collect(),
            updated,
            ..Default::default()
        }
    }

    #[test]
    fn repositories_rank_by_name_then_topics_then_description() {
        let mut ix = Index::default();
        for c in [
            card("ann", "storage", "keeps files", &[], 0),
            card("bob", "notes", "a storage tool", &[], 0),
            card("cat", "tool", "things", &["storage"], 0),
            card("dan", "other", "nothing here", &[], 0),
        ] {
            ix.put(RepoIndex { card: c, ..Default::default() });
        }
        let h = ix.repos("storage", 1, 0);
        let names: Vec<_> = h.hits.iter().map(|x| x.card.name.as_str()).collect();
        assert_eq!(names, vec!["storage", "tool", "notes"]);
        assert_eq!(h.total, 3);
        assert_eq!(ix.repos("owner:bob", 1, 0).hits.len(), 1);
        assert_eq!(ix.repos("topic:storage", 1, 0).hits[0].card.name, "tool");
        assert_eq!(ix.repos("storage files", 1, 0).total, 1);
    }
}
