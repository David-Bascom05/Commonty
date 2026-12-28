# Sites under Commonty's own domain (docs/design/sites.md, Under commonty.org for
# now): once they are set, Git's requests and a site's come through one front
# door. Git is still cloned and takes pushes there, and each name leads to its own.
GIT = "http://git.sites.example:7495"


def code(m, host):
    return m.execute(f"curl -s -o /dev/null -m 5 -w '%{{http_code}}' -H 'Host: {host}' http://127.0.0.1:7495/")[1]


def cloned(m):
    """What a clone through this box's front door has as its newest commit"""
    m.succeed(f"rm -rf /tmp/c && git clone -q {GIT}/ann/blog.git /tmp/c && git -C /tmp/c fsck --full")
    return m.succeed("git -C /tmp/c rev-parse HEAD").strip()


def pushed():
    return laptop.succeed("git -C /root/w rev-parse HEAD").strip()


for m in boxes.values():
    m.wait_for_open_port(7495)
    m.wait_for_unit("commonty-sites.service")
    m.wait_for_unit("commonty-git.service")

with subtest("a repository is cloned through each front door, and a push arrives there"):
    first_page()
    laptop.succeed(f"{env} commonty-cli git public blog")
    for m in boxes.values():
        m.wait_until_succeeds(f"curl -sf -m 5 {GIT}/api/v1/repos/ann/blog", timeout=120)
        assert cloned(m) == pushed()
    set_up()
    push("a page more")
    began = time.time()
    for m in boxes.values():
        m.wait_until_succeeds(f"git ls-remote {GIT}/ann/blog.git refs/heads/main | grep -q {pushed()}", timeout=120)
        assert cloned(m) == pushed()
    print(f"a push is there to clone after {time.time() - began:.0f} s at most")

with subtest("the owner's site is up beside it, and each name leads to its own"):
    build(1)
    for m in boxes.values():
        served(m, "a page more")
        assert cloned(m) == pushed()
        # the domain itself is no site, and there is none of this name
        assert "a page more" not in m.succeed("curl -s -m 5 -H 'Host: sites.example' http://127.0.0.1:7495/")
        assert code(m, "none--ann.sites.example") == "404"
        # a connection the tunnel holds may bring another name's request next
        m.succeed(f"curl -s -m 5 -D - -o /dev/null {GIT}/api/v1/health | grep -qi '^connection: close'")

with subtest("the next push replaces the page, on both boxes"):
    push("a better page")
    build(2)
    for m in boxes.values():
        served(m, "a better page")
        m.wait_until_succeeds(f"git ls-remote {GIT}/ann/blog.git refs/heads/main | grep -q {pushed()}", timeout=120)
        assert cloned(m) == pushed()

with subtest("a box whose Git is stopped passes a clone on to the other"):
    a2.succeed("systemctl stop commonty-git")
    a2.fail("curl -s -m 5 http://127.0.0.1:7490/api/v1/health")
    # a box has the other's address once both have said theirs and read the
    # list, once a minute here
    a2.wait_until_succeeds(f"git ls-remote {GIT}/ann/blog.git refs/heads/main | grep -q {pushed()}", timeout=180)
    assert cloned(a2) == pushed()
    served(a2, "a better page")
    a2.succeed("systemctl start commonty-git")

with subtest("taken down: its name leads nowhere, and Git is as it was"):
    laptop.succeed(f"{env} commonty-cli site remove blog")
    # the app then takes it off the boxes
    assert laptop.succeed(f"commonty-test-agent show {STORE} blog").strip() == "no site"
    for m in boxes.values():
        m.wait_until_succeeds(f"curl -s -o /dev/null -m 5 -w '%{{http_code}}' -H 'Host: {HOST}' http://127.0.0.1:7495/ | grep -q 404", timeout=60)
        assert not kept(m), kept(m)
        m.wait_until_succeeds(f"curl -sf -m 5 {GIT}/api/v1/repos/ann/blog", timeout=60)
        assert cloned(m) == pushed()
