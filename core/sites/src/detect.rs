//! What a repository is built with, found from its top folder or one in it.
//! Only files are read, nothing of the repository's is run.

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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Not {
    /// It makes pages when they are asked for, and sites with a server are
    /// not built yet. What to change for a static one.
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
    };
    let package: Option<Value> = has("package.json").then(|| read("package.json")).flatten().and_then(|t| serde_json::from_str(&t).ok());
    if let Some(package) = package {
        let uses = |p: &str| ["dependencies", "devDependencies"].iter().any(|d| package[*d].get(p).is_some());
        let found = FRAMEWORKS.iter().find(|f| uses(f.package));
        let script = package["scripts"]["build"].as_str().is_some();
        if let Some(f) = found {
            let config = |stem: &str| {
                CONFIGS.iter().map(|e| format!("{stem}.{e}")).filter(|n| has(n)).find_map(|n| read(&n)).unwrap_or_default()
            };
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
