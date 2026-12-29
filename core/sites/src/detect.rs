//! What a repository is built with, found from its top folder or one in it.
//! Only files are read, nothing of the repository's is run.

use crate::record::Start;
use crate::rules::Rules;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// As people call it; None when no framework was found.
    pub framework: Option<&'static str>,
    pub install: Option<String>,
    pub build: Option<String>,
    /// The repository's folder it is built in, "" for the repository itself.
    pub folder: String,
    /// The folder in that one the files are in once built, "." for itself.
    pub output: String,
    /// Where the package manager keeps what it downloaded, and the file that
    /// says when that is out of date.
    pub cache: Option<(&'static str, &'static str)>,
    pub rules: Rules,
    /// What answers the paths that are no file; None for files alone.
    pub server: Option<Server>,
}

/// The part of a build that runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    /// Run after the build, to put what it made where the two below say.
    pub gather: Option<String>,
    /// The folder that is all it needs, in the one it is built in. None: the
    /// whole repository as the build left it, for one that reads its packages
    /// when it runs.
    pub alone: Option<String>,
    pub start: Start,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Not {
    /// It makes pages when they are asked for ([`served`]). What to change for
    /// a static one.
    NeedsServer(&'static str, &'static str),
    /// Nothing known: the member says what to run.
    Unknown,
}

struct Framework {
    package: &'static str,
    name: &'static str,
    /// Run when the repository has no build script.
    command: &'static str,
    output: &'static str,
    /// Only folders where every file has its hash in its name. Not Vite's
    /// `assets/`: files copied from `public/assets/` land in it as they are.
    hashed: &'static str,
    /// It routes in the page.
    app: bool,
}

const fn framework(package: &'static str, name: &'static str, command: &'static str, output: &'static str) -> Framework {
    Framework { package, name, command, output, hashed: "", app: false }
}

// the first found counts: those that use Vite come before it
const FRAMEWORKS: [Framework; 11] = [
    Framework { hashed: "_next/static/", ..framework("next", "Next.js", "next build", "out") },
    Framework { hashed: "_nuxt/", ..framework("nuxt", "Nuxt", "nuxt generate", ".output/public") },
    Framework { hashed: "_astro/", ..framework("astro", "Astro", "astro build", "dist") },
    Framework { hashed: "_app/immutable/", ..framework("@sveltejs/kit", "SvelteKit", "vite build", "build") },
    framework("gatsby", "Gatsby", "gatsby build", "public"),
    framework("@docusaurus/core", "Docusaurus", "docusaurus build", "build"),
    framework("vitepress", "VitePress", "vitepress build", ".vitepress/dist"),
    framework("@11ty/eleventy", "Eleventy", "eleventy", "_site"),
    Framework { app: true, ..framework("react-scripts", "Create React App", "react-scripts build", "build") },
    Framework { app: true, ..framework("vite", "Vite", "vite build", "dist") },
    Framework { app: true, ..framework("parcel", "Parcel", "parcel build", "dist") },
];

const CONFIGS: [&str; 4] = ["js", "mjs", "ts", "cjs"];

/// Whether a config file sets `key` to `value`, read as text: quotes and
/// spaces aside.
fn sets(text: &str, key: &str, value: &str) -> bool {
    let bare: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '`'))
        .collect();
    bare.contains(&format!("{key}:{value}"))
}

fn package(has: &dyn Fn(&str) -> bool, read: &dyn Fn(&str) -> Option<String>) -> Option<Value> {
    has("package.json").then(|| read("package.json")).flatten().and_then(|t| serde_json::from_str(&t).ok())
}

fn uses(package: &Value, name: &str) -> bool {
    ["dependencies", "devDependencies"].iter().any(|d| package[*d].get(name).is_some())
}

fn config(stem: &str, has: &dyn Fn(&str) -> bool, read: &dyn Fn(&str) -> Option<String>) -> String {
    CONFIGS.iter().map(|e| format!("{stem}.{e}")).filter(|n| has(n)).find_map(|n| read(&n)).unwrap_or_default()
}

/// (runs a script or program, installs, cache)
fn manager(package: &Value, has: &dyn Fn(&str) -> bool) -> (&'static str, &'static str, Option<(&'static str, &'static str)>) {
    let named = package["packageManager"].as_str().unwrap_or("");
    let is = |name: &str, lock: &str| if named.is_empty() { has(lock) } else { named.split('@').next() == Some(name) };
    if is("pnpm", "pnpm-lock.yaml") {
        ("pnpm", "corepack enable && pnpm install --frozen-lockfile", Some(("~/.local/share/pnpm/store", "pnpm-lock.yaml")))
    } else if is("yarn", "yarn.lock") {
        ("yarn", "corepack enable && yarn install --immutable || yarn install --frozen-lockfile", Some(("~/.cache/yarn", "yarn.lock")))
    } else if is("bun", "bun.lock") || (named.is_empty() && has("bun.lockb")) {
        ("bun", "npm install --global bun && bun install --frozen-lockfile", Some(("~/.bun/install/cache", "bun.lock*")))
    } else if has("package-lock.json") {
        ("npm", "npm ci", Some(("~/.npm", "package-lock.json")))
    } else {
        ("npm", "npm install", None)
    }
}

/// What a workspace keeps in its top folder for all the packages in it.
pub const LOCKS: [&str; 5] = ["pnpm-lock.yaml", "yarn.lock", "bun.lock", "bun.lockb", "package-lock.json"];

/// `files` are the names in the folder it is built in; `read` gives one's text.
pub fn detect(files: &[&str], read: impl Fn(&str) -> Option<String>) -> Result<Plan, Not> {
    let has = |n: &str| files.contains(&n);
    let plain = |framework, install: Option<&str>, build: Option<&str>, output: &str| Plan {
        framework,
        folder: String::new(),
        install: install.map(Into::into),
        build: build.map(Into::into),
        output: output.into(),
        cache: None,
        rules: Rules::default(),
        server: None,
    };
    if let Some(package) = package(&has, &read) {
        let uses = |p: &str| uses(&package, p);
        let found = FRAMEWORKS.iter().find(|f| uses(f.package));
        let script = package["scripts"]["build"].as_str().is_some();
        if let Some(f) = found {
            let config = |stem: &str| config(stem, &has, &read);
            match f.package {
                "next" if !sets(&config("next.config"), "output", "export") => {
                    return Err(Not::NeedsServer(f.name, "set output: \"export\" in next.config"));
                }
                "astro" if sets(&config("astro.config"), "output", "server") => {
                    return Err(Not::NeedsServer(f.name, "set output: \"static\" in astro.config"));
                }
                "@sveltejs/kit" if !uses("@sveltejs/adapter-static") => {
                    return Err(Not::NeedsServer(f.name, "use @sveltejs/adapter-static"));
                }
                _ => {}
            }
        }
        if found.is_some() || script {
            let (run, install, cache) = manager(&package, &has);
            // Nuxt's own build script makes a server; generate makes files
            let build = match found {
                Some(f) if !script || f.package == "nuxt" => format!("npx {}", f.command),
                _ => format!("{run} run build"),
            };
            return Ok(Plan {
                framework: found.map(|f| f.name),
                folder: String::new(),
                install: Some(install.into()),
                build: Some(build),
                output: found.map_or("dist", |f| f.output).into(),
                cache,
                rules: Rules {
                    hashed: found.map(|f| f.hashed).filter(|h| !h.is_empty()).map(String::from).into_iter().collect(),
                    fallback: found.filter(|f| f.app).map(|_| "index.html".into()),
                    ..Rules::default()
                },
                server: None,
            });
        }
    }
    if ["hugo.toml", "hugo.yaml", "hugo.json"].iter().any(|f| has(f)) {
        Ok(plain(Some("Hugo"), None, Some("hugo --minify"), "public"))
    } else if has("_config.yml") && has("Gemfile") {
        Ok(plain(Some("Jekyll"), Some("bundle install"), Some("bundle exec jekyll build"), "_site"))
    } else if has("mkdocs.yml") {
        let install = if has("requirements.txt") { "pip install -r requirements.txt" } else { "pip install mkdocs" };
        Ok(plain(Some("MkDocs"), Some(install), Some("mkdocs build"), "site"))
    } else if has("index.html") {
        Ok(plain(None, None, None, "."))
    } else if has("public") {
        Ok(plain(None, None, None, "public"))
    } else {
        Err(Not::Unknown)
    }
}

/// What a repository is built with where a site may have a server: files alone
/// if they are enough, and a server for one that has something to start and
/// nothing that makes files. `packages`: it is one of a workspace's, installed
/// with the others.
pub fn either(files: &[&str], packages: bool, read: impl Fn(&str) -> Option<String>) -> Result<Plan, Not> {
    let alone = detect(files, &read);
    // Nuxt makes a server unless its build is said to make files; a page at the
    // top is a site as it is, whatever shows it while it is written
    let nuxt = || package(&|n| files.contains(&n), &read).is_some_and(|p| !p["scripts"]["build"].as_str().is_some_and(|b| b.contains("generate")));
    let enough = |p: &Plan| if p.framework == Some("Nuxt") { !nuxt() } else { p.framework.is_some() || p.build.is_some() || p.output == "." };
    if alone.as_ref().is_ok_and(enough) {
        return alone;
    }
    match served(files, &read) {
        // its standalone folder is laid out otherwise in a workspace: all of it
        // is kept instead, and Next.js answers for its files itself
        Some(p) if packages && p.framework == Some("Next.js") => Ok(Plan {
            build: p.build.map(|b| b.trim_start_matches("NEXT_PRIVATE_STANDALONE=true ").into()),
            output: String::new(),
            server: Some(Server { gather: None, alone: None, start: Start { folder: String::new(), command: "npx next start -H 0.0.0.0".into() } }),
            ..p
        }),
        Some(p) => Ok(p),
        None => alone.map_err(|not| match not {
            Not::NeedsServer(name @ "Astro", _) => Not::NeedsServer(name, "add @astrojs/node with mode: \"standalone\""),
            Not::NeedsServer(name @ "SvelteKit", _) => Not::NeedsServer(name, "use @sveltejs/adapter-node"),
            other => other,
        }),
    }
}

/// Where a build's files are put when they are in more than one place.
const GATHERED: &str = ".commonty/site";

/// Next.js leaves a server that runs alone, but its files beside it. They go in
/// with it too: under a `basePath` only the server knows their addresses.
const NEXT: &str = "mkdir -p .commonty/site/_next .next/standalone/.next
cp -r .next/static .commonty/site/_next/
cp -r .next/static .next/standalone/.next/
if [ -d public ]; then cp -r public/. .commonty/site/; cp -r public .next/standalone/; fi";

/// How a repository that makes pages when they are asked for is built and
/// run, for one [`detect`] says needs a server, or that has a `start` script
/// and no framework. None when nothing says how to start it.
///
/// The server listens on `PORT`, on every address, and is told of the visitor's
/// own address and host in the usual `x-forwarded-` headers.
pub fn served(files: &[&str], read: impl Fn(&str) -> Option<String>) -> Option<Plan> {
    let has = |n: &str| files.contains(&n);
    let package = package(&has, &read)?;
    let uses = |p: &str| uses(&package, p);
    let script = |s: &str| package["scripts"][s].as_str().is_some();
    let (run, install, cache) = manager(&package, &has);
    let build = |command: &str| if script("build") { format!("{run} run build") } else { format!("npx {command}") };
    let plan = |name: Option<&'static str>, build: Option<String>, output: &str, alone: Option<&str>, start: &str| Plan {
        framework: name,
        install: Some(install.into()),
        build,
        folder: String::new(),
        output: output.into(),
        cache,
        rules: Rules { hashed: FRAMEWORKS.iter().find(|f| Some(f.name) == name).map(|f| f.hashed.to_string()).filter(|h| !h.is_empty()).into_iter().collect(), ..Rules::default() },
        server: Some(Server { gather: None, alone: alone.map(Into::into), start: Start { folder: String::new(), command: start.into() } }),
    };
    if uses("next") {
        // what `output: "standalone"` sets, without a change to the repository
        let built = format!("NEXT_PRIVATE_STANDALONE=true {}", build("next build"));
        let mut p = plan(Some("Next.js"), Some(built), GATHERED, Some(".next/standalone"), "HOSTNAME=0.0.0.0 node server.js");
        if let Some(s) = &mut p.server {
            s.gather = Some(NEXT.into());
        }
        return Some(p);
    }
    if uses("nuxt") {
        return Some(plan(Some("Nuxt"), Some("npx nuxt build".into()), ".output/public", Some(".output"), "node server/index.mjs"));
    }
    if uses("astro") {
        let config = config("astro.config", &has, &read);
        // its other mode is a part of someone's own server
        let ready = uses("@astrojs/node") && sets(&config, "mode", "standalone");
        return ready.then(|| plan(Some("Astro"), Some(build("astro build")), "dist/client", None, "HOST=0.0.0.0 node dist/server/entry.mjs"));
    }
    if uses("@sveltejs/kit") {
        let start = "PROTOCOL_HEADER=x-forwarded-proto HOST_HEADER=x-forwarded-host node build";
        return uses("@sveltejs/adapter-node").then(|| plan(Some("SvelteKit"), Some(build("vite build")), "build/client", None, start));
    }
    if FRAMEWORKS.iter().any(|f| uses(f.package)) || !script("start") {
        return None;
    }
    Some(plan(None, script("build").then(|| build("")), "", None, "npm start"))
}
