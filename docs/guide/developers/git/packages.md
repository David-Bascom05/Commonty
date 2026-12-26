---
title: Packages
section: Git
order: 236
description: Publish npm, PyPI, cargo and container packages in a repository, and install them.
---

A package belongs to a repository, and whoever can read the repository can read its packages. Commonty takes four kinds: `npm`, `pypi`, `cargo` and `oci` (containers).

## Publish one

Build the file with your usual tool, then publish it. This makes a tiny npm package:

```sh
git init -q -b main seeds && cd seeds
echo "# Seeds" > README.md && git add README.md && git commit -q -m "Start"
git push -q commonty://ann/seeds main
mkdir package
echo '{"name":"seeds","version":"1.0.0"}' > package/package.json
tar czf seeds-1.0.0.tgz package
commonty git package-publish seeds npm seeds-1.0.0.tgz
```

```text
npm seeds 1.0.0
```

The name and version are read from the file. The files to publish:

- `npm`: the `.tgz` that `npm pack` makes.
- `pypi`: a wheel or a source archive.
- `cargo`: the `.crate` that `cargo package` makes.
- `oci`: the tar of an OCI image layout. Give `--name` and `--tag`.

A published version never changes. To mend it, publish a new one. Only an image's tag can move.

## List and download

```sh
commonty git packages seeds
```

```text
npm  seeds  1.0.0  2026-06-11 10:00
…
```

```sh
commonty git package-download seeds npm seeds 1.0.0 seeds-1.0.0.tgz again.tgz
tar tzf again.tgz
```

```text
package/
package/package.json
```

## Install from a public repository

A public repository's packages install with the usual tools, with no account:

```text
npm install seeds@1.0.0 --registry https://git.commonty.org/api/packages/ann/seeds/npm/
pip install --index-url https://git.commonty.org/api/packages/ann/seeds/pypi/simple/ seeds==1.0.0
```

The package's page in the app, under the repository's **Packages**, has the line to copy, for crates and images too.

## Limits

- npm, pip, cargo and Docker can't install a private repository's packages by themselves. Download the file as above, and install that.
- They can't publish either. `commonty git package-publish` does.
- A file is at most 5 GB.

## Delete a version

```sh
commonty git package-delete seeds npm seeds 1.0.0
```

The app asks first.
