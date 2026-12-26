//! The workflow a site starts with (commonty-sites) is one this CI runs: a
//! push of the production branch and a pull request start it, another
//! branch's push does not, and it asks for nothing but the code.

use commonty_ci_workflow::event::{fires, Event, Repo};
use commonty_ci_workflow::workflow::parse;
use commonty_sites::build::workflow;
use commonty_sites::detect::{detect, served};

#[test]
fn a_sites_workflow_runs_here_with_no_secret() {
    let package = r#"{"scripts":{"build":"astro build"},"dependencies":{"astro":"5"}}"#;
    let plans = [
        detect(&["package.json", "pnpm-lock.yaml"], |n| (n == "package.json").then(|| package.into())).unwrap(),
        detect(&["index.html"], |_| None).unwrap(),
        served(&["package.json"], |_| Some(r#"{"dependencies":{"next":"16"}}"#.into())).unwrap(),
    ];
    for plan in plans {
        // a branch named to break out of its place in the file
        let branch = "it's-\"live\",#yes";
        let text = workflow(&plan, branch).unwrap();
        let w = parse(".commonty/workflows/site.yml", text.as_bytes()).unwrap_or_else(|e| panic!("{e}\n{text}"));
        let [job] = w.jobs.as_slice() else { panic!("one job\n{text}") };
        assert!(!job.secrets && !job.oidc && job.environment.is_none());
        assert_eq!(job.runs_on, ["ubuntu-latest"]);
        let Some(on) = w.trigger("push") else { panic!("no push\n{text}") };
        assert_eq!(on.branches.as_deref(), Some(&[branch.to_string()][..]));
        assert!(w.trigger("pull_request").is_some());
    }
    let plan = detect(&["index.html"], |_| None).unwrap();
    let repo = Repo { owner: "ann".into(), name: "blog".into(), default_branch: "main".into(), public: true };
    let push = |b: &str| Event::push(&repo, &format!("refs/heads/{b}"), &"0".repeat(40), &"a".repeat(40), false, "ann", None, vec![]);
    // a branch's name may hold what is a pattern in a filter
    for (live, other) in [("main", "other"), ("c++", "cc"), ("!main", "other")] {
        let w = parse(".commonty/workflows/site.yml", workflow(&plan, live).unwrap().as_bytes()).unwrap();
        assert_eq!((fires(&w, &push(live)), fires(&w, &push(other))), (Ok(true), Ok(false)), "{live}");
    }
}
