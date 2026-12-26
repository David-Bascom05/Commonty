//! The build job: the workflow a site starts with (docs/design/compute.md,
//! Deploying). It is an ordinary CI workflow, kept in the repository, so the
//! VM, its firewall and who may run it are CI's (docs/design/ci.md). It holds
//! no secret and only leaves files behind: what is published is decided on
//! the member's device ([`crate::pack`]).

use crate::detect::Plan;
use crate::rules::name_ok;

/// The artifact the job leaves the built files in.
pub const ARTIFACT: &str = "commonty-site";
pub const MINUTES: u32 = 20;

/// A string in the workflow. JSON's are YAML's too, and nothing in one can
/// start a key or a step.
fn text(s: &str) -> Result<String, String> {
    if s.contains("${{") || s.contains("}}") {
        return Err(format!("{s}: ${{{{ }}}} is not taken here: change the workflow itself"));
    }
    if s.chars().any(|c| c.is_control() && c != '\n') || s.len() > 4_096 {
        return Err("a command is plain text of at most 4,096 bytes".into());
    }
    serde_json::to_string(s).map_err(|e| e.to_string())
}

/// A branch's name where the workflow takes a pattern: it matches itself only.
pub fn exactly(branch: &str) -> String {
    branch.chars().flat_map(|c| "\\*?+[]!".contains(c).then_some('\\').into_iter().chain([c])).collect()
}

const SECRETS: &str = "    # The site's secrets, kept by its Site tab";
const SECRETS_END: &str = "    # The end of the site's secrets";

/// The workflow with its build given `names`, each from the environment the
/// run is for: a pull request's from `preview`, a push's from `production`.
/// Only the lines between two marks are written, so whatever else the member
/// changed stays. None when there is no place for them.
pub fn with_secrets(text: &str, names: &[String]) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let at = |what: &str| {
        let mut found = lines.iter().enumerate().filter(|(_, l)| l.trim_end() == what).map(|(n, _)| n);
        found.next().filter(|_| found.next().is_none())
    };
    let (from, to) = match (at(SECRETS), at(SECRETS_END)) {
        (Some(from), Some(end)) if from < end => (from, end + 1),
        (None, None) if names.is_empty() => return Some(text.into()),
        (None, None) => at("  build:").map(|n| (n + 1, n + 1))?,
        _ => return None,
    };
    let mut out: Vec<String> = lines[..from].iter().map(|l| l.to_string()).collect();
    if !names.is_empty() {
        out.push(SECRETS.into());
        out.push("    environment: ${{ github.event_name == 'pull_request' && 'preview' || 'production' }}".into());
        out.push("    env:".into());
        out.extend(names.iter().map(|n| format!("      {n}: ${{{{ secrets.{n} }}}}")));
        out.push(SECRETS_END.into());
    }
    out.extend(lines[to..].iter().map(|l| l.to_string()));
    Some(out.join("\n") + "\n")
}

/// `production` is the branch whose pushes go live.
pub fn workflow(plan: &Plan, production: &str) -> Result<String, String> {
    if plan.output != "." && !name_ok(&plan.output) {
        return Err(format!("{}: the output folder is one inside the repository", plan.output));
    }
    let mut steps = String::from("      - uses: actions/checkout@v4\n");
    if let Some((path, lock)) = plan.cache {
        steps += &format!(
            "      - uses: actions/cache@v4\n        with:\n          path: {}\n          key: site-${{{{ hashFiles({}) }}}}\n          restore-keys: site-\n",
            text(path)?,
            format_args!("'{lock}'"),
        );
    }
    for (name, command) in [("Install", &plan.install), ("Build", &plan.build)] {
        if let Some(c) = command {
            steps += &format!("      - name: {name}\n        run: {}\n", text(c)?);
        }
    }
    Ok(format!(
        "# Builds the site at each push. Pushes to the branch below go live; a pull
# request gets a preview.
name: Site
on:
  push:
    branches: [{branch}]
  pull_request:
permissions:
  contents: read
jobs:
  build:
    runs-on: ubuntu-latest
    timeout-minutes: {MINUTES}
    steps:
{steps}      - uses: actions/upload-artifact@v4
        with:
          name: {ARTIFACT}
          path: {output}
          include-hidden-files: true
          if-no-files-found: error
",
        branch = text(&exactly(production))?,
        output = text(&plan.output)?,
    ))
}
