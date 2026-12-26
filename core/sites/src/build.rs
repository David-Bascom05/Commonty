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
fn exactly(branch: &str) -> String {
    branch.chars().flat_map(|c| "\\*?+[]!".contains(c).then_some('\\').into_iter().chain([c])).collect()
}

/// `production` is the branch whose pushes go live.
pub fn workflow(plan: &Plan, production: &str) -> Result<String, String> {
    if plan.output != "." && !name_ok(&plan.output) {
        return Err(format!("{}: the folder with the built files is one inside the repository", plan.output));
    }
    if !plan.folder.is_empty() && !name_ok(&plan.folder) {
        return Err(format!("{}: the site's folder is one inside the repository", plan.folder));
    }
    let output = match (plan.folder.as_str(), plan.output.as_str()) {
        ("", o) => o.to_string(),
        (f, ".") => f.to_string(),
        (f, o) => format!("{f}/{o}"),
    };
    // in a folder, or beside the workspace it is of
    let locks = if plan.folder.is_empty() { "" } else { "**/" };
    let within = if plan.folder.is_empty() { String::new() } else { format!("        working-directory: {}\n", text(&plan.folder)?) };
    let mut steps = String::from("      - uses: actions/checkout@v4\n");
    if let Some((path, lock)) = plan.cache {
        steps += &format!(
            "      - uses: actions/cache@v4\n        with:\n          path: {}\n          key: site-${{{{ hashFiles({}) }}}}\n          restore-keys: site-\n",
            text(path)?,
            format_args!("'{locks}{lock}'"),
        );
    }
    for (name, command) in [("Install", &plan.install), ("Build", &plan.build)] {
        if let Some(c) = command {
            steps += &format!("      - name: {name}\n        run: {}\n{within}", text(c)?);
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
        output = text(&output)?,
    ))
}
