//! The build job: the workflow a site starts with (docs/design/compute.md,
//! Deploying). It is an ordinary CI workflow, kept in the repository, so the
//! VM, its firewall and who may run it are CI's (docs/design/ci.md). It holds
//! no secret and only leaves files behind: what is published is decided on
//! the member's device ([`crate::pack`]).

use crate::detect::{Plan, Server};
use crate::rules::name_ok;

/// The artifact the job leaves the built files in.
pub const ARTIFACT: &str = "commonty-site";
/// The one it leaves what runs in, as one archive nobody but the server's own
/// VM opens.
pub const SERVER_ARTIFACT: &str = "commonty-site-server";
pub const SERVER_FILE: &str = "server.tar.gz";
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
    // a server may have no file that is served without it
    let files = !(plan.output.is_empty() && plan.server.is_some());
    if files && plan.output != "." && !name_ok(&plan.output) {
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
    if let Some(server) = &plan.server {
        steps += &keep(server, &plan.folder, &within)?;
    }
    if files {
        // a server's build may have none this time
        let none = if plan.server.is_some() { "ignore" } else { "error" };
        steps += &format!("      - uses: actions/upload-artifact@v4\n        with:\n          name: {ARTIFACT}\n          path: {}\n          include-hidden-files: true\n          if-no-files-found: {none}\n", text(&output)?);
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
{steps}",
        branch = text(&exactly(production))?,
    ))
}

/// The steps that leave what runs, as one archive.
fn keep(server: &Server, folder: &str, within: &str) -> Result<String, String> {
    let mut steps = String::new();
    if let Some(c) = &server.gather {
        steps += &format!("      - name: Gather\n        run: {}\n{within}", text(c)?);
    }
    let from = match server.alone.as_deref() {
        None => "./".to_string(),
        Some(a) if name_ok(a) && !folder.is_empty() => format!("./{folder}/{a}"),
        Some(a) if name_ok(a) => format!("./{a}"),
        Some(a) => return Err(format!("{a}: the server's folder is one inside the repository")),
    };
    // the name in the shell's own quotes, whatever is in it
    let from = format!("'{}'", from.replace('\'', "'\\''"));
    let pack = format!("mkdir -p .commonty\ntar --create --gzip --file .commonty/{SERVER_FILE} --exclude=./.git --exclude=./.commonty --directory {from} .");
    steps += &format!("      - name: Keep the server\n        run: {}\n", text(&pack)?);
    steps += &format!("      - uses: actions/upload-artifact@v4\n        with:\n          name: {SERVER_ARTIFACT}\n          path: .commonty/{SERVER_FILE}\n          include-hidden-files: true\n          if-no-files-found: error\n");
    Ok(steps)
}
