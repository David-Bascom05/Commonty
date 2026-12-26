// A repository's site (docs/design/sites.md): set up from what the repository
// is, then what is live, what can be gone back to and who holds it.
"use strict";

import { el, link } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import "../../kit/badge.js";
import "../../kit/button.js";
import "../../kit/field.js";
import "../../kit/notice.js";
import "../../kit/toggle.js";
import { logOf } from "./ci.js";
import { domainsCard } from "./domains.js";

export function siteData(call, k, at, me) {
  const key = (r) => at(me(), r, "site");
  return {
    site: (r) => k.read(key(r), () => call({ do: "site", repo: r })),
    openDeployment: (r, id) => call({ do: "site", repo: r, open: id }),
    // the public address in the person's browser: the app makes it
    visitSite: (r, pull) => call({ do: "site", repo: r, visit: pull ? { pull } : {} }),
    siteDomains: (r, wish) => call({ do: "site", repo: r, domains: wish }),
    // answered with the site as it is after it
    changeSite: (r, change) => call({ do: "site", repo: r, change }).then((v) => { k.put(key(r), v); return v; }),
  };
}

// a button that is off while what it asked for is on its way
const asks = (label, ask, host, variant = "secondary") => {
  const b = button(label, () => {
    b.disabled = true;
    ask().catch(host.fail).finally(() => { b.disabled = false; });
  }, variant);
  return b;
};

// a pull request's preview, beside its checks: nothing without a site
export function previewSide(p, host, t, show) {
  const box = el("section", { className: "card tside site-preview", hidden: true }, el("h2", { text: "Site preview" }));
  const draw = ({ site, domain }) => {
    if (!site) return;
    const head = (t.revisions ?? []).at(-1)?.head;
    const its = site.deployments.filter((d) => d.pull === t.number).sort((a, b) => b.built - a.built);
    const d = its.find((x) => x.commit === head) ?? its[0];
    const over = t.state !== "open";
    const run = head && site.refused?.[head];
    const says = t.headRepo ? "A pull request from a fork gets no preview: it would stand at your site's address."
      : over ? "It ended with the pull request."
        : d && d.commit === head ? ""
          : run ? "The build passed but could not be deployed. The end of its log says why."
            : d ? "Of an earlier revision. The newest is not built yet, or its build failed." : "There is one once the site's build has passed.";
    box.hidden = false;
    const address = `pr-${t.number}--${site.label}.${domain}`;
    const anyone = site.openPreviews && !site.mineOnly;
    const reach = () => (anyone ? asks("Visit", () => host.data.visitSite(p.repo, t.number), host) : asks("Open", () => host.data.openDeployment(p.repo, d.id), host));
    box.append(...[says ? el("span", { className: "note", text: says }) : null,
      ...(run && !over ? logOf(p, host, run) : []),
      ...(d && !over ? [el("span", { className: "by" }, show.commit(d.commit), el("span", { text: show.ago(d.built) })),
        anyone ? el("span", { className: "with-copy" }, el("span", { className: "mono address", text: address }), show.copy(`https://${address}`, "Copy the address")) : el("span", { className: "note", text: "Only you can open it." }), reach()] : [])].filter(Boolean));
  };
  host.data.site(p.repo).then(draw).catch(() => {}); // the pull request stands without it, and the Site tab says why
  return box;
}

const size = (b) => (b < 1e6 ? `${Math.max(1, Math.round(b / 1e3))} KB` : `${(b / 1e6).toFixed(1)} MB`);
const note = (text) => el("p", { className: "note", text });
const button = (label, onclick, variant = "secondary") => el("c-button", { label, onclick, variant, size: "tiny" });
const nothing = (title) => el("c-empty", { title, quiet: true });
const card = (title, ...rest) => el("section", { className: "card set" }, el("h2", { text: title }), ...rest);

export function sitePage(p, host, main, show) {
  const domains = domainsCard(p, host, show);
  const draw = (v) => main.replaceChildren(...(v.site ? theSite(v) : [setUp(v)]));
  const change = async (what, said) => {
    try { draw(await host.data.changeSite(p.repo, what)); host.toast(said); }
    catch (e) { host.fail(e); throw e; }
  };

  function setUp(v) {
    const { plan } = v;
    if (plan.needsServer) {
      return card("This repository needs a server", note(`${plan.framework} makes pages when they are asked for. A site here is only files for now. To make it files, ${plan.needsServer} and push.`));
    }
    const input = (label, value, placeholder) => {
      const f = el("c-field", { label, placeholder });
      f.value = value ?? "";
      return f;
    };
    const address = el("span", { className: "note mono" });
    const name = input("Name", v.name);
    const drawAddress = () => { address.textContent = `${name.value.trim() || "name"}--${p.owner}.${v.domain}`; };
    name.addEventListener("input", drawAddress);
    drawAddress();
    const install = input("Install", plan.install, "nothing to install");
    const build = input("Build", plan.build, "nothing to build");
    const output = input("Folder with the built files", plan.output);
    const said = el("div", { hidden: true });
    const go = el("c-button", { type: "submit", size: "tiny", label: "Make the site" });
    const form = el("form", { className: "site-form", onsubmit: async (e) => {
      e.preventDefault();
      said.hidden = true;
      go.disabled = true;
      try {
        draw(await host.data.changeSite(p.repo, { to: "setUp", name: name.value.trim(), install: install.value.trim(), build: build.value.trim(), output: output.value.trim() }));
        host.toast("Site made");
      } catch (err) { said.replaceChildren(el("c-notice", { failure: err })); said.hidden = false; go.disabled = false; }
    } }, name, address, install, build, output, el("div", { className: "buttons" }, go), said);
    return card("Make a site from this repository",
      note(plan.framework ? `${plan.framework} found. These settings fit most ${plan.framework} sites.` : "No known framework was found. Say what to run, if anything."),
      form, note(`Pushes to ${v.branch} go live. site.yml is added to the repository and builds each push; you can change it.`),
      note("Anyone can read everything in the built folder, also when the repository is private. Hidden files such as .env are left out."));
  }

  function secrets(all) {
    const name = el("c-field", { label: "Name", placeholder: "API_KEY", mono: true });
    const value = el("c-field", { label: "Value", lines: 2, mono: true });
    const live = el("c-check", { label: "The live site's builds", checked: true });
    const previews = el("c-check", { label: "Previews' builds" });
    const said = el("div", { hidden: true });
    const save = el("c-button", { type: "submit", size: "tiny", label: "Save secret" });
    const form = el("form", { className: "site-form", onsubmit: async (e) => {
      e.preventDefault();
      said.hidden = true;
      save.disabled = true;
      try { draw(await host.data.changeSite(p.repo, { to: "setSecret", name: name.value.trim(), value: value.value, production: live.checked, preview: previews.checked })); host.toast("Saved. The next build gets it"); }
      catch (err) { said.replaceChildren(el("c-notice", { failure: err })); said.hidden = false; save.disabled = false; }
    } }, name, value, live, previews, el("div", { className: "buttons" }, save), said);
    const row = (s) => el("div", { className: "rrow" }, el("div", { className: "what" }, el("span", { className: "head" }, el("b", { className: "mono", text: s.name })),
      el("span", { className: "by" }, el("span", { text: s.production && s.preview ? "Live and previews" : s.production ? "Live only" : "Previews only" }))),
    el("span", { className: "end" }, button("Delete", () => confirmPopup({ title: `Delete ${s.name}?`, text: "The next build runs without it. What is live stays.", yes: "Delete", onyes: () => change({ to: "dropSecret", name: s.name }, "Secret deleted") }))));
    return el("section", { className: "card set ci-secrets site-secrets" }, el("h2", { text: "Secrets for the build" }),
      note("For a key the build needs, such as one to fetch your posts. The build reads it as an environment variable. Its value cannot be read back, and is hidden in logs."),
      note("Do not use it for a key your pages need: anyone can read a page. A build that writes a secret into its files is not deployed. The name stands in site.yml."),
      all.length ? el("div", { className: "rrows" }, ...all.map(row)) : null, form);
  }

  function again(site) {
    const own = site.again === "own";
    const pick = el("c-select", { label: "Build again", bare: true, size: "small", disabled: own, options: [
      ...(own ? [{ value: "own", label: "As site.yml says" }] : []),
      { value: "never", label: "At pushes only" }, { value: "hour", label: "Every hour" }, { value: "day", label: "Every day" }, { value: "week", label: "Every week" }] });
    pick.value = site.again ?? "never";
    pick.addEventListener("change", async () => {
      pick.disabled = true;
      try { await change({ to: "again", every: pick.value }, "Saved"); } catch { pick.value = site.again ?? "never"; pick.disabled = false; }
    });
    return el("section", { className: "card set inline site-again" }, el("div", { className: "grow-row site-switch" }, el("h2", { text: "Build again without a push" }),
      note("For a site that fetches what it shows. A device of yours has to be on; one missed is made up for when it is. A build that changes nothing is not kept.")), pick);
  }

  function theSite({ site, domain }) {
    const pushes = site.deployments.filter((d) => !d.pull);
    const previews = site.deployments.filter((d) => d.pull);
    const live = pushes.find((d) => d.live);
    const about = (d) => el("span", { className: "by" }, show.commit(d.commit), el("span", { text: show.ago(d.built) }), el("span", { text: `${d.files} ${d.files === 1 ? "file" : "files"}, ${size(d.bytes)}` }));
    const newest = pushes[0];
    const putLive = (d) => {
      const back = d !== newest;
      confirmPopup({ title: back ? "Go back to this?" : "Put this live?", danger: false, yes: back ? "Go back" : "Put live",
        text: back ? "New pushes are built, but wait until you put one live." : "New pushes go live again.",
        onyes: () => change({ to: "live", id: d.id, hold: back }, back ? "Went back" : "Live") });
    };
    const log = (run) => {
      if (!run) return [];
      const [press, body] = logOf(p, host, run);
      return [el("div", { className: "outs" }, press), body];
    };
    const row = (d, ...end) => el("div", { className: "rrow site-row" }, el("div", { className: "what" },
      el("span", { className: "head" }, el("b", { text: d.summary || "A commit" }), d.live ? el("c-badge", { text: "Live", tone: "green" }) : null), about(d), ...log(d.run)), el("span", { className: "end" }, ...end));
    const open = (d) => asks("Open", () => host.data.openDeployment(p.repo, d.id), host);
    const drop = (d) => el("c-iconbutton", { icon: "trash", label: `Delete the deployment ${d.summary}`, onclick: () => confirmPopup({
      title: "Delete this deployment?", text: "Its files leave your boxes. You cannot go back to it.", yes: "Delete", onyes: () => change({ to: "forget", id: d.id }, "Deleted") }) });
    const toggle = (title, text, on, what) => {
      const t = el("c-toggle", { label: title });
      t.checked = on;
      t.addEventListener("change", async (e) => { try { await change(what(e.detail), "Saved"); } catch { t.checked = on; } });
      return el("section", { className: "card set inline" }, el("div", { className: "grow-row site-switch" }, el("h2", { text: title }), note(text)), t);
    };
    const bad = site.failed;
    const now = site.building;
    const address = `${site.label}.${domain}`;
    const stands = live ? `Shows “${live.summary || "a commit"}”, pushed to ${site.branch}.`
      : now ? "The first deployment is being built. It goes live when the build has passed."
        : site.unbuilt ? "Nothing is live yet. The first deployment goes live once it is built."
          : `Nothing is live yet. The next push to ${site.branch} goes live once it is built.`;
    return [
      site.suspended ? el("c-notice", { tone: "warn", text: "Commonty's admins suspended this site after a report. Visitors get a page that says so. Your repository and deployments are not touched. Write to abuse@commonty.org if you think this is a mistake." }) : null,
      site.wrong ? el("c-notice", { tone: "warn", text: `A check ${show.ago(site.wrong.at)} got something at ${site.wrong.path} that you did not deploy. A box, or the way to it, changed it. Visitors may get it too: take the site down if you are not sure.` }) : null,
      site.out ? el("c-notice", { tone: "warn", text: `${site.out === 1 ? "A box was" : `${site.out} boxes were`} taken out of this site: ${site.out === 1 ? "it" : "they"} sent visitors something you did not deploy. The other boxes go on serving it.` },
        button("Let back in", () => confirmPopup({ title: "Let it hold the site again?", danger: false, yes: "Let back in",
          text: "Do this only if you know why the answer was wrong. If it happens again, it is taken out again.", onyes: () => change({ to: "letBack" }, "Let back in") }))) : null,
      site.held ? el("c-notice", { text: "You went back to an earlier deployment. New pushes wait until you put one live." }) : null,
      bad ? el("section", { className: "card set site-failed" }, el("h2", { text: bad.passed ? "The last build was not deployed" : "The last build failed" }),
        note(`“${bad.summary || "A commit"}”, ${show.ago(bad.at)}. ${bad.passed ? "The end of its log says why." : ""}${live ? " What is live stays." : ""}`.replace(/ +/g, " ").trim()), ...log(bad.run)) : null,
      site.unbuilt && !now ? el("section", { className: "card set site-unbuilt" }, el("h2", { text: "The build has not started yet" }),
        note(`“${site.unbuilt.summary || "A commit"}” waits. It is started by itself as soon as it can be.`), el("p", { className: "note mono", text: site.unbuilt.why })) : null,
      el("section", { className: "card set inline site-address" }, el("div", { className: "grow-row site-switch" },
        el("span", { className: "with-copy" }, el("h2", { text: address }), show.copy(`https://${address}`, "Copy the address")), note(stands)),
      live && !site.mineOnly && !site.suspended ? asks("Visit", () => host.data.visitSite(p.repo), host, "primary") : null),
      el("div", { className: "tools" }, el("h1", { text: "Deployments" }), el("span", { className: "grow" }), el("span", { className: "note", text: "The last 10 are kept" })),
      el("div", { className: "card rrows" }, now ? el("div", { className: "rrow site-building" }, el("div", { className: "what" },
        el("span", { className: "head" }, el("b", { text: now.summary || "A commit" }), el("c-badge", { text: now.waits ? "Queued" : "Building", tone: "blue" })),
        el("span", { className: "by" }, show.commit(now.commit), now.waits ? el("span", { text: "Starts when a box is free" }) : null)),
      el("span", { className: "end" }, link(show.actions, { className: "gbtn", text: "See the run" }))) : null, ...(pushes.length ? pushes.map((d) => row(d, open(d), ...(d.live ? [] : [button(d === newest ? "Put live" : "Go back to this", () => putLive(d)), drop(d)])))
        : now ? [] : [nothing("No deployments yet")])),
      previews.length ? el("div", { className: "tools" }, el("h1", { text: "Previews" })) : null,
      previews.length ? el("div", { className: "card rrows" }, ...previews.map((d) => row(d, open(d), link(show.pull(d.pull), { className: "gbtn", text: `Pull request ${d.pull}` })))) : null,
      domains(site),
      again(site),
      secrets(site.secrets ?? []),
      toggle("Anyone can open previews", "Each pull request of yours gets an address of its own until it is closed. Off, only you can open them, here in the app.", site.openPreviews, (open) => ({ to: "previews", open })),
      toggle("My hardware only", "Only your own boxes hold the site. When they are offline, so is the site.", site.mineOnly, (on) => ({ to: "mineOnly", on })),
      el("section", { className: "card set danger-zone" }, el("div", { className: "grow-row" }, el("h2", { text: "Take this site down" }),
        button("Take down", () => confirmPopup({ title: "Take this site down?", text: "Its deployments are deleted. The repository stays, and so does site.yml in it.", yes: "Take down",
          onyes: () => change({ to: "remove" }, "The site is down") }), "danger"))),
    ].filter(Boolean);
  }

  host.data.site(p.repo).then(draw).catch((e) => main.replaceChildren(el("c-empty", { failure: e })));
}
