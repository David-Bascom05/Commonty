"""What the makers of the one-click apps have published since
(docs/design/compute-apps.md): asks Docker Hub for the hash of each image's
tag, writes the newer ones into app/computers/src/apps.json, and says what
changed. An image that began another series is named and left alone: its data
does not carry over by itself. Ends with 1 when something is behind or could
not be asked for.

    apps_newer.py          writes and says
    apps_newer.py --check  says"""

import json
import re
import sys
import urllib.request

RECIPES = "app/computers/src/apps.json"
HUB = "docker.io/"
LISTS = "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json"
ONE = "application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json"
PROCESSORS = {"amd64", "arm64"}


class Hub:
    def __init__(self, repo):
        self.repo = repo
        with urllib.request.urlopen(f"https://auth.docker.io/token?service=registry.docker.io&scope=repository:{repo}:pull", timeout=30) as r:
            self.token = json.load(r)["token"]

    def get(self, what, accept):
        q = urllib.request.Request(f"https://registry-1.docker.io/v2/{self.repo}/{what}", headers={"Authorization": f"Bearer {self.token}", "Accept": accept})
        with urllib.request.urlopen(q, timeout=30) as r:
            return r.headers.get("Docker-Content-Digest"), json.load(r)

    def newest(self, tag):
        """Its hash, and its version where the image says one"""
        digest, index = self.get(f"manifests/{tag}", LISTS)
        of = {m["platform"]["architecture"]: m["digest"] for m in index.get("manifests", []) if m.get("platform")}
        if not re.fullmatch(r"sha256:[0-9a-f]{64}", digest or "") or not PROCESSORS <= set(of):
            raise ValueError(f"{self.repo}:{tag} is not published for both processors")
        _, one = self.get(f"manifests/{of['amd64']}", ONE)
        _, config = self.get(f"blobs/{one['config']['digest']}", "*/*")
        return digest, version(config.get("config") or {})


def version(config):
    labels = config.get("Labels") or {}
    said = labels.get("org.opencontainers.image.version") or labels.get("org.label-schema.version") or ""
    found = re.search(r"\d+(\.\d+)+", said)
    return found[0] if found else ""


def within(series, found):
    """Whether this version is of the series; one that says none is held by its tag"""
    return found == series or found.startswith(series + ".")


def newer(text, ask):
    """The recipes with the newer hashes, and what to say of them"""
    said, failed = [], []
    for app in json.loads(text):
        took = False
        for c in app["containers"]:
            repo = next((f[len(HUB):] for f in c["from"] if f.startswith(HUB)), None)
            name = app["name"] if c["name"] == "main" else f"{app['name']} ({c['name']})"
            try:
                digest, found = ask(repo, c["tag"])
            except (OSError, ValueError, KeyError) as e:
                failed.append(f"{name}: {e}")
                continue
            if digest == c["image"]:
                continue
            if c["name"] == "main" and c["tag"] == "latest" and not within(app["series"], found):
                said.append(f"- {name}: **{found or 'an unnamed version'} is not of series {app['series']}**, left as it is")
                continue
            # only in this app: another may hold the same image
            start = text.index(f'"id": "{app["id"]}"')
            end = text.find('{ "id": "', start)
            part = text[start:end if end > 0 else None]
            text = text[:start] + part.replace(c["image"], digest) + (text[end:] if end > 0 else "")
            said.append(f"- {name}: {found or c['tag']}, `{digest[:19]}…`")
            took = True
        if took:
            start = text.index(f'"id": "{app["id"]}"')
            at = text.index(f'"rev": {app["rev"]},', start)
            text = text[:at] + f'"rev": {app["rev"] + 1},' + text[at + len(f'"rev": {app["rev"]},'):]
    json.loads(text)
    return text, said, failed


def main():
    hubs = {}
    asked = {}

    def ask(repo, tag):
        if (repo, tag) not in asked:
            hubs.setdefault(repo, None)
            hubs[repo] = hubs[repo] or Hub(repo)
            asked[repo, tag] = hubs[repo].newest(tag)
        return asked[repo, tag]

    with open(RECIPES) as f:
        was = f.read()
    text, said, failed = newer(was, ask)
    print("\n".join(said) or ("Nothing newer in the others." if failed else "Nothing newer."))
    for f in failed:
        print(f"- could not ask for {f}")
    if "--check" not in sys.argv and text != was:
        with open(RECIPES, "w") as f:
            f.write(text)
    return 1 if said or failed else 0


if __name__ == "__main__":
    sys.exit(main())
