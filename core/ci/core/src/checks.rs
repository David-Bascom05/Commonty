//! When a check counts for a required check (docs/design/ci.md, Checks;
//! git.md, Branch protection), proved on this code (proofs/code/ci-lean):
//! only a check signed by the runner its run was assigned to, the assignment
//! signed by an assigner the reader trusts (the controller, or the
//! repository owner's device for a job sent to the owner's own box), its
//! repository, commit, workflow, name, run and attempt the assignment's,
//! passed, and, when the rule asks, not run on a machine the pull request's
//! author owns.

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub struct CheckFacts {
    /// the check's signature verifies under the assignment's runner key
    pub signed_by_assigned_runner: bool,
    pub assignment_trusted: bool,
    pub matches_assignment: bool,
    pub passed: bool,
    pub authors_machine: bool,
    pub elsewhere_required: bool,
}

pub fn check_counts(f: CheckFacts) -> bool {
    f.signed_by_assigned_runner
        && f.assignment_trusted
        && f.matches_assignment
        && f.passed
        && !(f.elsewhere_required && f.authors_machine)
}
