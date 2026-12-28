import json

box.start()
box.wait_for_unit("multi-user.target")
box.succeed("test -c /dev/kvm")
box.wait_for_unit("commonty-ci-transport.service")
box.copy_from_host(nix["example"], "/tmp/site")
git = "git -C /tmp/site -c user.name=fixture -c user.email=fixture@example.invalid"
box.succeed(
    "chmod -R u+w /tmp/site && mkdir -p /tmp/site/.commonty/workflows /tmp/private",
    "commonty-ci-fixture site-workflow /tmp/site > /tmp/site/.commonty/workflows/site.yml",
    f"git -C /tmp/site init -q -b main && {git} add . && {git} commit -q -m site",
    "commonty-ci-fixture site-send /tmp/private /tmp/site nixos",
)
print(box.succeed("cat /tmp/site/.commonty/workflows/site.yml"))
box.succeed("timeout 900 commonty-control-agent private-run /tmp/private/notice.json /tmp/private/store > /tmp/private/report.json")
report = json.loads(box.succeed("cat /tmp/private/report.json"))
assert report["state"] == "candidate", report
box.succeed("commonty-ci-fixture site-check /tmp/private /tmp/built.tar")
made = box.succeed("tar -tf /tmp/built.tar").split()
files = sorted(m.removeprefix("./") for m in made if m.endswith(".html"))
# what the build made, and nothing else of the repository
assert files == ["commonty-site/about.html", "commonty-site/index.html"], made
assert "A site with a build" in box.succeed("tar -xOf /tmp/built.tar --wildcards '*commonty-site/index.html'")
