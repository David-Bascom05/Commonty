// What a push needs on top of the access ladder (docs/design/git.md, and
// accounts.md, Access): Git's own rules narrow what a rung allows, never
// widen it. Branch protection and per-folder write rules come later; the
// hooks are here so the box and the device ask them already, and with no
// rules a push needs Write and nothing more.

// the rung a change needs, in the ladder's order
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Write,
    Manage,
}

// a repository's own rules (none yet: protected branches and folder rules
// will be listed here)
#[derive(Clone, Debug, Default)]
pub struct Rules {
    // branches only a Manage rung may move (later: who, how)
    pub protected: Vec<Vec<u8>>,
}

fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

fn listed(v: &Vec<Vec<u8>>, r: &[u8]) -> bool {
    let mut i = 0;
    while i < v.len() {
        if same(&v[i], r) {
            return true;
        }
        i += 1;
    }
    false
}

// the rung moving `refname` needs; a forced move of a protected branch, or
// deleting one, is Manage's
pub fn ref_need(rules: &Rules, refname: &[u8]) -> Need {
    if listed(&rules.protected, refname) {
        Need::Manage
    } else {
        Need::Write
    }
}

// whether the rules let a push touch these paths (later: per-folder rules);
// today every path is the repository's, so all are allowed
pub fn paths_allowed(_rules: &Rules, _paths: &[Vec<u8>]) -> bool {
    true
}
